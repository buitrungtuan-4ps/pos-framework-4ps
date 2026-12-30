// The typed HTTP client for the edge's domain routes. Every call is one `fetch` to `base() + path`,
// where the base is empty for a till served by the box it talks to — so an in-store device sends the
// identical root-relative request it always has, and a native shell or a hosted placement sends the
// same path against the origin it paired with (ADR-0111). A refused command comes back as a non-2xx
// with a plain-text reason (the edge maps a domain refusal to 409); this surfaces it as an
// `ApiError` the screens can show without guessing.

import type { EdgeMethod, EdgeUrlFor } from "./paths";
import { clearDeviceToken, deviceToken, edgeBase, rememberPairing } from "./credentials";
import { observeEdgeVersion } from "./edgeVersion";
import { type LeaseStanding, observeLeaseStanding } from "./leaseStanding";
import { observeStoreClock } from "./storeClock";
import type { Money } from "../lib/money";
import type {
  RecipientBody,
  FieldsRequest,
  ActivateAccepted,
  ActivationStanding,
  BatchCloseRequest,
  BatchCloseResponse,
  BillCheckResponse,
  BillResponse,
  BindResponse,
  BumpRequest,
  BumpResponse,
  RecallRequest,
  RecallResponse,
  CashMovementRequest,
  SafeDropRequest,
  CheckResponse,
  ClaimStatus,
  CloseShiftRequest,
  CounterOrder,
  CountShiftRequest,
  DiscountRequest,
  CompRequest,
  RepriceRequest,
  RepriceResponse,
  DiscountResponse,
  DrawersResponse,
  FireRequest,
  FloorResponse,
  IntegrationEntry,
  LayoutResponse,
  LineRequest,
  LineResponse,
  LiveOrder,
  LocaleResponse,
  MenuResponse,
  MergeRequest,
  MintedCode,
  OpenDrawerRequest,
  OpenDrawerResponse,
  OpenedOrder,
  Tab,
  OpenShiftRequest,
  OrderLineRequest,
  PairAccepted,
  PairingState,
  PrinterEntry,
  PrintResponse,
  QuantityRequest,
  ReasonCodesResponse,
  ReprintResponse,
  SettledBill,
  CustomDataResponse,
  LookupRequest,
  LookupResponse,
  CustomRecordsResponse,
  RecordSlipResponse,
  NewRecordRequest,
  SubjectResponse,
  SettleRequest,
  TakePaymentRequest,
  TakePaymentResponse,
  CardRequest,
  CardResponse,
  ParkedCardResponse,
  ResolveRequest,
  ShiftResponse,
  ShiftXResponse,
  StoreXResponse,
  PrintXResponse,
  HandoverSlipPrintResponse,
  SplitRequest,
  SplitResponse,
  SyncResponse,
  TableResponse,
  TakingsResponse,
  TerminalsResponse,
  TestPrintResponse,
  TransferResponse,
  VoidBillResponse,
  VoidSettledResponse,
  CorrectionRequestBody,
  CorrectionRequestResponse,
  VoidComponentRequest,
  VoidRequest,
  WaitingResponse,
  WaiveFeeRequest,
  WeighRequest,
  ScaleResponse,
} from "./schemas";

export class ApiError extends Error {
  readonly status: number;
  // The stable token the edge names a refusal by (`pos-error-reason`, ADR-0137), or null for an edge
  // too old to send one. The message is the edge's English sentence; this is what a screen
  // translates.
  readonly reason: string | null;
  // The rest of the one refusal that answers JSON rather than a sentence, `VARIANCE_REASON_REQUIRED`
  // (ADR-0167 decision 12): the drawers still owed a reason, which the Shift screen asks one for.
  readonly details: unknown;

  constructor(
    status: number,
    message: string,
    reason: string | null = null,
    details: unknown = undefined,
  ) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.reason = reason;
    this.details = details;
  }

  // A refused command (illegal move, missing permission, underpaid bill) — the caller's fault, worth
  // showing the operator, not a server failure to retry.
  get isConflict(): boolean {
    return this.status === 409;
  }

  // The device is not (or no longer) paired: the edge refuses a domain call without a valid device
  // token (ADR-0084). A screen sees this and sends the operator to pair.
  get isUnauthorized(): boolean {
    return this.status === 401;
  }

  // The device is paired but nobody is signed in, or the sign-in lapsed (ADR-0091): the edge refuses a
  // command until an employee signs in (S0b, ADR-0084). Distinct from `isUnauthorized` so the app asks
  // for a PIN rather than sending the operator back to pair. The one `403` with no reason: a refusal of
  // the person, not of nobody, always names one.
  get needsSignIn(): boolean {
    return this.status === 403 && this.reason === null;
  }
}

// The token and the base live in `./credentials`, which is a seam rather than four calls to
// `localStorage`: a native shell keeps a device credential in the OS credential store, and a browser
// keeps it where a browser can. Re-exported here so the screens that already import `deviceToken`
// from this module are unchanged.
export { deviceToken } from "./credentials";

// The headers every call carries: JSON content-type when there is a body, and the device bearer token
// when one is stored (ADR-0084).
function authHeaders(hasBody: boolean): Record<string, string> {
  const headers: Record<string, string> = {};
  if (hasBody) {
    headers["content-type"] = "application/json";
  }
  const token = deviceToken();
  if (token !== null) {
    headers["authorization"] = `Bearer ${token}`;
  }
  return headers;
}

// What every answer says about the store server itself: its release, whether another machine has
// taken the store, and its clock.
function observe(response: Response): void {
  observeEdgeVersion(response);
  observeLeaseStanding(response);
  observeStoreClock(response);
}

// `text` read as JSON, or `undefined` where it is not.
function jsonOf(text: string): unknown {
  try {
    return JSON.parse(text) as unknown;
  } catch {
    return undefined;
  }
}

