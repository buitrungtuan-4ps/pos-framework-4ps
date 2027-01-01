// The store's shape and the one Solid store every slice reads and writes (`../store.ts` is the
// public surface). The fallback floor and station a till draws before the store's own sync.

import { createStore, produce } from "solid-js/store";
import type { ComponentShare } from "../combo";
import type { LineChoice } from "../line-choices";
import type { LinkStatus } from "../../api/live";
import type { DrawersResponse, SyncResponse } from "../../api/schemas";
import type { Money, NumberFormat } from "../../lib/money";
import type { CourseResponse } from "../../api/schemas";
import type { LayoutCategory } from "../../api/schemas";
import type { MenuItemResponse, ModifierGroup } from "../../api/schemas";
import type { CountBreakdown, ReasonCodeEntry } from "../../api/schemas";

export interface OrderLine {
  // The edge's id, or a provisional one beginning `PENDING` while the edge has not answered.
  orderLineId: string;
  orderId: string;
  name: string;
  quantityMilli: number;
  lineTotal: Money;
  state: string;
  // Whose dish it is, when the store assigns seats. Absent means the table, which is every line on
  // a store that does not do seats and every line nobody assigned on one that does.
  seat?: number;
  // What was chosen when the line was added (ADR-0127). Ids, because that is what the event carries;
  // `modifierNames` turns them into words against the price book the till already holds.
  //
  // `sales.order_line.added` has carried these since the field was added, and this fold dropped them
  // — so a line read "Margherita" whether the server picked 25cm or 30cm, on the order screen and on
  // the kitchen board alike. The price was right and the caption said nothing.
  modifierMenuItemIds: string[];
  // The same choices as a tree (ADR-0291), when the line carries one: each with its group, its
  // quantity and the choice it was made for (`./line-choices`). Absent on a line from an edge or a
  // device older than the tree, which `modifierMenuItemIds` still describes.
  modifierChoices?: LineChoice[];
  // When the line went to the kitchen, as the edge recorded it. Absent while it is still on the pad.
  //
  // The edge takes it from the firing event's own envelope, so a kitchen board that reloads
  // mid-service still counts from when the food was ordered rather than from its own start-up. A
  // *live* fire arriving on the fan-out carries no time — the fan-out sends only a type and a
  // payload — so the fold below stamps this device's clock, which is right to within the latency of
  // the message that just arrived; the next read of `/api/orders/live` replaces it with the edge's.
  firedTime?: string;
  // The course this line goes out on, when the store runs courses (ADR-0130). Absent means the line
  // is on no course, which is every line on a store that has authored none — and a fire-by-course
  // never sweeps one up.
  courseId?: string;
  // The kitchen station the line was fired to, from the firing event. Absent while it is on the pad,
  // and on a line an older edge fired without saying — the board shows those under "all stations".
  stationId?: string;
  // Whether a guest note was written for the line, and its text while the edge holds it (ADR-0157).
  // The text never enters the log, so after the edge restarts `notePresent` stays and `note` is gone:
  // `noteLost` is that case, and every screen says it rather than drawing nothing.
  notePresent?: boolean;
  note?: string;
  // The item it sells, where this device added it: how the edge's event finds the line it confirms.
  menuItemId?: string;
  // For a combo, each dish still on the line and its share of the total, as the edge split it
  // (ADR-0295, `./combo`). Absent on every other line, and from an edge that does not send them.
  componentShares?: ComponentShare[];
  // The dish (its `component_index`) whose void is on its way to the edge: painted at the tap, gone
  // with the edge's answer or the next read.
  voidingDish?: number;
  // Painted before the edge confirmed it (ADR-0173 decision 4): no amount is shown, and payment
  // waits, until the edge's event or a read of the open orders brings the line's own figures.
  pending?: boolean;
}

// A kitchen station the store published (`GET /api/floor`), for the board's station filter.
export interface Station {
  id: string;
  name: string;
  // How long a ticket at this station waits, in seconds, before the board marks it late.
  lateAfterSeconds: number;
}

