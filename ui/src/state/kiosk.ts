// A kiosk's order (ADR-0224 decisions 4 and 5): a guest's taps ring the kiosk's own tableless
// order, opened on the first; the guest sends it to be paid at the counter, which opens its bill,
// and is shown the number it is called by. The kiosk signs in as its own staff record, which the
// edge holds to opening an order, ringing and removing its lines, and sending it to be paid.
//
// An order nobody touches for the store's `kiosk.abandon_seconds` is given up: its unsent lines are
// voided and the order closed citing `ABANDONED`, the framework's reason, where the store's list
// gives it. A list that does not is never answered with another reason: the order is then left open
// for staff, who see it among the counter's orders, and the kiosk starts over. An order sent to be
// paid is never touched.

import { createSignal } from "solid-js";

import { ApiError, api, menuPath, revalidate } from "../api/client";
import type { CheckResponse, MenuResponse, ReasonCodesResponse } from "../api/schemas";
import type { Money } from "../lib/money";
import { askedGroups, type Choice, flatModifiers, type MenuView, wireChoices } from "./options";
import { tenderAccepted } from "./store";

const cardAccepted = () => tenderAccepted("PAYMENT_METHOD_CARD");

/** The framework's reason for an order a guest walked away from (`pos_proto::reason_codes`). */
const ABANDONED = "ABANDONED";
/** A guest's own change of mind, the reason a removed line cites where the store gives it. */
const CHANGED_MIND = "CUSTOMER_CHANGED_MIND";

export type KioskItem = MenuResponse["items"][number];
export interface KioskLine {
  readonly lineId: string;
  readonly item: KioskItem;
  /** What the guest chose for it: a size, toppings, a combo's dishes. */
  readonly choices: readonly Choice[];
  readonly quantity: number;
}
export type KioskPhase = "start" | "ordering" | "done" | "closed";
/**
 * A card at the kiosk (ADR-0230 decision 7): not offered, offered, out to the terminal, taken,
 * declined, or unknown, which only staff resolve. `none` where the store has no terminal.
 */
export type KioskCard = "none" | "offered" | "busy" | "paid" | "declined" | "unknown";

const [phase, setPhase] = createSignal<KioskPhase>("start");
const [lines, setLines] = createSignal<readonly KioskLine[]>([]);
const [queueNumber, setQueueNumber] = createSignal<number | null>(null);
const [refusal, setRefusal] = createSignal<unknown>(null);
const [card, setCard] = createSignal<KioskCard>("none");
/** What the order comes to and what it is made of, as the edge answers it; `null` until it has, never a sum of ours. */
const [check, setCheck] = createSignal<CheckResponse | null>(null);
const [kioskMenu, setKioskMenu] = createSignal<MenuResponse | null>(null);
/** The dish whose choices are being asked, if one is. */
const [choosing, setChoosing] = createSignal<KioskItem | null>(null);
let menuTag: string | null = null;
let orderId: string | null = null;
/** The bill the guest sent to be paid, and what it owes, for a card at the kiosk. */
let sentBill: { readonly id: string; readonly due: Money } | null = null;
let reasons: ReasonCodesResponse["reasons"] = [];

export { card, check, choosing, lines, phase, queueNumber, refusal, setChoosing };

/**
 * What a guest may order here: an item that sells on its own at a set price. A size or a topping is not
 * a dish: what a non-combo item's group offers is left out, as on the guest page (`guest/menu.js`).
 */
export function kioskItems(menu: MenuResponse | null): KioskItem[] {
  if (menu === null) return [];
  const asked = new Set(menu.items.filter((item) => item.kind !== "ITEM_KIND_COMBO").flatMap((item) => item.modifier_group_ids));
  const options = new Set(
    menu.modifier_groups.filter((group) => asked.has(group.modifier_group_id)).flatMap((group) => group.member_menu_item_ids),
  );
  const sellsAlone = (item: KioskItem) => item.standalone !== false && !options.has(item.menu_item_id);
  return menu.items.filter((item) => sellsAlone(item) && !item.sold_by_weight && item.open_price === undefined);
}

/** The items on the kiosk's menu as last read. */
export const offered = () => kioskItems(kioskMenu());

/** The menu as the option chooser reads it. */
export const optionMenu = (): MenuView => ({
  items: new Map((kioskMenu()?.items ?? []).map((item) => [item.menu_item_id, item])),
  groups: kioskMenu()?.modifier_groups ?? [],
});

/** A tap on a dish: its choices are asked where it has any, and it is rung at once where it has none. */
export function pick(item: KioskItem): void {
  if (askedGroups(item, optionMenu()).length > 0) setChoosing(item);
  else void ring(item);
}