/** Which of the edge's two gates turned a request away, and whether the request was an act or a read. */
export type GateRefusal = { readonly gate: "paired" | "signed_in"; readonly act: boolean };

// Who moves the person to where they can pair or sign in: one listener
// (`../state/turned-away.ts`). The kiosk sets none, because it signs itself in again.
let gateListener: ((refusal: GateRefusal) => void) | null = null;

/** Sets, or with `null` clears, what hears that the edge turned this device or its person away. */
export function whenTurnedAway(listener: ((refusal: GateRefusal) => void) | null): void {
  gateListener = listener;
}

// The `ApiError` a refused answer becomes.
//
// A `401` means the device token is stale or missing — this device must pair again, so drop the
// token and let the app route to pairing. A `403` with no reason means the token is fine but nobody
// is signed in (S0b): keep the token, and the app asks for a PIN instead.
async function refused(response: Response, method: EdgeMethod): Promise<never> {
  if (response.status === 401) {
    clearDeviceToken();
  }
  const text = await response.text().catch(() => "");
  const reason = response.headers.get("pos-error-reason");
  // That refusal's sentence is its `message`, so a screen that shows the sentence shows a sentence.
  const details = reason === "VARIANCE_REASON_REQUIRED" ? jsonOf(text) : undefined;
  const said = (details as { message?: unknown } | undefined)?.message;
  const refusal = new ApiError(
    response.status,
    (typeof said === "string" ? said : text.trim()) || response.statusText,
    reason,
    details,
  );
  // A `401` that names a reason is an answer about something else: an activation code the cloud refused.
  if ((refusal.isUnauthorized && reason === null) || refusal.needsSignIn) {
    gateListener?.({ gate: refusal.needsSignIn ? "signed_in" : "paired", act: method !== "GET" });
  }
  throw refusal;
}

// How long a request may take, its answer's body included, before the till gives it up as unanswered.
// A store server that loses its power, or an access point that dies, closes no connection, and the
// browser alone would wait for minutes: a payment said it was being taken, with no way out.
export const READ_LIMIT_MS = 10_000;
// Longer than the 20 s a command waits its turn on the edge (ADR-0346), so its "busy, nothing was
// changed" still arrives and is not taken for no answer.
export const WRITE_LIMIT_MS = 25_000;
// An activation waits for the cloud, and resolving a parked card for the acquirer. Just past the edge's own 60 s limit, so the edge's answer comes
// first where there is one.
export const SLOW_WRITE_LIMIT_MS = 65_000;
const SLOW_WRITE = /^\/api\/(activate|bills\/[^/]+\/card\/[^/]+\/resolve)$/;
// A card waits for its guest, for as long as the store gives its terminal
// (`billing.card_answer_wait_seconds`) and 15 s more: the edge answers within 10 of it, so its answer
// comes first. Until the session read says, the longest a store may set.
const CARD_GRACE_SECONDS = 15;
let cardWaitSeconds = 300;
const TAKES_A_CARD = /^\/api\/bills\/[^/]+\/card$/;

/** Takes how long the store gives its card terminal, as a session read says it. */
export function cardAnswerWaitIs(seconds: number): void {
  cardWaitSeconds = seconds;
}

/** Gives a request up at its limit. The edge finishes a command it has started all the same (ADR-0346). */
function timeLimit(method: EdgeMethod, path: string): AbortSignal {
  if (method === "GET") {
    return AbortSignal.timeout(READ_LIMIT_MS);
  }
  if (TAKES_A_CARD.test(path)) {
    return AbortSignal.timeout((cardWaitSeconds + CARD_GRACE_SECONDS) * 1_000);
  }
  return AbortSignal.timeout(SLOW_WRITE.test(path) ? SLOW_WRITE_LIMIT_MS : WRITE_LIMIT_MS);
}

// What a read that may be revalidated answered: nothing new, or a body and the tag it carries.
export type Revalidated<T> =
  | { readonly notModified: true }
  | { readonly notModified: false; readonly body: T; readonly etag: string | null };

// A read of `path` that names the tag of the copy this device holds, so an edge that has nothing
// newer answers `304` with no body (ADR-0173). The edge's tags are weak, because it serves one body
// gzip or plain under one tag; `If-None-Match` compares weakly, so that changes nothing here.
//
// `no-store`, so the browser neither answers from its own cache nor adds a tag of its own: the
// engine that calls this holds the copy and its tag. An edge too old to send a tag answers every
// read in full, and `etag` is then `null`.
export async function revalidate<T>(
  path: EdgeUrlFor<"GET">,
  etag: string | null,
): Promise<Revalidated<T>> {
  const headers = authHeaders(false);
  if (etag !== null) {
    headers["if-none-match"] = etag;
  }
  const signal = timeLimit("GET", path);
  const response = await fetch(edgeBase() + path, { method: "GET", headers, cache: "no-store", signal });
  observe(response);
  if (response.status === 304) {
    return { notModified: true };
  }
  if (!response.ok) {
    return refused(response, "GET");
  }
  return { notModified: false, body: (await response.json()) as T, etag: response.headers.get("etag") };
}

// The path of a price book: the store's own, or one channel's (ADR-0066).
export function menuPath(channel?: string): EdgeUrlFor<"GET"> {
  return channel === undefined ? "/api/menu" : `/api/menu?channel=${encodeURIComponent(channel)}`;
}

/** A key for one act: 32 hex digits. Not `randomUUID`, which a till opened over plain HTTP does not have. */
export function newRequestKey(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(16)), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

let keyInHand: string | null = null;

/**
 * Runs `send` with its request under `key`, so the edge carries it out once however often it is sent
 * (ADR-0354). The request is the first that `send` makes, before it waits for anything.
 */