// How long a ticket waits before the board marks it late when nothing says otherwise: a ticket whose
// station the store did not publish, or an edge too old to send each station's own threshold. Ten
// minutes, what every board used before a station could say (ADR-0160 decision 2).
export const DEFAULT_LATE_AFTER_SECONDS = 600;

export interface TableCard {
  id: string;
  label: string;
  state: string;
  // The area the store put this table in ("Terrace", "Bar"), and where it sits in the floor editor's
  // grid. Both are published (ADR-0072) and both were being dropped on the way in, which is why the
  // floor was one undifferentiated list in publication order rather than a picture of the room.
  //
  // `areaName` is empty for a plan with no areas; `position` is absent for a table nobody placed —
  // a real state, not an error, and the screen lays those out in reading order instead.
  areaName: string;
  seats: number;
  position?: { column: number; row: number };
}

// One area of the floor, with its tables in the order they should be drawn.
export interface FloorArea {
  name: string;
  tables: TableCard[];
}

export interface ShiftInfo {
  shiftId: string;
  state: string;
  expected?: Money;
  counted?: Money;
  variance?: Money;
  // What came of printing the shift report, on the close that printed one (ADR-0100 tokens).
  reportPrint?: string;
  // Cash paid in and out of the drawer outside a sale so far (ADR-0165). The edge's totals, never
  // added up here: a device reads them back rather than counting events it may have seen twice.
  paidIn?: Money;
  paidOut?: Money;
  // Cash taken to the safe so far (ADR-0186 decision 5), apart from what was paid out.
  dropped?: Money;
  // Still open past the business day it opened on, which the Shift screen flags (ADR-0167
  // decision 11). The edge's judgement, read with the shift: the till keeps no business day.
  dayEnded?: boolean;
  // At its close, the paid bills voided at this till during the shift and their cash (ADR-0184).
  voided?: { bills: number; cash_returned: Money };
  // Whose the drawer is, where the store assigns drawers: an id, never a name (decision 9).
  assignee?: string;
  // At its close, the count note by note where it was counted so (ADR-0186), for the close card.
  counting?: CountBreakdown;
}