/** Reads the menu again if it changed: a kiosk is sent no live events, so it asks (`KioskApp`). */
export function readKioskMenu(): Promise<void> {
  return signedIn(async () => {
    const read = await revalidate<MenuResponse>(menuPath(), menuTag);
    if (read.notModified) return;
    menuTag = read.etag;
    setKioskMenu(read.body);
  });
}

/** The store's reason list, read once the kiosk has signed in. */
export async function loadKioskReasons(): Promise<void> {
  reasons = (await api.reasonCodes()).reasons;
}

/** The id of the store's reason with `code` for `action`, if its list gives one. */
function reasonFor(code: string, action: string): string | undefined {
  return reasons.find((reason) => reason.code === code && reason.applies_to.includes(action))?.reason_code_id;
}

/** Whether the store's list asks no reason at all for `action`. */
function noReasonFor(action: string): boolean {
  return !reasons.some((reason) => reason.applies_to.includes(action));
}

/** Whether a guest may take a line back off: only where the store gives a reason for it. */
export function canRemove(): boolean {
  return reasonFor(CHANGED_MIND, "REASON_ACTION_VOID_LINE") !== undefined;
}

function quantity(count: number) {
  return { milli: count * 1000 };
}

/** `line` at its new count, as a new row so the cart draws it again. */
function recount(line: KioskLine, count: number): void {
  setLines(lines().map((kept) => (kept.lineId === line.lineId ? { ...kept, quantity: count } : kept)));
}

/** A fresh screen for the next guest. */
export function startOver(): void {
  orderId = null;
  setLines([]);
  setQueueNumber(null);
  setRefusal(null);
  setCard("none");
  sentBill = null;
  setCheck(null);
  setChoosing(null);
  setPhase("start");
}

/**
 * `act`, signed in again first if the edge says nobody is: a kiosk nobody touched for the store's idle
 * window (ADR-0091) has lapsed like any till, and has no one to type a PIN. The edge refuses that at
 * its gate, before the act, so trying once more repeats nothing.
 */
async function signedIn(act: () => Promise<void>): Promise<void> {
  try {
    await act();
  } catch (caught) {
    if (!(caught instanceof ApiError) || caught.status !== 403 || caught.reason !== null) throw caught;
    await api.kioskSignIn();
    await act();
  }
}

/** The acts already asked for: each waits for the one before, so two quick taps share one order. */
let queue: Promise<void> = Promise.resolve();

function run(act: () => Promise<void>): Promise<void> {
  queue = queue.then(() => attempt(act));
  return queue;
}

async function attempt(act: () => Promise<void>): Promise<void> {
  setRefusal(null);
  try {
    await signedIn(act);
  } catch (caught) {
    if (caught instanceof ApiError && caught.reason === "OPEN_SHIFT_REQUIRED") {
      setPhase("closed");
      return;
    }
    setRefusal(caught);
  }
}

/** Reads what the kiosk's order now comes to. A read that fails shows no total rather than an old one. */
async function readTotal(): Promise<void> {
  const order = orderId;
  setCheck(order === null || lines().length === 0 ? null : await api.checkOrder(order).catch(() => null));
}

/** An act that changes the order, then what it comes to. */
function change(act: () => Promise<void>): Promise<void> {
  return run(async () => {
    await act();
    await readTotal();
  });
}

async function oneMore(line: KioskLine): Promise<void> {
  await api.setLineQuantity(line.lineId, { quantity: quantity(line.quantity + 1) });
  recount(line, line.quantity + 1);
}

/** One more of a line, choices and all. */
export function more(line: KioskLine): Promise<void> {
  return change(async () => {
    const now = lines().find((kept) => kept.lineId === line.lineId);
    if (now !== undefined) await oneMore(now);
  });
}

/** Rings one of `item` with `choices`, opening the kiosk's order on the first. */
export function ring(item: KioskItem, choices: readonly Choice[] = []): Promise<void> {
  return change(async () => {
    const chosen = JSON.stringify(wireChoices(choices));
    const same = lines().find((line) => line.item.menu_item_id === item.menu_item_id && JSON.stringify(wireChoices(line.choices)) === chosen);
    if (same !== undefined) return oneMore(same);
    if (orderId === null) {
      const opened = await api.openOrder();
      orderId = opened.order_id;
      setQueueNumber(opened.queue_number);
    }
    const added = await api.addOrderLine(orderId, {
      menu_item_id: item.menu_item_id,
      quantity: quantity(1),
      ...(choices.length === 0 ? {} : { modifier_menu_item_ids: flatModifiers(choices), modifier_choices: wireChoices(choices) }),
    });
    setLines([...lines(), { lineId: added.order_line_id, item, choices, quantity: 1 }]);
    setPhase("ordering");
  });
}