export function withRequestKey<T>(key: string, send: () => Promise<T>): Promise<T> {
  keyInHand = key;
  try {
    return send();
  } finally {
    keyInHand = null;
  }
}

/** The key of a request that changes something: the act's own, or one of its own. */
function takeKey(): string {
  const key = keyInHand ?? newRequestKey();
  keyInHand = null;
  return key;
}

// `base` defaults to the edge this device paired with. Pairing itself passes one explicitly,
// because at that moment nothing is stored yet — the base is what the operator just supplied, and
// storing it before the call succeeds would leave a device claiming an edge that refused it.
async function request<T, M extends EdgeMethod = EdgeMethod>(
  method: M,
  path: EdgeUrlFor<M>,
  body?: unknown,
  base: string = edgeBase(),
): Promise<T> {
  const headers = authHeaders(body !== undefined);
  if (method !== "GET") {
    headers["idempotency-key"] = takeKey();
  }
  const response = await fetch(base + path, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    // A write outlives the page that sent it. A reload or a navigation cancels every request still
    // in flight, and the edge drops a request whose client has gone before it commits: a write
    // painted a moment before was then lost (`../lib/after-paint.ts`). A `keepalive` request is not
    // cancelled. Writes are small, well inside the browser's 64 KiB for those in flight at once.
    keepalive: method !== "GET",
    signal: timeLimit(method, path),
  });
  // Which release answered (ADR-0111). Before the `ok` check on purpose: the call that just failed
  // is exactly the one an operator is looking at when they ask which version this box is running.
  observe(response);
  if (!response.ok) {
    return refused(response, method);
  }
  // A `204` has nothing to read, and reading nothing as JSON throws: retiring a device, and sending
  // or refusing a guest's order, each reported "the store did not respond" after the store had done
  // it. Releasing a till answers `204` too.
  if (response.status === 204) {
    return undefined as T;
  }
  const text = await response.text();
  if (text === "" && response.headers.has("idempotency-replayed")) {
    throw new ApiError(409, "", "REQUEST_DONE_ANSWER_NOT_KEPT");
  }
  return JSON.parse(text) as T;
}

// Who is signed in on this device, as `GET /api/session` reports it (S0b, ADR-0084) — and whether a
// replacement machine has taken this store (ADR-0123).
//
// The standing is on this response as well as on the `pos-lease-standing` header of every answer,
// because this is the call the app makes before it draws anything: a superseded till should say so
// on its sign-in screen, before anyone tries to seat a table.
export interface SessionState {
  signed_in: boolean;
  employee_id?: string;
  lease_standing: LeaseStanding;
  // Whether anyone can sign in on this box: the console has published at least one member of staff
  // with a PIN. Absent from an edge too old to send it, which the sign-in screen reads as "ready",
  // because a hint that the store has no staff must never be shown on a guess.
  sign_in_ready?: boolean;
  // How many seconds an attended till may sit untouched before it locks, from the store's
  // `session.idle_lock_seconds` (ADR-0160); `0` never locks. Absent from an edge too old to send
  // it, which never locks either.
  idle_lock_seconds?: number;
  // The float the Shift screen fills in when a shift opens, in the store currency's minor unit, from
  // the store's `shift.opening_float_minor` (ADR-0160); `0` fills in nothing. Absent from an edge
  // too old to send it, which fills in nothing either.
  opening_float_minor?: number;
  // Whether the store decides with each person's own permissions (ADR-0158 decision 6). Absent or
  // false: every control works as before, whatever the two lists below say.
  permissions_enforced?: boolean;
  // The permission ids the signed-in person holds directly, and those they hold only with another
  // person's approval. Empty when nobody is signed in; absent from an edge too old to send them.
  // The edge stays the authority: it refuses what the person may not do whatever the till shows.
  permissions?: string[];
  permissions_with_approval?: string[];
  // The ids of the roles the signed-in person holds, sorted, which choose a package screen's role
  // variant and a role's home (ADR-0213). Empty when nobody is signed in; absent from an edge too
  // old to send them, which reads as no role: the base.
  role_ids?: string[];
  // The most a bill's discounts may come to before the next one needs a manager, for the signed-in
  // person, in the store's currency (ADR-0313, ADR-0325): zero where their roles set none. What is
  // left on a bill is this less the bill's `manual_discount_total`. Absent when nobody is signed in,
  // and from an edge too old to send it, where the edge's answer to a discount decides.
  discount_ceiling?: Money;
  // The store's display language (a BCP 47 tag), sent whoever is signed in, so a device that has
  // never signed in draws its sign-in screen in it. Absent where the store sets none, and from an
  // edge too old to send it.
  display_language?: string;
  // The class of device this one is, where the store's `devices` node names one on the till the
  // device is bound to (ADR-0201 decision 3). Absent where it names none, and from an edge too old
  // to send it: the till then reads the class from its screen.
  device_class?: string;
  // How many seconds an untouched kiosk order waits before the kiosk gives it up, from the store's
  // `kiosk.abandon_seconds` (ADR-0224). Absent from an edge too old to send it: two minutes.
  kiosk_abandon_seconds?: number;
  // How many seconds the store gives its card terminal to answer, from its
  // `billing.card_answer_wait_seconds` (ADR-0353). Absent from an edge too old to send it.
  card_answer_wait_seconds?: number;
}

// The outcome of a sign-in attempt: the signed-in employee, or a refusal the screen can explain
// (a wrong code/PIN, or a lockout with the instant it lifts). Never leaks whether a code exists.
export type SignInResult =
  | { ok: true; employeeId: string }
  | { ok: false; outcome: "wrong" | "locked_out" | "kiosk_exit_not_allowed"; remaining?: number; untilMs?: number };