export interface StoreShape {
  link: LinkStatus;
  // The floor the app draws — the store's published tables once `applyFloor` applies them, and a
  // sensible default until it does (the never-blank config contract, ADR-0072).
  floor: TableCard[];
  // The station a fire and a bump route to when no per-item rule applies — the store's published
  // default station once synced, and a bootstrap fallback until then. The edge re-derives a fired
  // line's station from the published routing, so this is only the fallback the caller carries.
  defaultStation: string;
  tableState: Record<string, string>;
  tableOrder: Record<string, string>;
  orderTable: Record<string, string>;
  lines: Record<string, OrderLine>;
  // The bills open on each table, oldest first: one for an ordinary table, one per unpaid part once
  // its bill has been split (ADR-0128). A list because each part is paid on its own and the table
  // waits for the last of them — a single bill per table sent a split table to be cleaned when its
  // first guest paid, and dropped the rest of its order off the kitchen board.
  openBills: Record<string, string[]>;
  // The tables where a part of a split bill has been paid while another still owes. What a void of
  // the last open part needs: that meal is finished, so the table goes on to be cleaned rather than
  // back to occupied (`docs/pos-spec.md` §5). Cleared when the table's last bill closes.
  paidPart: Record<string, true>;
  // When each seated table's guests sat down, as an ISO time, for the floor plan's "seated 25 min".
  // Keyed by table, so it is never larger than the floor. From `seated_times` on the floor read; a
  // table seated while this device watched is stamped with this device's clock until the next floor
  // read replaces it with the edge's, the way a fired line's time is.
  seatedAt: Record<string, string>;
  // The store's own price book, from `GET /api/menu` (roadmap-v3 E5, ADR-0063). Empty until the edge
  // serves it — a store never guesses a price, so the till shows nothing to sell rather than a list
  // compiled into the app.
  menu: MenuItemResponse[];
  // How the till groups and orders those items, from `GET /api/layout` (ADR-0066, C4). Empty means
  // the console has laid nothing out — the till then draws the flat price book, which is what it drew
  // before the `layout` node had a reader at all.
  layout: LayoutCategory[];
  // The store's currency, from the same `GET /api/menu` read as the price book (roadmap-v3 E5). The
  // edge is the authority: it comes from the synced `locale` node (ADR-0074), which a store outside
  // Vietnam sets to its own. `null` until the price book loads — a screen that needs a currency
  // before then has no answer, and `storeCurrency()` says which fallback it uses and why.
  currency: string | null;
  // The two published store facts the till has to obey, from the same `GET /api/menu` read as the
  // price book. `tipsEnabled` gates the tip entry; `acceptedTender` gates the tender buttons.
  // `null` for either means "the price book has not loaded yet"; for `acceptedTender` a loaded
  // `null` means the store restricts nothing, which is why the accessor below distinguishes them.
  tipsEnabled: boolean;
  // Whether the store assigns items to seats, from `GET /api/menu`. False until the read lands, so
  // a till that has not synced offers no picker rather than offering one the edge would refuse.
  seatsEnabled: boolean;
  // The store's modifier groups, from the same `GET /api/menu` read as the price book (ADR-0127).
  // Empty until it lands and on every store that has published none, which is every store today —
  // and the till then asks nothing, exactly as it did before the field existed.
  modifierGroups: ModifierGroup[];
  // The counter's price books and their groups, from `GET /api/menu?channel=` (ADR-0066), keyed by
  // the sales channel each is read for. A walk-in is priced by the edge at its order's channel, and a
  // store may price takeaway apart from the dining room, so the counter shows the book of the
  // channel its walk-ins open on rather than `menu`: takeaway's, always read, and the dining room's,
  // read where the store's walk-ins are eaten in. Where the store prices only the dining room the
  // edge serves that book for every channel, and they are the same.
  walkInMenu: Record<string, MenuItemResponse[]>;
  walkInModifierGroups: Record<string, ModifierGroup[]>;
  // What kind of shop this is, from the same read. `docs/ui-ux.md` §3: the store profile decides the
  // starting screen and the flow — *"same components, different assembly, not three applications"*.
  //
  // Both start **true**, which is not the same choice as `seatsEnabled` starting false and is made
  // for the same reason: these gate what the till *removes*, not what it offers. A till that has not
  // synced yet must not hide the floor plan from a table-service store on the strength of a read
  // that has not landed — so the unsynced state is the common profile, and a counter store loses the
  // floor a moment after its price book arrives.
  tablesEnabled: boolean;
  kdsEnabled: boolean;
  // Whether the store groups its lines into courses, from the same `GET /api/menu` read (ADR-0130).
  // False until it lands, for `seatsEnabled`'s reason rather than `tablesEnabled`'s: it gates what
  // the till *offers*, so an unsynced till offers no course control rather than one the edge would
  // refuse.
  coursesEnabled: boolean;
  // The store's courses, in the service order the compiler emitted. Rendered in the order given and
  // never sorted again here: the sequence is the entity's whole meaning, and a second place deciding
  // it is a second place for it to be decided differently.
  courses: CourseResponse[];
  // The seat the next items go to, per table. Absent means "the table", which is every line on
  // every store that does not do seats — and the honest default even on one that does, because a
  // server who has not said whose dish it is has not said.
  seatForTable: Record<string, number>;
  acceptedTender: string[] | null;
  // The store's tip keys, whole percentages in its order, from the same read (ADR-0160 decision 2).
  // `null` until the read lands, and from an edge older than the setting: the till then offers the
  // three keys it always did. An empty array is a real answer: the store offers no tip key, and the
  // pay screen shows no tip row.
  tipPercents: number[] | null;
  // The most guests the pay screen's even split offers, from the same read (ADR-0160 decision 2).
  // `null` until the read lands, and from an edge older than the setting: two to six, as always.
  splitWaysMax: number | null;
  // The channel the counter opens a walk-in on, from the same read (ADR-0160 decision 2):
  // `WALK_IN_CHANNEL_TAKEAWAY`, `_DINE_IN` or `_ASK`. `null` until the read lands, and from an edge
  // older than the setting, which opens every walk-in for takeaway.
  walkInChannel: string | null;
  // Whether the store takes payment only against a fresh printed check, from the same read
  // (ADR-0218): `false` until it lands, and from an edge older than the setting, whose own settle
  // still refuses.
  checkBeforePayment: boolean;
  // How the store stands with its country (ADR-0390): the till warns while it is not `COUNTRY_ACTING`.
  countryStanding: string;
  // Whether a manager may ask HQ to correct a paid bill with an e-invoice (`einvoice.invoiced_correction`).
  mayAskHqCorrection: boolean;
  // Which ways the store takes a discount, from the same read (ADR-0314 decision 5): a
  // `DISCOUNT_ENTRY_*` token. An amount only until the read lands, and from an edge older than the
  // setting, which takes nothing else.
  discountEntry: string;
  // Whether the store takes a bill in parts, one payment at a time (ADR-0220): the even split.
  partPayments: boolean;
  // The sales channel of each walk-in whose channel the till knows: the one this till opened it on,
  // or the one the edge's live read names. A walk-in it has no channel for is on the store's.
  walkInChannels: Record<string, string>;
  // The notes this store's guests carry, from `GET /api/locale` (ADR-0105). `null` means the locale
  // read has not landed; an empty array is a real answer and means "the exact amount only". The
  // difference matters, because the fallback below applies to the first and not the second.
  cashDenominations: number[] | null;
  // What this country's cash rounds to, in minor units, from `GET /api/locale` (ADR-0105) — 1,000
  // for Vietnam's smallest note, 100 paise for India's rupee. `null` covers both "the read has not
  // landed" and "this country rounds nothing", Japan being the second. One field for the two,
  // because the till does the same thing either way: it rounds nothing, which is the answer that
  // cannot be wrong.
  cashRoundingIncrement: number | null;
  // How many decimal places this store's currency has, from `GET /api/locale` (ADR-0134). `null`
  // means the read has not landed, and the compiled-in fallback covers that window — unlike the
  // cash increment, where `null` is also a real published answer.
  currencyExponent: number | null;
  numberFormat: NumberFormat | null;
  // The store's managed reason list, from `GET /api/reason-codes` (ADR-0115). Empty until the read
  // lands — and empty is never a real answer here, because the edge falls back to the framework
  // default set when nothing is published. A picker with nothing in it therefore means "the read has
  // not happened", which is why the control that opens one is disabled rather than opening blank.
  reasonCodes: ReasonCodeEntry[];
  // Lines a station has marked prepared (`kitchen.ticket.bumped`). Folded from the fan-out, not held
  // per-screen, so every KDS agrees a ticket is done (#44). Each holds the time of its bump by the
  // store server's clock, which a recall names (ADR-0364), and "" while a bump this device sent is
  // not yet confirmed.
  bumped: Record<string, string>;
  // How long after a bump its ticket can be brought back, in seconds, from `GET /api/floor`. 0 until
  // it is read, and on a store that brings none back: no board offers it.
  recallSeconds: number;
  // The delivery orders whose vendor was told they were ready before the kitchen brought their ticket
  // back: their ticket says a rider may be on the way (ADR-0364 decision 10).
  toldReady: Record<string, boolean>;
  // The number the guest was given for each counter order on a kitchen board or the pass, keyed by
  // order id. Read from the counter list (`GET /api/orders/open`), the one read that carries it:
  // the live orders do not. Kept only for orders with a ticket still on a board, so it is never
  // larger than the service in progress.
  queueNumbers: Record<string, number>;
  // The orders still owing money, table and counter alike: what the kitchen board works from. Read
  // at boot from `GET /api/orders/live`, grown by a line on a new order, and shrunk by a settle.
  //
  // The board used to derive this from `tableOrder`, which never drops an order when its bill
  // settles — only when the table is seated again — and holds no counter order at all. So a
  // settled table's unbumped lines stayed on the board until somebody sat there, and a takeaway
  // order the kitchen had to cook never appeared on it.
  liveOrders: Record<string, boolean>;
  // Paid orders with no table whose food the kitchen has not bumped yet (ADR-0161): a counter or
  // delivery order is paid before it is cooked, so paying must not take it off the board. From
  // `GET /api/orders/kitchen` at boot, and from a settle of an order that sits on no table.
  kitchenOrders: Record<string, boolean>;
  // Which order each bill bills, so a settle — which names only the bill — can end its order.
  billOrder: Record<string, string>;
  // The kitchen stations the store published, for the board's filter.
  stations: Station[];
  shift: ShiftInfo | null;
  // Every drawer the store keeps, from `GET /api/shifts` (ADR-0167): the model the store server runs
  // and any it waits to change to, which drawer is this device's own, and each drawer's shift. Null
  // until the first read, and from an edge too old to serve it, which keeps one drawer.
  drawers: DrawersResponse | null;
  // The cloud link and the outbox (ADR-0137), polled by the status bar. Null until the first read,
  // and on an edge that predates the route — the bar then says nothing about the cloud, which is
  // what it said before.
  sync: SyncResponse | null;
}

