// A walk-in that is not on the edge until its first item (UX-16).
//
// **New order** at the counter used to open an order on the edge at the tap. A guest who changed
// their mind before ordering left that order behind: it had a queue number and nothing on it, so the
// counter list — which shows what is owed — never listed it, and nothing could ever close it. The
// counter now opens the order screen on a draft, `/order/new`, and the order is opened on the edge
// by the first item added, on the channel the guest chose. Leaving before then leaves nothing.
//
// A first open the edge refuses opened nothing, so the next tap may try again. A first open with no
// answer may have opened an order, and the till cannot tell which open order is this draft's: the
// edge mints the id and its read names no opener. So the draft opens nothing more. Every later tap
// says the order is not confirmed, and the operator goes back and starts again (ADR-0204 decision
// 5). Never two orders from one draft.

import { createSignal } from "solid-js";

import { ApiError } from "../api/client";
import { t, type MessageKey } from "../i18n";
import { Unconfirmed } from "../lib/errors";
import { offeredTypes, type OrderRecording, typeLabel } from "./order-channels";
import { queueNumberFor, refreshQueueNumbers } from "./queue-numbers";
import { DINE_IN, startWalkIn, walkInEatenIn, walkInKey, walkInOrderChannel, walkInSalesChannel } from "./store";

/** The order screen's id for a walk-in not opened yet. Never a real order's, which are ULIDs. */
export const DRAFT = "new";

const [channel, setChannel] = createSignal<string | undefined>(undefined);
// The type and source staff picked from the store's lists (ADR-0260), recorded when the draft opens.
const [recording, setRecording] = createSignal<OrderRecording | undefined>(undefined);
let opening: Promise<string> | null = null;
// The type each walk-in this till opened was given, for its heading.
const openedTypes = new Map<string, string>();
let unconfirmed = false;

/** Starts a draft walk-in on `chosen` (the guest's answer, or none) and answers where it opens. */
export function draftWalkIn(chosen?: string, recorded?: OrderRecording): string {
  setChannel(chosen);
  setRecording(recorded);
  opening = null;
  unconfirmed = false;
  return `/order/${DRAFT}`;
}

/** The channel a draft prices its menu at: the guest's answer, else the store's walk-in channel. */
export function draftChannel(): string {
  return channel() ?? walkInSalesChannel();
}

/** Whether a walk-in is eaten in, as `walkInEatenIn` answers, a draft's from the guest's answer. */
export function eatenIn(orderId: string): boolean | undefined {
  if (orderId !== DRAFT) {
    return walkInEatenIn(orderId);
  }
  const chosen = channel();
  return chosen === undefined ? undefined : chosen === DINE_IN;
}

/**
 * The key the order screen adds a line under. On a draft the order is opened first — once, however
 * many items are tapped while it opens — and the screen moves to the real order's address. Throws
 * the edge's refusal, after which a tap may open again, or `Unconfirmed` once an open went
 * unanswered, for that tap and every later one on the draft.
 */
export async function keyToAddTo(
  orderId: string,
  key: string,
  moveTo: (path: string) => void,
): Promise<string> {
  if (orderId !== DRAFT) {
    return key;
  }
  if (unconfirmed) {
    throw new Unconfirmed(t("order.draft_unconfirmed"));
  }
  const tried = (opening ??= startWalkIn(channel(), recording()));
  let opened: string;
  try {
    opened = await tried;
  } catch (caught) {
    if (caught instanceof ApiError) {
      // Refused: nothing opened, so the next tap may ask again.
      if (opening === tried) {
        opening = null;
      }
      throw caught;
    }
    unconfirmed = true;
    throw new Unconfirmed(t("order.draft_unconfirmed"));
  }
  const type = recording()?.order_type;
  if (type !== undefined) {
    openedTypes.set(opened, type);
  }
  moveTo(`/order/${opened}`);
  return walkInKey(opened);
}

/**
 * The counter order a weighed item is weighed onto (ADR-0223): a draft walk-in is opened first, as
 * the first item tapped opens it, so a weighed item may be the first one sold; an open walk-in is
 * itself; a table has none, and answers `undefined`.
 */
export async function openDraftOrder(
  walkIn: boolean,
  orderId: string,
  key: string,
  navigate: (path: string, options: { replace: boolean }) => void,
): Promise<string | undefined> {
  if (!walkIn) return undefined;
  if (orderId !== DRAFT) return orderId;
  let opened: string | undefined;
  await keyToAddTo(orderId, key, (path) => {
    opened = path.slice(path.lastIndexOf("/") + 1);
    navigate(path, { replace: true });
  });
  return opened;
}

/** The till's words for each sales channel a walk-in can be on. */
const CHANNEL_WORDS: Readonly<Record<string, MessageKey>> = {
  SALES_CHANNEL_DINE_IN: "counter.eat_in",
  SALES_CHANNEL_TAKEAWAY: "counter.take_away",
  SALES_CHANNEL_DELIVERY: "x.type_delivery",
};

/**
 * What a walk-in is, in words: HQ's name for the type it was opened as when the store lists it, else
 * its channel in the till's words ("Giao hàng"), or `undefined` when the till knows neither.
 */
export function walkInTypeName(orderId: string): string | undefined {
  const type = orderId === DRAFT ? recording()?.order_type : openedTypes.get(orderId);
  const offered = offeredTypes().find((candidate) => candidate.order_type === type);
  if (offered !== undefined) return typeLabel(offered);
  const channelKey = CHANNEL_WORDS[orderId === DRAFT ? draftChannel() : walkInOrderChannel(orderId)];
  return channelKey === undefined ? undefined : t(channelKey);
}

/**
 * A walk-in's heading (UX Phase 1, ux-store #9): the type it was opened as — HQ's name for a type
 * the store lists, else its channel in the till's words — and the number the guest is called by
 * once it has one, "Mang về · Số 9". It read "Counter order" whatever was chosen, with no number.
 */
export function walkInHeading(orderId: string): string {
  const name = walkInTypeName(orderId) ?? t("order.walk_in");
  const number = orderId === DRAFT ? undefined : queueNumberFor(orderId);
  // A walk-in reopened after a reload has lost the number its open returned: the counter list has
  // it. The read is throttled and keeps what it holds, so asking from a heading costs one request.
  if (orderId !== DRAFT && number === undefined) {
    void refreshQueueNumbers([orderId]);
  }
  return number === undefined ? name : t("order.walk_in_numbered", { type: name, number });
}