/**
 * A refused sign-in read out of a response body, or `undefined` when the body is not one.
 *
 * The edge answers **`401` for two opposite things** on this route: the paired gate refusing a device
 * that must pair again, and the sign-in check refusing a badge code or PIN
 * (`crates/pos-edge/src/http/auth.rs`). The status alone cannot separate them, so the body does — a
 * refusal is the JSON `SignInRefused` shape, the gate sends plain text.
 *
 * Deliberately strict: only the two outcomes the edge actually sends count. Anything else is treated
 * as *not* a refusal, because guessing the other way would swallow a real unpairing and strand the
 * operator on a screen whose every call then fails.
 */
function signInRefusal(body: string): SignInResult | undefined {
  let parsed: unknown;
  try {
    parsed = JSON.parse(body);
  } catch {
    return undefined;
  }
  if (typeof parsed !== "object" || parsed === null) {
    return undefined;
  }
  const refusal = parsed as { outcome?: unknown; remaining?: unknown; locked_until_ms?: unknown };
  if (refusal.outcome !== "wrong" && refusal.outcome !== "locked_out") {
    return undefined;
  }
  return {
    ok: false,
    outcome: refusal.outcome,
    remaining: typeof refusal.remaining === "number" ? refusal.remaining : undefined,
    untilMs: typeof refusal.locked_until_ms === "number" ? refusal.locked_until_ms : undefined,
  };
}