const tid = (code: string): string => code.padStart(26, "0");

// The fallback floor the app draws before the store's real layout syncs from config, and if a store
// has none published (never-blank, ADR-0072). Replaced wholesale by `applyFloor` once the edge serves
// the published plan.
const DEFAULT_FLOOR: readonly TableCard[] = Array.from({ length: 8 }, (_, index) => {
  const number = index + 1;
  return {
    id: tid(`T${number.toString().padStart(2, "0")}`),
    label: String(number),
    state: "TABLE_STATE_FREE",
    // No area and no seat count, because the fallback is not a room anybody measured — it is eight
    // tables so a till that has never synced can still take an order. It draws in reading order.
    areaName: "",
    seats: 0,
  };
});

// The fallback station a fire/bump carries until the store publishes a station plan (never-blank).
const DEFAULT_STATION = tid("S01");

const [state, setState] = createStore<StoreShape>({
  link: "connecting",
  floor: DEFAULT_FLOOR.map((table) => ({ ...table })),
  defaultStation: DEFAULT_STATION,
  tableState: Object.fromEntries(DEFAULT_FLOOR.map((table) => [table.id, table.state])),
  tableOrder: {},
  orderTable: {},
  lines: {},
  openBills: {},
  paidPart: {},
  seatedAt: {},
  menu: [],
  layout: [],
  currency: null,
  // Closed until the edge says otherwise: a till that offers a tip the store does not take is worse
  // than one that waits a moment for the price book.
  tipsEnabled: false,
  seatsEnabled: false,
  coursesEnabled: false,
  courses: [],
  modifierGroups: [],
  walkInMenu: {},
  walkInModifierGroups: {},
  tablesEnabled: true,
  kdsEnabled: true,
  seatForTable: {},
  acceptedTender: null,
  tipPercents: null,
  splitWaysMax: null,
  walkInChannel: null,
  checkBeforePayment: false,
  countryStanding: "COUNTRY_ACTING",
  mayAskHqCorrection: false,
  discountEntry: "DISCOUNT_ENTRY_AMOUNT",
  partPayments: false,
  walkInChannels: {},
  cashDenominations: null,
  cashRoundingIncrement: null,
  currencyExponent: null,
  numberFormat: null,
  reasonCodes: [],
  bumped: {},
  recallSeconds: 0,
  toldReady: {},
  queueNumbers: {},
  liveOrders: {},
  kitchenOrders: {},
  billOrder: {},
  stations: [],
  shift: null,
  drawers: null,
  sync: null,
});

export { state, setState };

// The prefix of a provisional id: a line, or an order, this device painted before the edge answered
// (`./optimistic`).
export const PENDING = "pending:";

// Changes the store as one draft. For `./optimistic`, which paints and rolls back its own acts.
export function updateStore(change: (draft: StoreShape) => void): void {
  setState(produce(change));
}