/** One fewer of a line; the last one goes only where the store gives the guest's reason. */
export function fewer(tapped: KioskLine): Promise<void> {
  return change(async () => {
    // As it stands now: a quick second tap still holds the line as it was drawn.
    const line = lines().find((kept) => kept.lineId === tapped.lineId);
    if (line === undefined) return;
    if (line.quantity > 1) {
      await api.setLineQuantity(line.lineId, { quantity: quantity(line.quantity - 1) });
      recount(line, line.quantity - 1);
      return;
    }
    const reason = reasonFor(CHANGED_MIND, "REASON_ACTION_VOID_LINE");
    if (reason === undefined) return;
    await api.voidLine(line.lineId, { reason_code_id: reason });
    setLines(lines().filter((kept) => kept.lineId !== line.lineId));
  });
}

/** Sends the order to be paid at the counter: its bill opens, and the guest is shown its number. */
export function sendToPay(): Promise<void> {
  return run(async () => {
    if (orderId === null || lines().length === 0) return;
    const order = orderId;
    const bill = await api.openBillForOrder(order);
    orderId = null;
    // What the bill owes, for a card: the order's check, which a kiosk may read for its own order.
    const owed = await api.checkOrder(order).catch(() => null);
    const due = bill.total_due ?? owed?.total_due;
    sentBill = due === undefined ? null : { id: bill.bill_id, due };
    setCheck(owed);
    setCard(sentBill === null || !cardAccepted() ? "none" : "offered");
    setPhase("done");
  });
}

/**
 * Pays the bill just sent by card through the terminal, for the whole of it: the one payment a kiosk
 * may take. An unknown result is never guessed at; the guest is sent to staff, who resolve it at a
 * till. A store with no terminal stops offering it. An answer that comes after the screen has moved on
 * to another guest says nothing to them.
 */
export async function payByCard(): Promise<void> {
  const bill = sentBill;
  if (bill === null || card() === "busy") return;
  const say = (result: KioskCard) => {
    if (sentBill === bill) setCard(result);
  };
  setCard("busy");
  try {
    const answer = await api.takeCard(bill.id, { amount: bill.due });
    say(
      answer.outcome === "PAYMENT_OUTCOME_CAPTURED" ? "paid" : answer.outcome === "PAYMENT_OUTCOME_DECLINED" ? "declined" : "unknown",
    );
  } catch (caught) {
    if (caught instanceof ApiError && caught.reason === "CARD_TERMINAL_NONE") {
      say("none");
      return;
    }
    if (caught instanceof ApiError && caught.reason === "BILL_RATES_CHANGED") {
      // The guest sees the bill's new total, and pays it with another tap (ADR-0355 decision 6).
      const owed = await api.retaxBill(bill.id).catch(() => null);
      if (sentBill === bill && owed !== null) {
        sentBill = { id: bill.id, due: owed.total_due };
        setCheck(owed);
        setCard("offered");
        return;
      }
    }
    // Unanswered, or refused after the terminal may have been asked: staff look it up.
    say(caught instanceof ApiError && caught.status === 503 ? "declined" : "unknown");
  }
}

/**
 * Gives up an order nobody touched (decision 5): voids its lines and closes it citing `ABANDONED`
 * where the store's list allows, and otherwise leaves it open for staff. Either way the kiosk starts
 * over. An order already sent to be paid is not touched: from its number's screen, from a dish left half
 * chosen and from the closed sign, the kiosk only starts over.
 */
export async function abandon(): Promise<void> {
  const order = orderId;
  if (phase() !== "ordering" || order === null) {
    startOver();
    return;
  }
  const voidReason = reasonFor(ABANDONED, "REASON_ACTION_VOID_LINE");
  const closeReason = reasonFor(ABANDONED, "REASON_ACTION_CLOSE_ORDER");
  const mayClose = closeReason !== undefined || noReasonFor("REASON_ACTION_CLOSE_ORDER");
  try {
    if (voidReason !== undefined && mayClose) {
      for (const line of lines()) {
        await api.voidLine(line.lineId, { reason_code_id: voidReason });
      }
      await api.closeOrder(order, closeReason);
    }
  } catch {
    // Whatever was not voided stays on the order, which staff see among the counter's orders.
  }
  startOver();
}