export const api = {
  // With the guest count when the operator gave one (a package flow's step, ADR-0192); an empty
  // body seats the table with the count unknown.
  seatTable: (tableId: string, guestCount?: number) =>
    request<TableResponse>(
      "POST",
      `/api/tables/${tableId}/seat`,
      guestCount === undefined ? undefined : { guest_count: guestCount },
    ),
  // A seated table's guest count, given in place when a flow asks for it before the first dish
  // (ADR-0254). The latest count wins.
  countGuests: (tableId: string, guestCount: number) =>
    request<TableResponse>("POST", `/api/tables/${tableId}/guests`, { guest_count: guestCount }),
  cleanTable: (tableId: string) =>
    request<TableResponse>("POST", `/api/tables/${tableId}/clean`),
  // A table seated by mistake goes straight back to the floor, while nothing is sold on it
  // (ADR-0163).
  releaseTable: (tableId: string) =>
    request<TableResponse>("POST", `/api/tables/${tableId}/release`),
  // Moves the guests at a table, and their order, to a free one; the table they left waits to be
  // cleared (`sales.table.transferred`).
  transferTable: (tableId: string, toTableId: string) =>
    request<TransferResponse>("POST", `/api/tables/${tableId}/transfer`, {
      to_table_id: toTableId,
    }),
  getTable: (tableId: string) => request<TableResponse>("GET", `/api/tables/${tableId}`),

  // The store's published floor plan and kitchen stations (ADR-0072). The app reads this at start to
  // draw the store's real tables and resolve fires to the store's default station.
  floor: () => request<FloorResponse>("GET", "/api/floor"),

  // What a table owes right now, assembled by the edge (roadmap-v3 E5). The till reads this rather
  // than adding up lines and applying a tax rate of its own — the figure shown to the guest and the
  // figure the bill settles against are then the same calculation.
  check: (tableId: string) => request<CheckResponse>("GET", `/api/tables/${tableId}/check`),

  // The store's published price book (roadmap-v3 E5, ADR-0063). Empty until the cloud publishes a
  // menu — a store never guesses a price, and neither does the till. Naming a channel reads that
  // channel's own book, the one the edge prices its orders from (ADR-0066); an edge that predates
  // the parameter ignores it and serves its own, which is also what it prices from.
  menu: (channel?: string) =>
    request<MenuResponse>("GET", menuPath(channel)),

  // Staff mark an item sold out at this store (86), and bring it back. Every device folds the
  // event and greys the item out; the edge refuses a line for it in the meantime.
  markSoldOut: (menuItemId: string) =>
    request<{ menu_item_id: string; sold_out: boolean }>("POST", `/api/menu/${menuItemId}/sold-out`),
  restoreItem: (menuItemId: string) =>
    request<{ menu_item_id: string; sold_out: boolean }>("POST", `/api/menu/${menuItemId}/restore`),

  // How the till groups and orders those items, from the `layout` node published beside the price
  // book (ADR-0066, production-readiness C4). A separate node, so a separate read: a price change
  // relays no buttons and a button moving reprices nothing.
  layout: () => request<LayoutResponse>("GET", "/api/layout"),

  // The money facts the pay pad needs: which notes a guest can hand over, and what the total rounds
  // to in cash (ADR-0105). A country's coinage, published rather than compiled into this app.
  locale: () => request<LocaleResponse>("GET", "/api/locale"),

  addLine: (tableId: string, line: LineRequest) =>
    request<LineResponse>("POST", `/api/tables/${tableId}/lines`, line),
  setLineQuantity: (lineId: string, body: QuantityRequest) =>
    request<LineResponse>("POST", `/api/lines/${lineId}/quantity`, body),

  fireLine: (lineId: string, fire: FireRequest) =>
    request<LineResponse>("POST", `/api/lines/${lineId}/fire`, fire),

  // Send every unsent line on an order in one transaction. The operator's act is "send this order",
  // and the per-line route made it one tap and one round trip each — with half the order reaching
  // the kitchen when one of them failed.
  fireOrder: (orderId: string, fire: FireRequest) =>
    request<LineResponse[]>("POST", `/api/orders/${orderId}/fire`, fire),
  // "Starters away" — the same act narrowed to one course (ADR-0130). A separate route rather than
  // a field on the body, because one of the two is gated and burying that in an optional field
  // would make whether the store needs `courses_enabled` depend on what was in the JSON.
  fireCourse: (orderId: string, courseId: string, fire: FireRequest) =>
    request<LineResponse[]>("POST", `/api/orders/${orderId}/fire/${courseId}`, fire),
  bumpTicket: (bump: BumpRequest) =>
    request<BumpResponse>("POST", "/api/kds/bump", bump),
  recallTicket: (recall: RecallRequest) =>
    request<RecallResponse>("POST", "/api/kds/recall", recall),

  // The guest orders waiting for a member of staff, and the reasons a refusal may cite
  // (ADR-0116). Before these three the hold was reported and never enforced — there was nothing
  // for anyone to press.
  awaitingConfirmation: () =>
    request<WaitingResponse>("GET", "/api/orders/awaiting-confirmation"),
  confirmOrder: (orderId: string) =>
    request<void>("POST", `/api/orders/${orderId}/confirm`),
  rejectOrder: (orderId: string, reasonCodeId: string) =>
    request<void>("POST", `/api/orders/${orderId}/reject`, {
      reason_code_id: reasonCodeId,
    }),

  // The store's managed reason list (ADR-0115) — every active entry, each tagged with the actions
  // it may be cited for. Read once at start beside the price book: a picker that had to fetch its
  // own reasons would open empty for as long as the round-trip took, on a screen where the operator
  // is already mid-act.
  reasonCodes: () => request<ReasonCodesResponse>("GET", "/api/reason-codes"),

  // Void a line, citing a reason the store holds for voiding. The same request either way: the edge
  // decides whether a manager is needed (a fired line) or not (an ordinary cancel), so the till does
  // not have to encode the rule twice. A `403` means the approval is missing or was refused.
  // A line the kitchen never saw, off the order with no reason (ADR-0263).
  removeLine: (lineId: string) => request<LineResponse>("POST", `/api/lines/${lineId}/remove`),
  voidLine: (lineId: string, request_: VoidRequest) =>
    request<LineResponse>("POST", `/api/lines/${lineId}/void`, request_),
  // Void one dish of a combo (ADR-0295 decision 9): `component_index` counts the line's
  // `component_shares` as the live read lists them, and the reason and approver are a line void's.
  voidComponent: (lineId: string, request_: VoidComponentRequest) =>
    request<LineResponse>("POST", `/api/lines/${lineId}/components/void`, request_),

  // Void a bill before it settles. Always needs a manager: a bill is money whether or not the
  // kitchen started. A settled one is refused with a 409 — reversing that is a refund.
  voidBill: (billId: string, request_: VoidRequest) =>
    request<VoidBillResponse>("POST", `/api/bills/${billId}/void`, request_),

  // Void a bill that was paid, whole (ADR-0184): its own permission, a void reason, and the cash
  // back out of this till's drawer. The answer says what to hand back and what the slip did.
  voidSettledBill: (billId: string, request_: VoidRequest) =>
    request<VoidSettledResponse>("POST", `/api/bills/${billId}/void_settled`, request_),
  // A manager asks HQ to correct a paid bill's issued e-invoice (ADR-0250): no money moves, and the
  // till voids the bill only once HQ approves.
  requestCorrection: (billId: string, request_: CorrectionRequestBody) =>
    request<CorrectionRequestResponse>("POST", `/api/bills/${billId}/correction_request`, request_),

  // Money off a bill before it settles. The response is the whole re-priced bill rather than an
  // acknowledgement, so the screen never subtracts a discount itself and arrives at a different tax.
  discountBill: (billId: string, request_: DiscountRequest) =>
    request<DiscountResponse>("POST", `/api/bills/${billId}/discount`, request_),
  // A whole line given away on an open bill, and a line's price changed before its bill opens, each
  // with a reason and, where the person may not, an approver (ADR-0219).
  compLine: (billId: string, comp: CompRequest) => request<CheckResponse>("POST", `/api/bills/${billId}/comp`, comp),
  repriceLine: (lineId: string, reprice: RepriceRequest) =>
    request<RepriceResponse>("POST", `/api/lines/${lineId}/price`, reprice),

  // One fee off one bill (ADR-0159 decision 5). The answer is the bill as it now stands, as the
  // discount's is, so the screen never takes the fee off itself and misses its tax.
  // Takes the store's current tax rates on an unpaid bill (ADR-0355 decision 6).
  retaxBill: (billId: string) => request<CheckResponse>("POST", `/api/bills/${billId}/retax`),
  waiveFee: (billId: string, feeId: string, request_: WaiveFeeRequest) =>
    request<CheckResponse>("POST", `/api/bills/${billId}/fees/${feeId}/waive`, request_),

  // Every counter order still owing money (ADR-0093) — the counter's equivalent of the floor plan.
  // A takeaway order is tableless by design, so without this a cashier would have to be told a ULID
  // to charge one.
  openOrders: () => request<CounterOrder[]>("GET", "/api/orders/open"),
  // The counter starts its own order (ADR-0146): a tableless order and its queue number, on
  // `channel` where the cashier asked the guest, and on the store's walk-in channel without one
  // (ADR-0160 decision 2).
  // With the type and source staff picked from the store's lists (ADR-0260), where they did.
  openOrder: (channel?: string, recording?: { order_type?: string; sale_source?: string }) =>
    request<OpenedOrder>("POST", "/api/orders", { ...(channel === undefined ? {} : { channel }), ...recording }),
  // The line a scanned code names, priced by the edge, which reads a scale's label (ADR-0222).
  scanLine: (orderId: string, code: string) => request<LineResponse>("POST", `/api/orders/${orderId}/scan`, { code }),
  // A weighed item's line from the scale or a typed weight, and what the scale reads (ADR-0223).
  weighLine: (orderId: string, body: WeighRequest) => request<LineResponse>("POST", `/api/orders/${orderId}/weigh`, body),
  readScale: () => request<ScaleResponse>("GET", "/api/scale"),
  // Bar tabs (ADR-0221): open one, numbered for the day; list the open ones; label one where the
  // store keeps labels; and close one nothing was sold on, with the store's reason. A tab opens on
  // `channel` where the cashier asked the guest, and on the store's walk-in channel without one.
  openTab: (channel?: string) =>
    request<OpenedOrder>("POST", "/api/orders", channel === undefined ? { tab: true } : { tab: true, channel }),
  openTabs: () => request<Tab[]>("GET", "/api/tabs"),
  // A delivery order's recipient, kept on the store only (ADR-0265).
  recipient: (orderId: string) => request<RecipientBody>("GET", `/api/orders/${orderId}/recipient`),
  setRecipient: (orderId: string, recipient: RecipientBody) =>
    request<void>("POST", `/api/orders/${orderId}/recipient`, recipient),
  labelTab: (orderId: string, label: string) =>
    request<unknown>("POST", `/api/tabs/${orderId}/label`, { label }),
  closeOrder: (orderId: string, reasonCodeId?: string) =>
    request<unknown>("POST", `/api/orders/${orderId}/close`, reasonCodeId === undefined ? {} : { reason_code_id: reasonCodeId }),
  addOrderLine: (orderId: string, line: OrderLineRequest) =>
    request<LineResponse>("POST", `/api/orders/${orderId}/lines`, line),

  // What is open right now, with the line ids to act on it. The read a device has instead of the
  // fan-out events it was not running to hear: without it a reloaded till draws an empty order and
  // a kitchen display switched on mid-service draws an empty board.
  liveOrders: () => request<LiveOrder[]>("GET", "/api/orders/live"),

  // What the kitchen still has to make (ADR-0161): the live orders, plus each paid order with no
  // table whose food no station has bumped yet. A counter order is paid before it is cooked.
  kitchenOrders: () => request<LiveOrder[]>("GET", "/api/orders/kitchen"),

  // What an order owes, for an order that sits on no table.
  checkOrder: (orderId: string) =>
    request<CheckResponse>("GET", `/api/orders/${orderId}/check`),

  openBill: (tableId: string) =>
    request<BillResponse>("POST", `/api/tables/${tableId}/bill`),

  // Open a bill on an order rather than a table — the counter's path to payment (ADR-0093).
  openBillForOrder: (orderId: string) =>
    request<BillResponse>("POST", `/api/orders/${orderId}/bill`),
  settleBill: (billId: string, settle: SettleRequest) =>
    request<BillResponse>("POST", `/api/bills/${billId}/settle`, settle),
  // One payment towards a bill, recorded as it is taken; the last one settles it (ADR-0220).
  takePayment: (billId: string, take: TakePaymentRequest) =>
    request<TakePaymentResponse>("POST", `/api/bills/${billId}/payments`, take),
  // A card through the card terminal, the card a bill is parked on, and resolving it (ADR-0230).
  takeCard: (billId: string, card: CardRequest) =>
    request<CardResponse>("POST", `/api/bills/${billId}/card`, card),
  parkedCard: (billId: string) => request<ParkedCardResponse>("GET", `/api/bills/${billId}/card`),
  resolveCard: (billId: string, paymentId: string, resolve: ResolveRequest) =>
    request<CardResponse>("POST", `/api/bills/${billId}/card/${paymentId}/resolve`, resolve),
  // Today's settled bills, newest first, and a copy of one's receipt: the original under the same
  // number, marked COPY, and counted (ADR-0164). A bill that has not settled has no receipt to copy.
  settledBills: () => request<SettledBill[]>("GET", "/api/bills/settled"),
  // A package's custom records (ADR-0194): one object type's, newest first, entering one and
  // changing one. No answer carries a personal value; one subject's are read on their own, by a
  // person holding `data.personal.read`, and every read is audited (ADR-0206).
  // One existing object's custom fields (an order, line, bill, table or shift), read and set
  // (ADR-0194, ADR-0206). Neither answer carries a personal value.
  objectCustomFields: (object: string, objectId: string) =>
    request<CustomDataResponse>(
      "GET",
      `/api/custom-fields?object=${encodeURIComponent(object)}&object_id=${encodeURIComponent(objectId)}`,
    ),
  setCustomFields: (body: FieldsRequest) => request<CustomDataResponse>("POST", "/api/custom-fields", body),
  customRecords: (objectTypeId: string) =>
    request<CustomRecordsResponse>("GET", `/api/custom-records?object_type_id=${encodeURIComponent(objectTypeId)}`),
  createCustomRecord: (body: NewRecordRequest) =>
    request<CustomDataResponse>("POST", "/api/custom-records", body),
  changeCustomRecord: (customRecordId: string, body: NewRecordRequest) =>
    request<CustomDataResponse>("POST", `/api/custom-records/${customRecordId}/values`, body),
  // A record's slip, at this till's receipt printer: what the store's receipt template prints for it
  // (ADR-0207 decisions 4 and 5).
  printRecordSlip: (customRecordId: string) =>
    request<RecordSlipResponse>("POST", `/api/custom-records/${customRecordId}/slip`),
  subject: (subjectId: string) => request<SubjectResponse>("GET", `/api/subjects/${subjectId}`),
  // A lookup through the cloud gateway (ADR-0214): the endpoint's declared result, never kept.
  lookup: (body: LookupRequest) => request<LookupResponse>("POST", "/api/gateway/calls", body),
  // What the store has taken today (ADR-0160): `403` unless the person's own role grants
  // `reports.takings.view`, whether or not the store enforces each person's own set.
  takings: () => request<TakingsResponse>("GET", "/api/reports/takings"),
  reprintReceipt: (billId: string) =>
    request<ReprintResponse>("POST", `/api/bills/${billId}/receipt/reprint`),

  // One bill by its id: what it owes, where it has got to and the lines it covers. What the pay
  // screen reads once a table's bill is split, because the table's own check answers for every part.
  billCheck: (billId: string) =>
    request<BillCheckResponse>("GET", `/api/bills/${billId}/check`),
  // The same figures on paper before payment: a pre-bill, unnumbered because nothing has settled
  // (roadmap-v3 B2.1). By bill for the guest paying one part of a split table; by table or order for
  // every open part at once. One outcome per piece of paper, in the order they printed.
  printBillCheck: (billId: string) =>
    request<PrintResponse>("POST", `/api/bills/${billId}/check/print`),
  printTableCheck: (tableId: string) =>
    request<PrintResponse>("POST", `/api/tables/${tableId}/check/print`),
  printOrderCheck: (orderId: string) =>
    request<PrintResponse>("POST", `/api/orders/${orderId}/check/print`),

  // Splitting a bill into parts, and folding parts back together (ADR-0128). Neither carries a PIN:
  // both move amounts already captured, and nothing is created, forgiven or taken out of the store.
  splitBill: (billId: string, split: SplitRequest) =>
    request<SplitResponse>("POST", `/api/bills/${billId}/split`, split),
  mergeBills: (billId: string, merge: MergeRequest) =>
    request<{ bill_id: string }>("POST", `/api/bills/${billId}/merge`, merge),

  openShift: (open: OpenShiftRequest) =>
    request<ShiftResponse>("POST", "/api/shifts", open),
  // The shift open now, or null (F4): what lets a device that reloaded count and close it. Where the
  // store keeps a drawer per till, this device's own till's.
  currentShift: () => request<ShiftResponse | null>("GET", "/api/shifts/current"),
  // Every drawer the store keeps, the model it runs, and which drawer is this device's (ADR-0167).
  drawers: () => request<DrawersResponse>("GET", "/api/shifts"),
  // The cloud link and the outbox, for the status bar (ADR-0137).
  sync: () => request<SyncResponse>("GET", "/api/sync"),
  // The vendor connections the cloud published to this store (ADR-0153).
  integrations: () => request<IntegrationEntry[]>("GET", "/api/integrations"),
  // The printers the store published, and a manager's test page on one.
  printers: () => request<PrinterEntry[]>("GET", "/api/printers"),
  testPrinter: (deviceId: string) =>
    request<TestPrintResponse>("POST", `/api/printers/${deviceId}/test`),
  // The store's tills, and which of them this device, another device or none is (ADR-0112), with
  // the till this device is when the store does not list it: what the Devices screen's *This device*
  // card shows. `403` unless the signed-in person's own role grants `admin.device.manage`, whether
  // or not the store enforces each person's own set.
  terminals: () => request<TerminalsResponse>("GET", "/api/print/agent"),
  // Makes this device that till, exclusively. `200` for each of the three outcomes, which are
  // answers about the store rather than faults in the request, so the screen says which.
  bindTerminal: (agentDeviceId: string) =>
    request<BindResponse>("POST", "/api/print/agent", { agent_device_id: agentDeviceId }),
  // Stops this device being that till: `204` whether or not it was, so a release never says what
  // another device holds.
  releaseTerminal: (agentDeviceId: string) =>
    request<void>("POST", "/api/print/agent/revoke", { agent_device_id: agentDeviceId }),
  countShift: (shiftId: string, count: CountShiftRequest) =>
    request<ShiftResponse>("POST", `/api/shifts/${shiftId}/count`, count),
  // No body unless an approver or a reason is sent, as every close sent before another till's
  // drawer could be closed.
  closeShift: (shiftId: string, close?: CloseShiftRequest) =>
    request<ShiftResponse>("POST", `/api/shifts/${shiftId}/close`, close),
  // Several counted drawers in one act, every one or none (ADR-0167 decision 10).
  batchCloseShifts: (close: BatchCloseRequest) =>
    request<BatchCloseResponse>("POST", "/api/shifts:batch_close", close),
  // Cash paid in or out of the drawer outside a sale, and the drawer opened without one (ADR-0165).
  paidIn: (shiftId: string, movement: CashMovementRequest) =>
    request<ShiftResponse>("POST", `/api/shifts/${shiftId}/paid-in`, movement),
  paidOut: (shiftId: string, movement: CashMovementRequest) =>
    request<ShiftResponse>("POST", `/api/shifts/${shiftId}/paid-out`, movement),
  // Surplus cash taken to the safe, apart from a paid out (ADR-0186 decision 5).
  safeDrop: (shiftId: string, drop: SafeDropRequest) =>
    request<ShiftResponse>("POST", `/api/shifts/${shiftId}/safe-drop`, drop),
  // A shift's X and the store's, which reset nothing, and their paper (ADR-0187 decision 4); and a
  // handover's slip printed again (decision 3).
  shiftX: (shiftId: string) => request<ShiftXResponse>("GET", `/api/shifts/${shiftId}/x`),
  storeX: () => request<StoreXResponse>("GET", "/api/shifts:x"),
  printX: (shiftId?: string) =>
    request<PrintXResponse>("POST", "/api/shifts:print_x", shiftId === undefined ? {} : { shift_id: shiftId }),
  reprintHandoverSlip: (shiftId: string) =>
    request<HandoverSlipPrintResponse>("POST", `/api/shifts/${shiftId}/handover-slip/print`),
  openDrawer: (open: OpenDrawerRequest) =>
    request<OpenDrawerResponse>("POST", "/api/drawer/open", open),

  // Redeem a pairing code for a device token, and keep the token **and the edge it came from** so
  // every later call carries the one against the other (ADR-0084, ADR-0111). Pairing itself is
  // unauthenticated — it is how a device obtains the token.
  //
  // `base` is empty for a till served by the box it is pairing with, which is every in-store device
  // and is what keeps its requests root-relative. A shell pairing against a named edge passes that
  // origin, and it is stored beside the token because a token is only meaningful against the edge
  // that issued it.
  pair: async (code: string, base = ""): Promise<PairAccepted> => {
    const accepted = await request<PairAccepted>("POST", "/api/pair", { code }, base);
    rememberPairing(base, accepted.device_token);
    return accepted;
  },

  // Which devices this store has admitted (ADR-0091, production-readiness O1). Behind the paired
  // gate: a device that is itself paired may list and retire the others, which is as strong as
  // pairing and no stronger — the edge has no operator identity offline.
  pairedDevices: () => request<PairingState>("GET", "/api/pair/devices"),

  // Retire a device, or every device when `deviceId` is null — the break-glass that re-pairs the
  // whole store. Answers `204`; a `503` means the durable registry could not be written, so the
  // device may still be paired after a restart and the screen must not claim otherwise.
  revokeDevice: (deviceId: string | null) =>
    request<void>("POST", "/api/pair/revoke", deviceId === null ? {} : { device_id: deviceId }),

  // Mint the pairing code for the next device (ADR-0118). Behind **both** gates — this till must be
  // paired *and* a manager must be signed in on it — because issuing a credential is a stronger act
  // than retiring one. A `403` means the signed-in person lacks the permission, not that the till
  // needs to pair again.
  //
  // Replaces whatever code was live, including the one the store server minted at boot. The reply is
  // the only copy: show it, and mint again if it is lost.
  mintPairingCode: () => request<MintedCode>("POST", "/api/pair/codes"),

  // Whether this store server holds its device credential yet (ADR-0050, ADR-0086). A store that is
  // not provisioned for a cloud does not mount the route at all, so a rejection here means "there is
  // nothing to activate", not "the store is broken" — the caller carries on to the counter, which
  // trades offline regardless (ADR-0001).
  activation: () => request<ActivationStanding>("GET", "/api/activation"),

  // What a box being claimed shows (ADR-0148): served by `pos-edge claim` alone, before the box has
  // a store, a store server or a paired device. Unauthenticated, and loopback-only on the box.
  claimStatus: () => request<ClaimStatus>("GET", "/api/claim"),

  // Exchange the activation code from the store's setup sheet for the box's device credential
  // (ADR-0050). Unauthenticated, like pairing: a fresh box holds no token yet. The credential stays
  // on the box — the answer carries the device id alone.
  activate: (code: string) => request<ActivateAccepted>("POST", "/api/activate", { code }),

  // Who (if anyone) is signed in on this device (S0b). Throws `isUnauthorized` if the device is not
  // paired, which the app treats the same as a missing token — route to pairing.
  session: () => request<SessionState>("GET", "/api/session"),
  // A kiosk signs in as its own staff record, with no PIN (ADR-0224 decision 4).
  kioskSignIn: () => request<{ employee_id: string }>("POST", "/api/session/kiosk"),

  // Sign a member of staff in with their badge code and PIN (S0b, ADR-0084). Returns a structured
  // result rather than throwing on a wrong PIN, and throws where the store server failed, so the screen can show the attempts left or the
  // lockout countdown. The PIN is sent once and never stored.
  signIn: async (code: string, pin: string): Promise<SignInResult> => {
    // Takes the base at its own call site, as `request()` does. Changing only `request()` would ship
    // a shell that can read the floor and settle a bill but can never sign an employee in — a worse
    // failure than not shipping one, since the three session routes are covered precisely so a second
    // origin can sign in (ADR-0111).
    const response = await fetch(edgeBase() + ("/api/session/sign-in" satisfies EdgeUrlFor<"POST">), {
      method: "POST",
      headers: authHeaders(true),
      body: JSON.stringify({ code, pin }),
      signal: timeLimit("POST", "/api/session/sign-in"),
    });
    observe(response);
    if (response.ok) {
      const body = (await response.json()) as { employee_id: string };
      return { ok: true, employeeId: body.employee_id };
    }
    // The body decides, not the status: a refused sign-in and an unpaired device are both `401`, and
    // reading the status alone dropped the device token on every mistyped PIN — the tablet bounced
    // back to pairing, and the screen's three refusal messages could never be reached.
    // A kiosk refuses a right PIN from someone who may not leave it (ADR-0224 decision 4).
    if (response.headers.get("pos-error-reason") === "KIOSK_EXIT_NOT_ALLOWED") {
      return { ok: false, outcome: "kiosk_exit_not_allowed" };
    }
    const body = await response.text().catch(() => "");
    const refusal = signInRefusal(body);
    if (refusal !== undefined) {
      return refusal;
    }
    // Not a refusal, so a `401` is the paired gate: this device must pair again, which is the one
    // case that clears the token.
    if (response.status === 401) {
      clearDeviceToken();
      throw new ApiError(401, "pair this device to reach the edge");
    }
    // Anything else is the store server failing, and says nothing of the code or the PIN.
    throw new ApiError(response.status, body.trim() || response.statusText, response.headers.get("pos-error-reason"));
  },

  // Sign the current employee out on this device (S0b). The device stays paired; the next command
  // needs a fresh sign-in.
  signOut: async (): Promise<void> => {
    const response = await fetch(edgeBase() + ("/api/session/sign-out" satisfies EdgeUrlFor<"POST">), {
      method: "POST",
      headers: authHeaders(false),
      signal: timeLimit("POST", "/api/session/sign-out"),
    });
    // The two session calls bypass `request()` on purpose — one reads a structured refusal, the
    // other wants no body at all — so each observes the answer at its own call site. A client that
    // only stamped `request()` would learn nothing from the three routes a second origin most needs.
    observe(response);
    // Turned away at a gate, nobody is signed in on this device, which is what was asked for. Any other
    // failure leaves the person signed in, for all the till knows.
    if (!response.ok && response.status !== 401 && response.status !== 403) {
      throw new ApiError(response.status, response.statusText, response.headers.get("pos-error-reason"));
    }
  },
};
