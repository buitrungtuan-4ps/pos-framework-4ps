// The client's small projection: the floor, the order lines on each table, the open bills per table,
// and the shift — folded from the same fan-out events the edge publishes (ADR-0018), so what one
// device does appears on every other. Actions call the typed client and lean on the fan-out to
// reconcile; a line the operator adds shows at once and is de-duplicated when its own event returns.

import { createStore, produce, reconcile } from "solid-js/store";

import { api } from "../api/client";
import { adoptStoreLanguage } from "../i18n";
import { editWrite } from "./edge-write";
import { load, reload } from "./engine";
import { ownOverride } from "./drawer-access";
import { recordAllGuests, recordGuests } from "./flows";
import { type ComponentShare, foldDishVoided, parseShares } from "./combo";
import { DEFAULT_SPLIT_WAYS_MAX, DEFAULT_TIP_PERCENTS, readSplitWaysMax, readTipPercents } from "./tender-keys";
import { type ChoiceRow, choiceRows, type LineChoice, parseChoices } from "./line-choices";
import { keptShift, shiftInfo } from "./shift-info";
import { afterLastVoid, closeBill, forgetLine, forgetLines, settleBill, voidBillClosed } from "./closing";
import { applyPayFirst } from "./pay-first";
import { noteWalkInOpened, walkInsOpenedSince, type LiveOrdersRead } from "./live-orders-read";
import { applyOrderChannels, type OrderRecording } from "./order-channels";
import type { LinkStatus, ServerEvent } from "../api/live";
import type {
  ApproverRequest,
  BillResponse,
  MenuResponse,
  DrawerOutcome,
  DrawersResponse,
  LocaleResponse,
  ShiftResponse,
  SyncResponse,
} from "../api/schemas";
import {
  FALLBACK_NUMBER_FORMAT,
  fallbackExponent,
  fallbackQuickCash,
  formatMoney,
  parseWhole,
  type Money,
  type MoneyStyle,
  type NumberFormat,
  type Ratio,
} from "../lib/money";
import type { BillCheckResponse, BuyerRequest, CheckResponse, CourseResponse } from "../api/schemas";
import type { DiscountResponse, FloorResponse, LayoutCategory, LayoutResponse } from "../api/schemas";
import { applyAreaPlaces } from "./floor-tree";
import { indexCodes } from "./codes";
import { applyTabFlags } from "./tabs";
import { applyRecipientFlag } from "./recipient";
import { applyWeighing } from "./weigh";
import type { MenuItemResponse, ModifierGroup, PaymentRequest } from "../api/schemas";
import type { CountBreakdown, ReasonCodeEntry, ReasonCodesResponse, VoidBillResponse } from "../api/schemas";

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
  // The tab the order screen opens on and the category drawn as its favourites row, from the store's
  // `menu_screen` node on the same read (ADR-0312 decision 3). `null` for the first tab and no row.
  layoutOpening: string | null;
  layoutFavourites: string | null;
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
  // per-screen, so every KDS agrees a ticket is done (#44).
  bumped: Record<string, boolean>;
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
  layoutOpening: null,
  layoutFavourites: null,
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
  discountEntry: "DISCOUNT_ENTRY_AMOUNT",
  partPayments: false,
  walkInChannels: {},
  cashDenominations: null,
  cashRoundingIncrement: null,
  currencyExponent: null,
  numberFormat: null,
  reasonCodes: [],
  bumped: {},
  queueNumbers: {},
  liveOrders: {},
  kitchenOrders: {},
  billOrder: {},
  stations: [],
  shift: null,
  drawers: null,
  sync: null,
});

export { state };

// The floor the app draws — reactive, so a screen's `<For>` re-renders when `applyFloor` applies the
// store's real tables.
export function floorTables(): readonly TableCard[] {
  return state.floor;
}

// The floor grouped the way the store published it, areas in publication order.
//
// A plan with no areas — the fallback, or a store that never named one — comes back as a single
// unnamed group, so the screen has one shape to draw rather than two code paths.
export function floorAreas(): readonly FloorArea[] {
  const areas: FloorArea[] = [];
  for (const table of state.floor) {
    const last = areas.at(-1);
    if (last !== undefined && last.name === table.areaName) {
      last.tables.push(table);
    } else {
      areas.push({ name: table.areaName, tables: [table] });
    }
  }
  return areas;
}

// Whether this area was laid out on the floor editor's grid. Partial placement is treated as no
// placement: a grid with half its tables pinned and half falling back would put a table somewhere its
// position does not mean, which is worse than an honest list.
export function areaIsPlaced(area: FloorArea): boolean {
  return area.tables.length > 0 && area.tables.every((table) => table.position !== undefined);
}

// Reads the store's published floor plan and kitchen stations from the edge (ADR-0072) and folds them
// in: the real tables replace the default grid, and the plan's default station replaces the bootstrap
// fallback. Forgiving and never-blank — an empty plan or a failed read leaves the fallback in place,
// so the floor is never wiped out from under the operator.
export function applyFloor(response: FloorResponse): void {
  const tables: TableCard[] = [];
  for (const area of response.floor.areas ?? []) {
    for (const table of area.tables ?? []) {
      tables.push({
        id: table.table_id,
        label: table.label,
        state: state.tableState[table.table_id] ?? "TABLE_STATE_FREE",
        areaName: area.name,
        // Zero means "not recorded" on the wire, and that is what it stays here: the screen shows a
        // seat count only where the store gave one, rather than telling a host a table seats nobody.
        seats: table.seats ?? 0,
        position: table.position ? { column: table.position.column, row: table.position.row } : undefined,
      });
    }
  }
  const defaultStation = response.stations.default_station_id ?? undefined;
  setState(
    produce((draft) => {
      if (tables.length > 0) {
        draft.floor = tables;
        applyAreaPlaces(response.floor.areas);
        // Rebuild the table-state map for the synced tables, preserving any live state already folded
        // from the fan-out and defaulting new tables to free.
        // The edge's own view wins where it has one, because on the boot that matters this device
        // has folded nothing: the states reach a running till on the fan-out, and a till that was
        // not running when the guests sat down never saw those events. Before the edge sent them,
        // a reload drew every occupied table as free — on the home screen, so a server could seat a
        // table that already had people at it.
        //
        // Falling back to the state already folded, then to free, so an edge too old to send the
        // map leaves a running till exactly as it was rather than wiping it.
        const published = response.table_states ?? {};
        draft.tableState = Object.fromEntries(
          tables.map((table) => [
            table.id,
            published[table.id] ?? draft.tableState[table.id] ?? "TABLE_STATE_FREE",
          ]),
        );
        // When each seated table sat down, by the edge's reckoning, so a till that reloaded shows
        // the figure a till that watched does. An edge too old to send it leaves the times alone.
        if (response.seated_times !== undefined) {
          draft.seatedAt = { ...response.seated_times };
        }
      }
      if (defaultStation !== undefined) {
        draft.defaultStation = defaultStation;
      }
      draft.stations = (response.stations.stations ?? []).map((station) => ({
        id: station.station_id,
        name: station.name,
        lateAfterSeconds: station.late_after_seconds ?? DEFAULT_LATE_AFTER_SECONDS,
      }));
    }),
  );  // Each seated table's guest count, or that it was seated without one (in `seated_times`, absent
  // from `guest_counts`): the live read lists only orders with lines, so a till that reloads or
  // resyncs over a table seated with nothing ordered learns its count here, as one that heard the
  // seat did (`./flows.ts`). An edge too old to send the counts leaves what the till knows.
  if (response.seated_times !== undefined && response.guest_counts !== undefined) {
    const counts = response.guest_counts;
    recordAllGuests(Object.keys(response.seated_times).map((table) => [table, counts[table]] as const));
  }
}

// ---- reading ----------------------------------------------------------------

// The threshold the board marks a ticket at `stationId` late after: its station's, as the edge sent
// it, or the default for a station the store did not publish.
export function lateAfterSeconds(stationId: string | undefined): number {
  return (
    state.stations.find((station) => station.id === stationId)?.lateAfterSeconds ??
    DEFAULT_LATE_AFTER_SECONDS
  );
}

export function tableState(tableId: string): string {
  return state.tableState[tableId] ?? "TABLE_STATE_FREE";
}

export function linesForTable(tableId: string): OrderLine[] {
  // A line added before the table's order was known waits under a provisional order of its own,
  // and is still this table's once the seat lands and the order is known, until the edge has it:
  // read by the order alone, it left the screen between the two, and payment with it.
  const ghost = `${PENDING}order:${tableId}`;
  const orderId = state.tableOrder[tableId] ?? ghost;
  return Object.values(state.lines).filter((line) => line.orderId === orderId || line.orderId === ghost);
}

// The prefix of a provisional id: a line, or an order, this device painted before the edge answered
// (`./optimistic`).
export const PENDING = "pending:";

// Changes the store as one draft. For `./optimistic`, which paints and rolls back its own acts.
export function updateStore(change: (draft: StoreShape) => void): void {
  setState(produce(change));
}

// Drops the provisional line the edge's event confirms: the same item, choices and note, added on
// this device to the same order (or before its order was known), oldest first.
function confirmProvisional(draft: StoreShape, line: OrderLine): void {
  const ghost = Object.values(draft.lines).find(
    (held) =>
      held.orderLineId.startsWith(PENDING) &&
      held.menuItemId === line.menuItemId &&
      (held.orderId === line.orderId || held.orderId.startsWith(PENDING)) &&
      held.note === line.note &&
      held.modifierMenuItemIds.join() === line.modifierMenuItemIds.join(),
  );
  if (ghost !== undefined) {
    delete draft.lines[ghost.orderLineId];
  }
}

// The lines on this table that the kitchen has not been told about yet — what one tap on Send acts
// on, and the number the button carries. `docs/ui-ux.md` §3 has asked for that count since P6.
export function unfiredLinesForTable(tableId: string): OrderLine[] {
  // Not a line still sending: the edge has nothing to fire for it yet.
  return linesForTable(tableId).filter(
    (line) => line.state === "ORDER_LINE_STATE_ADDED" && line.pending !== true,
  );
}

// The bill the pay screen settles next on this table: the oldest one still open, so a split table's
// parts are offered in the order they were split off.
export function openBillFor(tableId: string): string | undefined {
  return state.openBills[tableId]?.[0];
}

// Every bill still open on this table, oldest first.
export function openBillsFor(tableId: string): readonly string[] {
  return state.openBills[tableId] ?? [];
}

// The guests at one table moved to another and took their order: the order, the time they sat down
// and the seat a server was ringing for go with them, and the table they left waits to be cleared —
// the same move the edge folds from `sales.table.transferred`. The states are the caller's: the edge's
// answer on this device, and what that answer always is on the fan-out.
export function moveOrder(
  draft: StoreShape,
  orderId: string,
  from: string,
  to: string,
  fromState: string,
  toState: string,
): void {
  if (draft.tableOrder[from] === orderId) {
    delete draft.tableOrder[from];
  }
  draft.tableOrder[to] = orderId;
  draft.orderTable[orderId] = to;
  draft.tableState[from] = fromState;
  draft.tableState[to] = toState;
  const seated = draft.seatedAt[from];
  if (seated !== undefined) {
    draft.seatedAt[to] = seated;
  }
  delete draft.seatedAt[from];
  const seat = draft.seatForTable[from];
  if (seat !== undefined) {
    draft.seatForTable[to] = seat;
  }
  delete draft.seatForTable[from];
}

// The bill total the operator collects, computed client-side from the captured line totals and the
// bootstrap's single 10% standard rate — the same arithmetic the edge does for one tax class. Tax
// What the table owes right now, asked of the edge (roadmap-v3 E5). The till used to add the lines up
// itself and apply a tax rate hardcoded at 10%, so a store on any other rate — or with more than one
// tax class — showed the guest one number and settled against another. The edge assembles this with
// the same `billing::assemble` the settle path runs, so there is one calculation, in the domain.
export async function loadCheck(tableId: string): Promise<CheckResponse> {
  const walkIn = walkInOrder(tableId);
  return walkIn === undefined ? api.check(tableId) : api.checkOrder(walkIn);
}

// ---- small payload readers (fan-out payloads are untyped JSON) --------------

function record(value: unknown): Record<string, unknown> | null {
  return typeof value === "object" && value !== null ? (value as Record<string, unknown>) : null;
}

function str(source: Record<string, unknown>, key: string): string | null {
  const value = source[key];
  return typeof value === "string" ? value : null;
}

// A list read off a payload carries whatever the sender put in it, so the elements are checked one
// by one rather than asserted wholesale.
function isString(value: unknown): value is string {
  return typeof value === "string";
}

function asMoney(value: unknown): Money | null {
  const object = record(value);
  if (object === null) {
    return null;
  }
  const currency = str(object, "currency_code");
  const amount = object["amount_minor"];
  if (currency === null || typeof amount !== "number") {
    return null;
  }
  return { currency_code: currency, amount_minor: amount };
}

// ---- folding the fan-out ----------------------------------------------------

export function setLink(status: LinkStatus): void {
  setState("link", status);
}

// A table's order says how many guests sat down, if whoever seated them said: what a flow's
// guest-count step reads (`./flows.ts`). A walk-in's names no table and is no step's.
// An opened order: its guests, and for a delivery order a read of what is open, which names the
// vendor its badge shows (ADR-0248 decision 5). A count given after the seat names only its order
// (`sales.order.guests_counted`, ADR-0254): the latest wins, on every till.
function foldOpened(payload: Record<string, unknown>): void {
  const table = str(payload, "table_id") ?? state.orderTable[str(payload, "order_id") ?? ""] ?? null;
  const count = payload["guest_count"];
  if (table !== null) recordGuests(table, typeof count === "number" ? count : undefined);
  if (str(payload, "vendor_id") !== null) void loadLiveOrders();
}

// A line taken off before the kitchen saw it, on whichever till (ADR-0263): it leaves every screen,
// where a void stays struck through with its reason.
function foldRemoved(payload: Record<string, unknown>): void {
  const lineId = str(payload, "order_line_id");
  if (lineId !== null) setState(produce((draft) => forgetLine(draft, lineId)));
}

// A line taken off unsent, or one dish taken off a combo (`./combo`).
function foldLineOff(eventType: string, payload: Record<string, unknown>): void {
  if (eventType === "sales.order_line.removed") foldRemoved(payload);
  else updateStore((draft) => foldDishVoided(draft.lines, payload));
}

export function fold(event: ServerEvent): void {
  const payload = record(event.payload);
  if (payload === null) {
    return;
  }
  switch (event.eventType) {
    case "sales.table.opened": {
      const table = str(payload, "table_id");
      const order = str(payload, "order_id");
      if (table !== null && order !== null) {
        setState(
          produce((draft) => {
            draft.tableState[table] = "TABLE_STATE_OCCUPIED";
            draft.tableOrder[table] = order;
            draft.orderTable[order] = table;
            draft.seatedAt[table] = new Date().toISOString();
          }),
        );
      }
      break;
    }
    case "sales.order.opened":
    case "sales.order.guests_counted":
      foldOpened(payload);
      break;
    case "sales.order.closed": {
      // An order that ended owing nothing: a table released with nothing sold on it (ADR-0163), or
      // a guest order staff refused. Either way it is off every board, and a table still showing it
      // lets go, as the edge's does.
      const order = str(payload, "order_id");
      if (order !== null) {
        setState(
          produce((draft) => {
            draft.liveOrders[order] = false;
            forgetLines(draft, order);
            const table = draft.orderTable[order];
            if (table !== undefined && draft.tableOrder[table] === order) {
              delete draft.tableOrder[table];
            }
            delete draft.orderTable[order];
          }),
        );
      }
      break;
    }
    case "sales.table.closed": {
      const table = str(payload, "table_id");
      if (table !== null) {
        setState(
          produce((draft) => {
            draft.tableState[table] = "TABLE_STATE_FREE";
            delete draft.seatedAt[table];
          }),
        );
      }
      break;
    }
    case "sales.table.transferred": {
      const order = str(payload, "order_id");
      const from = str(payload, "from_table_id");
      const to = str(payload, "to_table_id");
      if (order !== null && from !== null && to !== null) {
        setState(
          produce((draft) =>
            moveOrder(draft, order, from, to, "TABLE_STATE_NEEDS_CLEANING", "TABLE_STATE_OCCUPIED"),
          ),
        );
      }
      break;
    }
    // A guest's QR order that joined the table's order (ADR-0160 item 2), as it arrived or when
    // staff confirmed it: its lines are the table's order's from now on, the table holds that
    // order, and the guest's own order is off every board — the same fold the edge makes.
    case "sales.table.merged": {
      const target = str(payload, "target_order_id");
      const merged = str(payload, "merged_order_id");
      if (target !== null && merged !== null && target !== merged) {
        setState(
          produce((draft) => {
            let moved = false;
            for (const line of Object.values(draft.lines)) {
              if (line.orderId === merged) {
                line.orderId = target;
                moved = true;
              }
            }
            if (moved) {
              draft.liveOrders[target] = true;
            }
            draft.liveOrders[merged] = false;
            const table = draft.orderTable[merged];
            if (table !== undefined && draft.tableOrder[table] === merged) {
              draft.tableOrder[table] = target;
              draft.orderTable[target] = table;
            }
            delete draft.orderTable[merged];
          }),
        );
      }
      break;
    }
    case "sales.order_line.added": {
      const line = readLine(payload);
      if (line !== null) {
        setState(
          produce((draft) => {
            confirmProvisional(draft, line);
            keepLine(draft, line);
            draft.liveOrders[line.orderId] = true;
          }),
        );
      }
      break;
    }
    case "sales.order_line.fired": {
      const lineId = str(payload, "order_line_id");
      const firedAt = str(payload, "fire_time");
      const station = str(payload, "station_id");
      if (lineId !== null && state.lines[lineId] !== undefined) {
        setState(
          produce((draft) => {
            const line = draft.lines[lineId];
            if (line === undefined) {
              return;
            }
            line.state = "ORDER_LINE_STATE_FIRED";
            // The payload carries the edge's own `fire_time` — the value `/api/orders/live` serves
            // and a board that reloads counts from — so two boards, and one board before and after a
            // reload, agree. This device's clock is only the fallback for an event without it.
            line.firedTime = firedAt ?? new Date().toISOString();
            if (station !== null) {
              line.stationId = station;
            }
          }),
        );
      }
      break;
    }
    // A quantity somebody changed — on this device or another one. Folded for the same reason a
    // void is: two servers on one table must not disagree about how many, and the running total on
    // the order screen is derived from these lines.
    case "sales.order_line.repriced": // A new price (ADR-0219): the line's new total, as for a quantity.
    case "sales.order_line.updated": {
      const lineId = str(payload, "order_line_id");
      const quantity = record(payload["quantity"]);
      const lineTotal = asMoney(payload["line_total"]);
      if (lineId !== null && state.lines[lineId] !== undefined) {
        if (quantity !== null && typeof quantity["milli"] === "number") {
          setState("lines", lineId, "quantityMilli", quantity["milli"]);
        }
        // The edge's figure is here, so a quantity this device changed is confirmed.
        setState("lines", lineId, { pending: false, ...(lineTotal === null ? {} : { lineTotal }) });
      }
      break;
    }
    // A void, from whichever device performed it (ADR-0115). Folded rather than only applied
    // locally, so a second till showing the same table stops offering to fire a line a colleague
    // has just cancelled — and so the kitchen board drops it, since `firedLines` keys on the state
    // this sets.
    case "sales.order_line.voided": {
      const lineId = str(payload, "order_line_id");
      if (lineId !== null && state.lines[lineId] !== undefined) {
        setState("lines", lineId, "state", "ORDER_LINE_STATE_VOIDED");
      }
      break;
    }
    // A line off unsent (ADR-0263), or one dish off a combo (ADR-0295 decision 9), from any till.
    case "sales.order_line.removed": case "sales.order_line.component_voided": return foldLineOff(event.eventType, payload);
    // A voided bill releases its table back to occupied: the money was never taken, and the order
    // is still sitting there to be charged again. Only once nothing else on the table is open — a
    // voided part of a split leaves the other parts owing.
    case "billing.bill.voided": {
      const bill = str(payload, "bill_id");
      if (bill !== null) {
        setState(produce((draft) => voidBillClosed(draft, bill)));
      }
      break;
    }
    // Staff marked an item sold out (86) — here or on any other till — so it greys out at once.
    case "inventory.item.sold_out": {
      const item = str(payload, "menu_item_id");
      if (item !== null) {
        setSoldOut(item, true);
      }
      break;
    }
    // And brought it back. Shown sellable at once, then the price book is read again: whether it
    // can be sold also depends on what the console published, which this event does not say.
    case "inventory.item.restored": {
      const item = str(payload, "menu_item_id");
      if (item !== null) {
        setSoldOut(item, false);
        void reload("menu");
      }
      break;
    }
    case "kitchen.ticket.bumped": {
      const ids = payload["order_line_ids"];
      if (Array.isArray(ids)) {
        setState(
          produce((draft) => {
            for (const id of ids) {
              if (typeof id === "string") {
                draft.bumped[id] = true;
              }
            }
          }),
        );
      }
      break;
    }
    case "billing.bill.opened": {
      const bill = str(payload, "bill_id");
      const order = str(payload, "order_id");
      if (bill !== null && order !== null) {
        setState("billOrder", bill, order);
      }
      const table = order !== null ? state.orderTable[order] : undefined;
      if (bill !== null && table !== undefined) {
        setState(
          produce((draft) => {
            const open = draft.openBills[table] ?? [];
            if (!open.includes(bill)) {
              draft.openBills[table] = [...open, bill];
            }
            draft.tableState[table] = "TABLE_STATE_AWAITING_PAYMENT";
          }),
        );
      }
      break;
    }
    // A split closes its source, and its parts take its place (ADR-0128). The parts arrive first, on
    // their own `billing.bill.opened` in the same commit, so all that is left is the source.
    case "billing.bill.split": {
      const source = str(payload, "source_bill_id");
      if (source !== null) {
        setState(produce((draft) => void closeBill(draft, source)));
      }
      break;
    }
    // A merge folds bills into the one the path named, which survives with their lines.
    case "billing.bill.merged": {
      const merged = payload["merged_bill_ids"];
      if (Array.isArray(merged)) {
        setState(
          produce((draft) => {
            for (const id of merged.filter(isString)) {
              closeBill(draft, id);
            }
          }),
        );
      }
      break;
    }
    // The cash shift, so a shift opened, counted or closed on one device is the shift every other
    // device shows (F4). Each carries its id under its own name — the payloads predate one field for
    // it — and a counted event carries the count, never the expectation: the close is what reveals.
    //
    // Where the store keeps a drawer per till, the shift a device shows is its own till's, so an
    // event about another till's drawer changes only the list of drawers (ADR-0167).
    //
    // An event about the shift already held moves only its state: the device that opened or counted
    // it may already hold the edge's answer, whose figures the event does not carry, and the event
    // can reach the live link after that answer. A shift not yet held is replaced and read back for
    // its figures.
    case "cash.shift.opened": {
      const shiftId = str(payload, "opened_shift_id");
      const own = ownDrawer(str(payload, "terminal_device_id"));
      if (shiftId !== null && own === true) {
        heardShift(shiftId, "SHIFT_STATE_OPEN");
      } else if (own === null) {
        void loadShift();
      }
      void loadDrawers(true);
      break;
    }
    // A count names the drawer's shift and no till: under a drawer per till it is this device's when
    // the shift is the one it shows.
    case "cash.shift.counted": {
      const shiftId = str(payload, "counted_shift_id");
      const counted = asMoney(payload["counted_amount"]);
      if (shiftId !== null) {
        const oneDrawer = state.drawers?.drawer_model === "DRAWER_MODEL_PER_STORE";
        if (oneDrawer || state.shift?.shiftId === shiftId) {
          heardShift(shiftId, "SHIFT_STATE_COUNTED", counted ?? undefined);
        } else if (state.drawers === null) {
          void loadShift();
        }
      }
      void loadDrawers(true);
      break;
    }
    // A paid in or out on any device: read the shift's totals back, rather than add the amount here,
    // because the device that recorded it has already taken the totals from its own response.
    case "cash.drawer.paid_in":
    case "cash.drawer.paid_out":
      if (ownDrawer(str(payload, "terminal_device_id")) !== false) {
        void loadShift();
      }
      void loadDrawers(true);
      break;
    case "cash.shift.closed": {
      const shiftId = str(payload, "closed_shift_id");
      const expected = asMoney(payload["expected_amount"]);
      const counted = asMoney(payload["counted_amount"]);
      const variance = asMoney(payload["variance"]);
      const own = ownDrawer(str(payload, "terminal_device_id"));
      if (shiftId !== null && own === true) {
        heardClosed(shiftId, expected, counted, variance);
      } else if (own === null) {
        void loadShift();
      }
      void loadDrawers(true);
      break;
    }
    case "billing.bill.settled": {
      const bill = str(payload, "bill_id");
      if (bill !== null) {
        setState(produce((draft) => settleBill(draft, bill)));
      }
      break;
    }
    default:
      break;
  }
}

function readLine(payload: Record<string, unknown>): OrderLine | null {
  const orderLineId = str(payload, "order_line_id");
  const orderId = str(payload, "order_id");
  const name = str(payload, "display_name");
  const lineTotal = asMoney(payload["line_total"]);
  const quantity = record(payload["quantity"]);
  const milli = quantity !== null && typeof quantity["milli"] === "number" ? quantity["milli"] : 1000;
  if (orderLineId === null || orderId === null || name === null || lineTotal === null) {
    return null;
  }
  const seat = payload["seat"];
  const chosen = payload["modifier_menu_item_ids"];
  return {
    orderLineId,
    orderId,
    menuItemId: str(payload, "menu_item_id") ?? undefined,
    name,
    quantityMilli: milli,
    lineTotal,
    state: "ORDER_LINE_STATE_ADDED",
    seat: typeof seat === "number" ? seat : undefined,
    // Absent on every line written before the field existed, and on every device that sends none.
    // An absent list is no modifiers, which is what the edge means by it too.
    modifierMenuItemIds: Array.isArray(chosen) ? chosen.filter(isString) : [],
    modifierChoices: parseChoices(payload["modifier_choices"]),
    componentShares: parseShares(payload["component_shares"]),
    // The course the adding device stamped, folded here for the reason the seat is: this is what a
    // *second* till has instead of the add it did not make, and without it that till's course
    // controls would not know which of its lines are starters.
    courseId: isString(payload["course_id"]) ? payload["course_id"] : undefined,
    // The frame carries the note beside the event's own fields; the log never does (ADR-0157).
    notePresent: payload["note_present"] === true,
    note: isString(payload["note"]) ? payload["note"] : undefined,
  };
}

/** Whether a line had a guest note the edge no longer holds — it restarted since (ADR-0157). */
export function noteLost(line: OrderLine): boolean {
  return line.notePresent === true && line.note === undefined;
}

// The words for a line's chosen modifiers, in the order they were added.
//
// Resolved against the **live** price book, not a snapshot, and that is the right way round here: an
// order screen and a kitchen board show an open order, so they want today's spelling — the same rule
// `CounterOrderLine` and the edge's own `ticket_line` follow. A receipt is the other case and takes
// the name captured at add time (ADR-0129), because a settled bill must not change.
//
// An id the menu does not name falls back to the id rather than to a blank, exactly as the kitchen
// ticket does: a cook can still match it to a screen, and a silently empty modifier is how the wrong
// dish gets made.
export function modifierNames(line: OrderLine): string[] {
  const named = (id: string) =>
    (
      state.menu.find((item) => item.menu_item_id === id) ??
      Object.values(state.walkInMenu)
        .flat()
        .find((item) => item.menu_item_id === id)
    )?.display_name;
  return line.modifierMenuItemIds.map((id) => named(id) ?? id);
}

// The rows a line's options read as, nested and with halves and kitchen notes marked
// (`./line-choices`), against the live price book and the published groups.
export function lineChoiceRows(line: OrderLine): ChoiceRow[] {
  const named = (id: string) =>
    (
      state.menu.find((item) => item.menu_item_id === id) ??
      Object.values(state.walkInMenu)
        .flat()
        .find((item) => item.menu_item_id === id)
    )?.display_name;
  const groups = [...state.modifierGroups, ...Object.values(state.walkInModifierGroups).flat()];
  return choiceRows(line.modifierChoices, line.modifierMenuItemIds, named, groups);
}

// Replaces the queue numbers the boards show (`./queue-numbers`).
export function setQueueNumbers(next: Record<string, number>): void {
  setState("queueNumbers", reconcile(next));
}

// The floor label for a table id (the "3" of table 3), for the kitchen and expo tickets.
export function tableLabel(tableId: string): string {
  return state.floor.find((table) => table.id === tableId)?.label ?? tableId;
}

export interface KitchenLine {
  orderLineId: string;
  orderId: string;
  name: string;
  // The table's published label, or "" for a counter order, which sits on no table.
  tableLabel: string;
  // When the kitchen was asked for it, so the board can say how long it has been waiting. Absent
  // only for a line fired by an edge too old to send the field.
  firedTime?: string;
  // What was chosen, already in words. A board showing only "Margherita" cannot tell a 25cm from a
  // 30cm, which is the whole reason the edge captures them and the ticket printer prints them.
  modifiers: string[];
}

// Whether a line is one the kitchen still has to make: fired, not yet bumped by any station, and on
// an order still owing money or on a paid order with no table, which is cooked after it is paid
// (ADR-0161).
function onTheBoard(line: OrderLine): boolean {
  return (
    line.state === "ORDER_LINE_STATE_FIRED" &&
    (state.liveOrders[line.orderId] === true || state.kitchenOrders[line.orderId] === true) &&
    state.bumped[line.orderLineId] !== true
  );
}

// Every fired line still on an open order — what the pass works from. A line whose order has
// settled drops out, because the order is done; a line a station has bumped
// (`kitchen.ticket.bumped`) drops out too, so a screen coming online after the bump agrees the
// ticket is made rather than re-showing it. Counter orders are included: the kitchen cooks those too.
export function firedLines(): KitchenLine[] {
  return Object.values(state.lines)
    .filter(onTheBoard)
    .map((line) => ({
      orderLineId: line.orderLineId,
      orderId: line.orderId,
      name: line.name,
      tableLabel: orderTableLabel(line.orderId),
      modifiers: lineChoiceRows(line).map((row) => row.text),
      firedTime: line.firedTime,
    }));
}

// The table an order sits on, by its published label, or "" for a counter order.
export function orderTableLabel(orderId: string): string {
  const table = state.orderTable[orderId];
  return table === undefined ? "" : tableLabel(table);
}

// One ticket on the kitchen board: an order's fired lines for one station and one course — what a
// cook makes together and bumps with one tap (`docs/ui-ux.md` §2: "cards by order and course").
export interface KitchenTicket {
  // Stable for as long as the ticket exists, so the board can keep its card rather than rebuild it.
  key: string;
  orderId: string;
  stationId?: string;
  // The table's published label, or "" for a counter order.
  tableLabel: string;
  // Its lines, in id order — the order they were typed.
  lineIds: string[];
  // When its oldest line was fired: what the ticket's age counts from.
  firedTime?: string;
}

function firedEarlier(candidate: string | undefined, held: string | undefined): boolean {
  if (candidate === undefined) {
    return false;
  }
  return held === undefined || Date.parse(candidate) < Date.parse(held);
}

// The kitchen board's tickets, oldest first — the one a cook should pick up next is the first one.
// Undated tickets (fired by an edge too old to say when) go last, and ties break on the key so the
// board does not reshuffle between two reads of the same state.
export function kitchenTickets(): KitchenTicket[] {
  const tickets = new Map<string, KitchenTicket>();
  for (const line of Object.values(state.lines)) {
    if (!onTheBoard(line)) {
      continue;
    }
    const key = `${line.orderId}|${line.stationId ?? ""}|${line.courseId ?? ""}`;
    let ticket = tickets.get(key);
    if (ticket === undefined) {
      ticket = {
        key,
        orderId: line.orderId,
        stationId: line.stationId,
        tableLabel: orderTableLabel(line.orderId),
        lineIds: [],
        firedTime: line.firedTime,
      };
      tickets.set(key, ticket);
    }
    ticket.lineIds.push(line.orderLineId);
    if (firedEarlier(line.firedTime, ticket.firedTime)) {
      ticket.firedTime = line.firedTime;
    }
  }
  const age = (ticket: KitchenTicket) =>
    ticket.firedTime === undefined ? Number.POSITIVE_INFINITY : Date.parse(ticket.firedTime);
  return [...tickets.values()]
    .map((ticket) => ({ ...ticket, lineIds: ticket.lineIds.sort() }))
    .sort((a, b) => age(a) - age(b) || a.key.localeCompare(b.key));
}

// Table counts by state, for the Today summary.
export function tableCounts(): Record<string, number> {
  const counts: Record<string, number> = {};
  for (const table of state.floor) {
    const current = tableState(table.id);
    counts[current] = (counts[current] ?? 0) + 1;
  }
  return counts;
}

export function openBillCount(): number {
  return Object.values(state.openBills).reduce((count, ids) => count + ids.length, 0);
}

// ---- commands (call the edge, update at once, let the fan-out reconcile) -----

// Marks an item sold out, or back, in the price book this device holds.
export function setSoldOut(menuItemId: string, soldOut: boolean): void {
  const index = state.menu.findIndex((item) => item.menu_item_id === menuItemId);
  if (index >= 0) {
    setState("menu", index, { sold_out: soldOut, available: !soldOut });
  }
  // A mark is the store's, whatever channel the dish sells on: the counter's books follow it.
  for (const [channel, book] of Object.entries(state.walkInMenu)) {
    const walkIn = book.findIndex((item) => item.menu_item_id === menuItemId);
    if (walkIn >= 0) {
      setState("walkInMenu", channel, walkIn, { sold_out: soldOut, available: !soldOut });
    }
  }
}

// When this table's guests sat down, or undefined for a table nobody is sitting at.
export function seatedAt(tableId: string): string | undefined {
  return state.seatedAt[tableId];
}

/// The groups this item attaches, in the order it names them (ADR-0127).
///
/// A group the item names and the store has not published is skipped rather than blocking the sale,
/// the same way the compiled book's own `groups_for` skips it: a partial publish is a real state,
/// and a till that stopped selling a pizza over a late-arriving "extra cheese" would be worse than
/// one that asks a question fewer.
export function groupsFor(
  item: MenuItemResponse,
  groups: readonly ModifierGroup[] = state.modifierGroups,
): ModifierGroup[] {
  return item.modifier_group_ids
    .map((id) => groups.find((group) => group.modifier_group_id === id))
    .filter((group): group is ModifierGroup => group !== undefined);
}

/// Whether `chosen` satisfies every group this item attaches — the same arithmetic the edge runs,
/// so the till refuses before the round trip rather than after it. The edge is still the authority:
/// this exists to keep a refusal off the screen, not to replace the check.
export function modifiersSatisfied(
  item: MenuItemResponse,
  chosen: string[],
  groups: readonly ModifierGroup[] = state.modifierGroups,
): boolean {
  return groupsFor(item, groups).every((group) => {
    const count = chosen.filter((id) => group.member_menu_item_ids.includes(id)).length;
    return count >= group.min_select && count <= group.max_select;
  });
}


// ---- counter orders the till starts itself (ADR-0146) ----------------------

// The key a walk-in order is held under in `tableOrder`, beside the real tables. A walk-in sits on no
// table, but the order screen and every helper it reads are keyed by one; giving the order a key of
// its own lets them all work on it unchanged, and the prefix keeps it from ever meeting a real table
// id, which is a ULID.
const WALK_IN = "walkin:";

export function walkInKey(orderId: string): string {
  return WALK_IN + orderId;
}

/** The order behind a walk-in key, or `undefined` for a real table. */
export function walkInOrder(key: string): string | undefined {
  return key.startsWith(WALK_IN) ? key.slice(WALK_IN.length) : undefined;
}

/** Holds an order under its walk-in key, so the order screen can reach it after a reload. */
export function holdWalkIn(orderId: string): void {
  if (state.tableOrder[walkInKey(orderId)] === undefined) {
    setState("tableOrder", walkInKey(orderId), orderId);
  }
}

/**
 * Opens a tableless order at the counter and returns its id (ADR-0146). The edge records it, gives
 * it the day's next queue number, and prices every line added to it at the order's own channel:
 * `channel` where the cashier asked the guest, and the store's walk-in channel otherwise.
 */
//
// An edge write (ADR-0196 decision 1): the draft walk-in on screen is its paint (`./draft-walk-in`),
// a refusal leaves the draft as it was, and no answer reads the open orders again.
export async function startWalkIn(channel?: string, recording?: OrderRecording): Promise<string> {
  const opened = await editWrite("sales.order.open", {
    send: () => api.openOrder(channel, recording),
    reread: () => void loadLiveOrders(),
  });
  holdWalkIn(opened.order_id);
  // The number the guest is called by, for the order screen's heading (UX Phase 1, ux-store #9).
  if (typeof opened.queue_number === "number") {
    setState("queueNumbers", opened.order_id, opened.queue_number);
  }
  if (channel !== undefined) {
    setState("walkInChannels", opened.order_id, channel);
    noteWalkInOpened(opened.order_id);
  }
  return opened.order_id;
}

// Records the channel the cashier opened a tableless order on, so its order screen shows that
// channel's book: a tab opened on the guest's answer, as a walk-in is above.
export function noteOrderChannel(orderId: string, channel: string): void {
  setState("walkInChannels", orderId, channel);
}

// A line on a walk-in: the guest's choice goes to the edge, which prices it itself (ADR-0146). The
// line drawn here carries the menu's price until the order screen next reads the check, which is the
// edge's figure; the counter shows the book of the channel its walk-ins open on (`walkInMenu`), the
// one the edge prices a walk-in from, so the two agree.

// The currency every amount on screen is in, as the edge reported it with the price book.
//
// Until roadmap **E5** five places wrote `"VND"` as a literal — the shift's opening float, the
// shift screen's expected/counted figures, one Pay label, the Pay screen's quick-cash notes and the
// takeaway counter's — so a store outside Vietnam would
// have shown and *sent* the wrong currency code on its own cash count. The edge has always known
// the answer (`MenuResponse.currency`, from the synced `locale` node); the app simply threw it
// away.
//
// `DEFAULT_CURRENCY` is the never-blank fallback for the window before the price book loads, in
// keeping with `DEFAULT_FLOOR` and `DEFAULT_STATION`: a till that shows no currency at all is worse
// than one showing the deployment's own, and the value is replaced wholesale by the edge's the
// moment `applyMenu` applies. A fork ships its own here.
const DEFAULT_CURRENCY = "VND";

export function storeCurrency(): string {
  return state.currency ?? DEFAULT_CURRENCY;
}

// Whether this store takes tips, as the edge reported it with the price book (roadmap-v3 **B1.3**).
//
// The domain half of B1.3 shipped first: `Payment.tip` reaches the edge, `decide_bill` requires
// `Capability::Tips`, and the settled event records the amount. None of it could ever fire, because
// the till had no tip entry at all — so `tip_amount` was zero on every payment a real store took.
// This is the gate that field is behind.
// Which seat the next items on this table go to, or `undefined` for the table itself.
export function seatFor(tableId: string): number | undefined {
  return state.seatForTable[tableId];
}

// Chooses the seat the next items go to. Tapping the seat already chosen clears it, so "back to the
// table" is the same control rather than a second one — and a server who has not decided whose dish
// it is can say so.
export function chooseSeat(tableId: string, seat: number): void {
  setState("seatForTable", tableId, state.seatForTable[tableId] === seat ? undefined! : seat);
}

export function seatsEnabled(): boolean {
  return state.seatsEnabled;
}

// The courses this table still has unsent food on, in the store's service order (ADR-0130).
//
// Only the courses with something to send: a "Send desserts" button on a table whose desserts have
// all gone is a control that does nothing, and the operator learns to distrust the row. The order is
// the compiler's, taken as given — `state.courses` arrives sorted, and sorting it again here would
// be a second place deciding the service sequence.
//
// Empty on a store with courses off, so the row simply is not drawn: the edge refuses a
// fire-by-course there, and offering one would be an act it will not honour.
export function unsentCoursesForTable(tableId: string): CourseResponse[] {
  if (!state.coursesEnabled) {
    return [];
  }
  const waiting = new Set(
    unfiredLinesForTable(tableId)
      .map((line) => line.courseId)
      .filter(isString),
  );
  return state.courses.filter((course) => waiting.has(course.course_id));
}

/// Whether this store runs table service — the flag the home screen and the floor link read.
export function tablesEnabled(): boolean {
  return state.tablesEnabled;
}

/// Whether fired lines reach a kitchen board here.
export function kdsEnabled(): boolean {
  return state.kdsEnabled;
}

export function tipsEnabled(): boolean {
  return state.tipsEnabled;
}

// The tip keys the pay screen offers, as whole percentages of the bill in the store's order: what
// the edge sent, or the three it always offered where it sent nothing.
export function tipPercents(): readonly number[] {
  return state.tipPercents ?? DEFAULT_TIP_PERCENTS;
}

// The guest counts the pay screen's even split offers: every number from two up to the store's
// most, or up to six where the edge sent none. None where the store takes a bill in one payment
// (ADR-0220), since every share but the last is a payment of its own.
export function splitWays(): readonly number[] {
  if (!state.partPayments) {
    return [];
  }
  const most = state.splitWaysMax ?? DEFAULT_SPLIT_WAYS_MAX;
  return Array.from({ length: most - 1 }, (_, index) => index + 2);
}

// Whether the store accepts `method` (a `PAYMENT_METHOD_*` wire name).
//
// An unloaded or unrestricted store accepts everything, which is why both are `true` rather than
// only the unrestricted one: refusing every tender while the price book loads would leave a till
// with no way to take money at all, and the edge is the authority that refuses either way.
export function tenderAccepted(method: string): boolean {
  const accepted = state.acceptedTender;
  return accepted === null || accepted.includes(method);
}

// The channels the counter reads a book for (ADR-0146): takeaway, the channel every walk-in took
// before a store could choose, and the dining room, for a store whose walk-ins are eaten in.
export const TAKEAWAY = "SALES_CHANNEL_TAKEAWAY";
export const DINE_IN = "SALES_CHANNEL_DINE_IN";
// A delivery order the counter opens, where the store offers a delivery order type (ADR-0260).
export const DELIVERY = "SALES_CHANNEL_DELIVERY";

// What a store may set its walk-ins to (ADR-0160 decision 2).
const WALK_IN_CHANNELS: readonly string[] = [
  "WALK_IN_CHANNEL_TAKEAWAY",
  "WALK_IN_CHANNEL_DINE_IN",
  "WALK_IN_CHANNEL_ASK",
];

// The channel the counter opens a walk-in on, as the edge sent it with the price book (ADR-0160
// decision 2), and takeaway where it sent none: an edge older than the setting opens every walk-in
// for takeaway.
export function walkInChannel(): string {
  return state.walkInChannel ?? "WALK_IN_CHANNEL_TAKEAWAY";
}

// The sales channel a walk-in opens on when the till names none: the dining room where the store
// eats its walk-ins in, and takeaway otherwise. Under `WALK_IN_CHANNEL_ASK` the till names the
// guest's answer, and only an older till names none; the edge then opens takeaway.
export function walkInSalesChannel(): string {
  return walkInChannel() === "WALK_IN_CHANNEL_DINE_IN" ? DINE_IN : TAKEAWAY;
}

// Whether the counter asks each walk-in guest whether they eat in or take away.
export function walkInAsks(): boolean {
  return walkInChannel() === "WALK_IN_CHANNEL_ASK";
}

// The sales channel a walk-in is on, whose book the order screen shows: the one it was opened on
// where the till knows it, and the store's walk-in channel otherwise.
export function walkInOrderChannel(orderId: string): string {
  return state.walkInChannels[orderId] ?? walkInSalesChannel();
}

// Whether a walk-in is eaten in, which the order screen says where the store asks: as the till
// opened it or the edge's live read names it, and `undefined` while the till does not know.
export function walkInEatenIn(orderId: string): boolean | undefined {
  const channel = state.walkInChannels[orderId];
  return channel === undefined ? undefined : channel === DINE_IN;
}

// The channel an edge sent, or `null` where it sent none the till knows.
function readWalkInChannel(sent: unknown): string | null {
  return typeof sent === "string" && WALK_IN_CHANNELS.includes(sent) ? sent : null;
}

// Holds the book an edge served for `channel`, merged by id as the store's own book is.
// Applies one walk-in channel's price book (ADR-0146), from the engine's read.
export function setWalkInBook(channel: string, book: MenuResponse): void {
  setState("walkInMenu", channel, reconcile(book.items, { key: "menu_item_id" }));
  setState("walkInModifierGroups", channel, book.modifier_groups);
}

// Applies the store's published price book (ADR-0063) to the projection, from the engine's read
// (`./registry`). An empty menu is a real answer — the store has published none — and the screen
// says so.
export function applyMenu(response: MenuResponse): void {
  // Merged by id rather than replaced, so an item that did not change keeps its place and its
  // button: an item brought back reads the price book again, and a till mid-tap in marking mode
  // must not have every button on the screen swapped under the next tap.
  setState("menu", reconcile(response.items, { key: "menu_item_id" }));
  indexCodes(response.items, response.scan_keystroke_window_ms, response.barcode_enabled);
  applyTabFlags(response);
  applyRecipientFlag(response);
  applyWeighing(response);
  setState("currency", response.currency);
  setState("tipsEnabled", response.tips_enabled);
  setState("seatsEnabled", response.seats_enabled);
  setState("modifierGroups", response.modifier_groups);
  setState("tablesEnabled", response.tables_enabled);
  setState("kdsEnabled", response.kds_enabled);
  setState("acceptedTender", response.accepted_tender);
  setState("tipPercents", readTipPercents(response.tip_percents));
  setState("splitWaysMax", readSplitWaysMax(response.split_ways_max));
  setState("walkInChannel", readWalkInChannel(response.walk_in_channel));
  applyOrderChannels(response);
  setState("checkBeforePayment", response.check_before_payment === true);
  setState("discountEntry", response.discount_entry ?? "DISCOUNT_ENTRY_AMOUNT");
  setState("partPayments", response.part_payments === true);
  applyPayFirst(response);
  setState("coursesEnabled", response.courses_enabled);
  setState("courses", response.courses);
}

// The quick-cash keys the pay pad offers, in minor units, ascending (ADR-0105).
//
// The published list once `applyLocale` applies, and the compiled-in table for that currency until it
// does. The fallback is the same never-blank contract as `DEFAULT_FLOOR` and `DEFAULT_CURRENCY`: a
// till whose locale has not synced keeps the keys it had, and the published list replaces them
// wholesale — including with an empty list, which is a store saying "exact amount only" rather than
// a read that has not happened.
export function cashDenominations(): readonly number[] {
  return state.cashDenominations ?? fallbackQuickCash(storeCurrency());
}

// What this store's cash rounds to, in minor units, or `null` for a country that rounds nothing
// (ADR-0105). No compiled-in fallback table behind it, unlike the quick-cash keys: guessing a
// country's coinage would have a till round a guest's money to an increment nobody published.
export function cashRoundingIncrement(): number | null {
  return state.cashRoundingIncrement;
}

// How many decimal places this store's currency has (ADR-0134): the published answer once
// `applyLocale` applies, and the compiled-in one for that currency until it does — the same
// never-blank contract `cashDenominations` keeps.
export function currencyExponent(): number {
  return state.currencyExponent ?? fallbackExponent(storeCurrency());
}

// How this store's country writes a number (ADR-0136): the published answer once `applyLocale`
// lands, and the widespread `1,234.50` convention until it does — the same never-blank contract
// `cashDenominations` and `currencyExponent` keep.
//
// Unlike the exponent, this cannot be caught out by a falsy published value: `0 ?? x` is `0`, which
// is how a published zero exponent beat a correct fallback, but an object is either there or it is
// not.
export function numberFormat(): NumberFormat {
  return state.numberFormat ?? FALLBACK_NUMBER_FORMAT;
}

// Everything `formatMoney` needs, bound to this store — the one place the two halves are paired, so
// no screen can draw a figure with one store's decimals and another store's marks.
export function moneyStyle(): MoneyStyle {
  return { exponent: currencyExponent(), format: numberFormat() };
}

// An amount as this store writes it. The screens' entry point, and the reason `formatMoney` takes
// the exponent as an argument: binding it in one place means no screen can render a price without
// it, and none of them has to know the number.
export function formatAmount(m: Money): string {
  return formatMoney(m, moneyStyle());
}

// What a cashier typed, in minor units, or `null` when it is not a figure the till can send. The
// twin of `formatAmount`, and the half that matters most: this is the *input* path, where a wrong
// exponent does not merely look wrong — it sends a different amount of money.
export function parseAmount(text: string): number | null {
  return parseWhole(text, currencyExponent());
}

// Applies the store's money settings (ADR-0105), from the engine's read. A failed read leaves the
// previous keys in place, so a blip does not strand a cashier with one button mid-service.
export function applyLocale(response: LocaleResponse): void {
  setState("cashDenominations", response.cash_denominations);
  setState("cashRoundingIncrement", response.cash_rounding_increment);
  setState("currencyExponent", response.currency_exponent);
  setState("numberFormat", response.number_format);
  adoptStoreLanguage(response.display_language);
}

// Applies the store's published button plan (ADR-0066, C4). An empty plan is a real answer — the
// console has laid nothing out, and the screen falls back to the flat price book.
export function applyLayout(response: LayoutResponse): void {
  setState("layout", response.categories);
  setState("layoutOpening", response.default_category_id ?? null);
  setState("layoutFavourites", response.favourites_category_id ?? null);
}

// The reasons a void, a comp or a refund may cite, from the edge's live session (ADR-0115).
export function applyReasonCodes(response: ReasonCodesResponse): void {
  setState("reasonCodes", response.reasons);
}

// The entries a picker may offer for one action (a `REASON_ACTION_*` wire name).
//
// Filtered on `applies_to`, which is the whole point of tagging an entry per action: `OUT_OF_STOCK`
// is a real, active reason for refusing a guest's order and is **not** one for voiding, so offering
// it on the void picker would produce a refusal the operator cannot act on. The edge asks the same
// question before it writes the event, so this filter agrees with the authority rather than
// duplicating a rule.
export function reasonsFor(action: string): ReasonCodeEntry[] {
  return state.reasonCodes.filter((reason) => reason.applies_to.includes(action));
}

// What the store is in the middle of: every open order, its lines, and the bill already on it.
//
// The other loaders describe what the store *sells*. None of them describes what it is *doing*, and
// a device learns that from the fan-out — which carries what happens next, never what already
// happened. So a till that reloaded, a tablet that woke from sleep and a kitchen display switched on
// mid-service each drew an empty order over live food: `linesForTable` had no order for the table,
// and `firedLines` had no lines at all. This is the read that gives a device back what it missed.
//
// It **merges** rather than replaces. Events can land while the request is in flight, and the fold
// is the authority on anything newer than this snapshot; replacing wholesale would drop a line added
// a moment ago. Read through the engine (`./registry`): a failed read leaves what we hold.
export function loadLiveOrders(): Promise<void> {
  return load("live_orders");
}

// Writes a line the live read or its added event answers, into the object already held for it when
// there is one. The
// order screen lists lines by object, so a read that put a new object in place of every line rebuilt
// every row, and closed whatever a row had open (a reprice keypad mid-entry, found in CI once the
// debug edge answered faster). Fields the read does not carry are dropped, as a replacement did.
function keepLine(draft: StoreShape, next: OrderLine): void {
  const held = draft.lines[next.orderLineId];
  if (held === undefined) {
    draft.lines[next.orderLineId] = next;
    return;
  }
  const fields = held as unknown as Record<string, unknown>;
  for (const field of Object.keys(fields)) {
    if (!(field in next)) delete fields[field];
  }
  Object.assign(held, next);
}

// Applies the live orders read (`./live-orders-read`).
export function applyLiveOrders(read: LiveOrdersRead): void {
  const { orders, kitchen } = read;
  const live = new Set(orders.map((order) => order.order_id));
  const opened = walkInsOpenedSince(read).flatMap((orderId) => {
    const channel = state.walkInChannels[orderId];
    return channel === undefined ? [] : [[orderId, channel] as const];
  });
  const waiting = (kitchen ?? []).filter((order) => !live.has(order.order_id));
  setState(
    produce((draft) => {
      // The answer is the whole live set, so it replaces the one held rather than merging into it:
      // an order this device thought open and the edge no longer lists has been settled.
      draft.liveOrders = Object.fromEntries(orders.map((order) => [order.order_id, true]));
      // The channel of each walk-in the edge names one for, replacing the set held for the same
      // reason: a walk-in that is no longer live needs no book. One opened since the read began
      // keeps the guest's answer the till holds.
      draft.walkInChannels = Object.fromEntries([
        ...orders.flatMap((order) =>
          order.table_id === undefined && order.sales_channel !== undefined
            ? [[order.order_id, order.sales_channel] as const]
            : [],
        ),
        ...opened,
      ]);
      // The same for the kitchen's own set, when the edge answered: a paid order it no longer
      // lists has been bumped, or its day has ended.
      if (kitchen !== null) {
        draft.kitchenOrders = Object.fromEntries(waiting.map((order) => [order.order_id, true]));
      }
      for (const order of [...orders, ...waiting]) {
        // Every part still open on a split table, or on an edge older than that list, the one bill
        // it names.
        const open =
          order.open_bill_ids ?? (order.bill_id !== undefined ? [order.bill_id] : []);
        for (const id of open) {
          draft.billOrder[id] = order.order_id;
        }
        if (order.table_id !== undefined) {
          draft.tableOrder[order.table_id] = order.order_id;
          draft.orderTable[order.order_id] = order.table_id;
          if (open.length > 0) {
            draft.openBills[order.table_id] = [...open];
          }
        }
        for (const line of order.lines) {
          keepLine(draft, {
            orderLineId: line.order_line_id,
            orderId: order.order_id,
            name: line.display_name,
            quantityMilli: line.quantity.milli,
            lineTotal: line.line_total,
            state: line.state,
            // `?? []` for an edge that predates the field, not for one that sends an empty list:
            // both mean the line carries no modifiers, and the till draws the same row either way.
            modifierMenuItemIds: line.modifier_menu_item_ids ?? [],
            modifierChoices: parseChoices(line.modifier_choices),
            // `?? undefined` for an edge older than either field: the line then reads as before.
            menuItemId: line.menu_item_id ?? undefined,
            componentShares: parseShares(line.component_shares),
            seat: line.seat,
            // `?? undefined` because the wire omits it rather than sending null, and an absent
            // course is a line on none — the state every line is in until a store authors one.
            courseId: line.course_id ?? undefined,
            // `?? undefined` for an edge that predates the field as much as for a line not yet
            // fired: both mean the board has no age to show, and it draws the same row either way.
            firedTime: line.fired_time ?? undefined,
            stationId: line.station_id ?? undefined,
            notePresent: line.note_present ?? false,
            note: line.note ?? undefined,
          });
          if (line.bumped) {
            draft.bumped[line.order_line_id] = true;
          }
        }
      }
      // The read is the whole live set, so an order it does not list, the kitchen is not still
      // making, and no table or walk-in opened since the read began holds, has ended: its lines go.
      const kept = new Set([
        ...live,
        ...Object.keys(draft.kitchenOrders),
        ...Object.values(draft.tableOrder),
        ...opened.map(([orderId]) => orderId),
      ]);
      for (const line of Object.values(draft.lines)) {
        if (!kept.has(line.orderId) && !line.orderId.startsWith(PENDING)) {
          forgetLines(draft, line.orderId);
        }
      }
    }),
  );
  // Each table's guest count as the edge holds it, so a till that reloads knows what one that heard
  // the seat knows (`./flows.ts`): omitted, the table was seated without one, as on the live link.
  recordAllGuests(
    orders.flatMap((order) =>
      order.table_id === undefined ? [] : [[order.table_id, order.guest_count ?? undefined] as const],
    ),
  );
}

// The shift open on this store right now (F4).
//
// A shift used to live only in the browser that opened it: a reload, a second till or a tablet that
// restarted mid-shift drew "No shift open" and offered to open one, the edge refused because one was
// open, and nothing on screen could count or close it. Read through the engine: an edge that
// predates the route, or a blip, leaves whatever is held.
export function loadShift(): Promise<void> {
  return load("shift");
}

// Applies the shift the edge answered, or none. The expectation only where the store's count is
// not blind (ADR-0160): a blind store is sent none.
export function applyShift(response: ShiftResponse | null): void {
  replaceShift(response === null ? null : shiftInfo(response));
}

// Applies a shift event about this device's drawer. The shift already held keeps every figure the
// edge answered (the expectation, what was paid in and out) and takes the event's state, and its
// count where the event carries one; any other shift replaces it, and is read back for its figures.
function heardShift(shiftId: string, shiftState: string, counted?: Money): void {
  const kept = keptShift(state.shift, shiftId, shiftState, counted);
  replaceShift(kept ?? { shiftId, state: shiftState, counted });
  if (kept === null) void loadShift();
}

// This device's shift closed, as its live link heard it. The shift already held keeps the figures the
// close's answer gave it (paid in and out, dropped, voided, the report), which the event does not
// carry: it can reach the link after that answer, and replacing the shift with its four figures lost
// them.
function heardClosed(shiftId: string, expected: Money | null, counted: Money | null, variance: Money | null): void {
  const held = state.shift?.shiftId === shiftId ? state.shift : null;
  const figures = { expected: expected ?? held?.expected, counted: counted ?? held?.counted, variance: variance ?? held?.variance };
  replaceShift({ ...held, ...figures, shiftId, state: "SHIFT_STATE_CLOSED" });
}

// Sets the shift outright. A store *merges* an object set at a path, so setting an open shift over a
// closed one would keep the closed one's variance on screen; naming every field is what replaces it.
function replaceShift(info: ShiftInfo | null): void {
  setState(
    "shift",
    info === null
      ? null
      : {
          shiftId: info.shiftId,
          state: info.state,
          expected: info.expected,
          counted: info.counted,
          variance: info.variance,
          reportPrint: info.reportPrint,
          paidIn: info.paidIn,
          paidOut: info.paidOut,
          dropped: info.dropped,
          dayEnded: info.dayEnded,
          voided: info.voided,
          assignee: info.assignee,
          counting: info.counting,
        },
  );
}

// Every drawer the store keeps (ADR-0167). Read through the engine: an edge that predates the
// read, or a blip, leaves whatever is held, and a till that never read one shows one drawer.
//
// `fresh` for a read a live-link event sets off: a read already out may have been answered before
// the event's change, so the event's read follows it instead of joining it (`load`).
export function loadDrawers(fresh = false): Promise<void> {
  return load("drawers", fresh);
}

export function applyDrawers(response: DrawersResponse): void {
  setState("drawers", reconcile(response));
}

// Whether the store keeps a drawer per till, as the store server last said (ADR-0167 decision 1).
export function drawerPerTill(): boolean {
  return state.drawers?.drawer_model === "DRAWER_MODEL_PER_TERMINAL";
}

// The till this device is, whose drawer is its own, where the store keeps a drawer per till; absent
// where it keeps one, and for a device that is no till.
export function ownTill(): string | undefined {
  return drawerPerTill() ? state.drawers?.terminal_device_id : undefined;
}

// Whether a cash event naming `till` is about this device's own drawer: one naming none is about the
// store's one drawer, which is every device's. `null` where the till cannot tell — before the first
// drawers read, or on one from before the store changed model — and the shift is read back instead.
function ownDrawer(till: string | null): boolean | null {
  if (till === null) {
    return true;
  }
  return drawerPerTill() ? till === state.drawers?.terminal_device_id : null;
}

// The cloud link and the outbox, for the status bar (ADR-0137). A failed read keeps the last one:
// a bar that blanked on every blip would flicker exactly when the network is worst.
export async function loadSync(): Promise<void> {
  try {
    setState("sync", await api.sync());
  } catch {
    // Keep the last reading; the next poll tries again.
  }
}

// Voids a bill before it settles. A bill is money whether or not the kitchen started, so it needs a
// manager — unless the store enforces each person's own set and the person holds the void directly,
// which is why `approval` is optional (ADR-0158).
//
// The table goes back to occupied. The bill is gone but the order is not — the lines are still
// there, and a cashier who voided the wrong bill can open another one on the same table.
/// Takes money off a bill, and hands back what it now comes to.
///
/// The edge's own figures are returned rather than a bare acknowledgement, and the caller shows
/// them: the till must never subtract a discount from a total itself, because the tax follows the
/// reduced base and a second opinion about it is a second price for the same meal.
///
/// The approval is optional in the shape and required by the act today. No store publishes a
/// discount ceiling, so the edge reads it as zero and every discount needs a manager — but the till
/// sends the same request either way, and the edge answers when the manager is what is missing.
export async function applyDiscount(
  billId: string,
  ask: DiscountAsk,
  reasonCodeId: string,
  approval?: ApproverRequest,
): Promise<DiscountResponse> {
  return api.discountBill(billId, {
    ...ask,
    reason_code_id: reasonCodeId,
    ...approval,
  });
}

// How a discount was entered (ADR-0314): an amount, or a rate of what is left on the bill, which
// the edge turns into an amount by the store's rounding. The till never computes the figure.
export type DiscountAsk = { amount: Money } | { rate: Ratio };

// Waives one of a bill's fees, citing a reason (ADR-0159 decision 5). The answer is the bill as it
// now stands, which the screen shows in place of what it held.
export async function waiveFee(
  billId: string,
  feeId: string,
  reasonCodeId: string,
  approval?: ApproverRequest,
): Promise<CheckResponse> {
  return api.waiveFee(billId, feeId, { reason_code_id: reasonCodeId, ...approval });
}

// A line's price the edge changed (ADR-0219): its new total, before the fan-out says so too.
export function applyRepriced(orderLineId: string, lineTotal: Money): void {
  if (state.lines[orderLineId] !== undefined) {
    setState("lines", orderLineId, { pending: false, lineTotal });
  }
}

export async function voidBill(
  billId: string,
  reasonCodeId: string,
  approval?: ApproverRequest,
): Promise<VoidBillResponse> {
  const voided = await api.voidBill(billId, { reason_code_id: reasonCodeId, ...approval });
  applyVoided(billId);
  return voided;
}

// A void the edge committed, whether it answered or a re-read found it later (ADR-0204).
export function applyVoided(billId: string): void {
  setState(
    produce((draft) => {
      const closed = closeBill(draft, billId);
      if (closed !== null && closed.stillOpen === 0) {
        afterLastVoid(draft, closed.table, draft.billOrder[billId]);
      }
    }),
  );
}

// What one bill owes and the lines it covers — the pay screen's figure once a table can hold more
// than one bill (ADR-0128).
export async function loadBillCheck(billId: string): Promise<BillCheckResponse> {
  return api.billCheck(billId);
}

// A split the edge committed (ADR-0128), whether it answered or a re-read of the table's bills found
// it later (ADR-0204): the parts take the source's place on its table's list, so the first part is
// the bill the pay screen offers next.
//
// The fan-out brings the same facts — each part's `billing.bill.opened`, then the split — and may
// land before this does. Either order ends with the same list: a part already folded is not added
// twice, and a source already folded away is simply not there to replace.
export function applySplit(billId: string, partIds: readonly string[]): void {
  setState(
    produce((draft) => {
      const order = draft.billOrder[billId];
      if (order !== undefined) {
        for (const id of partIds) {
          draft.billOrder[id] = order;
        }
      }
      const table = Object.keys(draft.openBills).find((key) => {
        const ids = draft.openBills[key] ?? [];
        return ids.includes(billId) || partIds.some((id) => ids.includes(id));
      });
      if (table === undefined) {
        return;
      }
      const open = draft.openBills[table] ?? [];
      const others = open.filter((id) => id !== billId && !partIds.includes(id));
      const at = open.indexOf(billId);
      draft.openBills[table] =
        at < 0 ? [...partIds, ...others] : [...others.slice(0, at), ...partIds, ...others.slice(at)];
    }),
  );
}

/** The order a bill this device knows is on. */
export function orderOfBill(billId: string): string | undefined {
  return state.billOrder[billId];
}

// A merge the edge committed, answered or found by a re-read (ADR-0204): the absorbed bills close.
// Undoing a split is a merge, never an edit (ADR-0128 decision 10).
export function applyMerged(absorbed: readonly string[]): void {
  setState(
    produce((draft) => {
      for (const id of absorbed) {
        closeBill(draft, id);
      }
    }),
  );
}

export async function settle(
  billId: string,
  payments: PaymentRequest[],
  buyer?: BuyerRequest,
): Promise<BillResponse> {
  const response = await api.settleBill(billId, { payments, buyer, ...ownOverride() });
  applySettled(billId, response);
  return response;
}

// A settle the edge committed, whether it answered or a re-read found it later (ADR-0204): the bill
// leaves its table, and the table takes the state the edge gave it.
export function applySettled(billId: string, response: BillResponse): void {
  setState(
    produce((draft) => {
      const closed = closeBill(draft, billId);
      if (closed === null) {
        return;
      }
      if (closed.stillOpen === 0) {
        delete draft.paidPart[closed.table];
      } else {
        draft.paidPart[closed.table] = true;
      }
      // The edge's answer, not this device's guess: it knows every part, including one opened on
      // another till a moment ago.
      if (response.table_state !== undefined) {
        draft.tableState[closed.table] = response.table_state;
      }
    }),
  );
}

// ---- shift, driven by the operator's own commands ---------------------------

// Each with the note-by-note breakdown where the till counted one (ADR-0186), which adds up to it.
export async function openShift(floatMinor: number, breakdown?: CountBreakdown): Promise<void> {
  const opening = { currency_code: storeCurrency(), amount_minor: floatMinor };
  replaceShift(shiftInfo(await api.openShift({ opening_float: opening, ...breakdown })));
}

export async function countShift(shiftId: string, countedMinor: number, breakdown?: CountBreakdown): Promise<void> {
  const response = await api.countShift(shiftId, { counted_minor: countedMinor, ...breakdown, ...ownOverride() });
  setState("shift", "state", response.state);
  setState("shift", "counted", response.counted_amount);
  setState("shift", "expected", response.expected_amount);
}

// With the reason for an over or short the store asks one of, where it asked (ADR-0167 decision 12).
export async function closeShift(shiftId: string, reasonCodeId?: string): Promise<ShiftInfo> {
  const response = await api.closeShift(
    shiftId,
    reasonCodeId === undefined && ownOverride().approver_code === undefined
      ? undefined
      : { ...ownOverride(), reason_code_id: reasonCodeId },
  );
  const info = shiftInfo(response);
  replaceShift(info);
  return info;
}

// ---- every till's drawer, where the store keeps one per till (ADR-0167 decision 3) -------------
//
// Each answers the drawer it acted on and reads every drawer back. One that is this device's own
// is shown as its own commands show it, so the drawer at the top of the Shift screen moves too.

// Starts `till`'s drawer on a float, with an approver where it is another till's and the person needs
// one.
export async function openDrawerShift(
  till: string,
  floatMinor: number,
  approval?: ApproverRequest,
  assignee?: string,
): Promise<ShiftResponse> {
  const response = await api.openShift({
    opening_float: { currency_code: storeCurrency(), amount_minor: floatMinor },
    terminal_device_id: till,
    assigned_staff_code: assignee?.trim() || undefined,
    ...approval,
  });
  if (till === ownTill()) {
    replaceShift(shiftInfo(response));
  }
  await loadDrawers();
  return response;
}

// Enters the blind count of one drawer's shift.
export async function countDrawerShift(
  shiftId: string,
  countedMinor: number,
  approval?: ApproverRequest,
): Promise<ShiftResponse> {
  const response = await api.countShift(shiftId, { counted_minor: countedMinor, ...approval });
  if (state.shift?.shiftId === shiftId) {
    replaceShift(shiftInfo(response));
  }
  await loadDrawers();
  return response;
}

// Closes counted drawers: one on its own, which prints its own report as a close always has, or
// several in one act, every one or none, under one approver (ADR-0167 decision 10). Each drawer's
// figures come back, with what came of a combined slip where the store prints one.
export async function closeDrawerShifts(
  shiftIds: readonly string[],
  approval?: ApproverRequest,
  reasons: Readonly<Record<string, string>> = {},
): Promise<{ shifts: ShiftResponse[]; slip?: string }> {
  const [only] = shiftIds;
  // The reason given each drawer whose over or short the store asked one of (ADR-0167 decision 12),
  // and nothing more where it asked none, as before.
  const given = Object.entries(reasons).map(([shift_id, reason_code_id]) => ({
    shift_id,
    reason_code_id,
  }));
  const closed =
    shiftIds.length === 1 && only !== undefined
      ? {
          shifts: [
            await api.closeShift(
              only,
              given.length === 0 ? approval : { ...approval, reason_code_id: reasons[only] },
            ),
          ],
          shift_report_print: undefined,
        }
      : await api.batchCloseShifts({
          shift_ids: [...shiftIds],
          ...approval,
          ...(given.length === 0 ? {} : { variance_reasons: given }),
        });
  for (const response of closed.shifts) {
    if (response.shift_id === state.shift?.shiftId) {
      replaceShift(shiftInfo(response));
    }
  }
  await loadDrawers();
  return { shifts: closed.shifts, slip: closed.shift_report_print };
}

// Cash paid into or out of the drawer outside a sale (ADR-0165): the edge's new totals replace the
// held ones, and what came of opening the drawer goes back to the screen.
export async function recordCashMovement(
  shiftId: string,
  direction: "in" | "out",
  amountMinor: number,
  reasonCodeId: string,
): Promise<DrawerOutcome | undefined> {
  const movement = { amount_minor: amountMinor, reason_code_id: reasonCodeId, ...ownOverride() };
  const response =
    direction === "in" ? await api.paidIn(shiftId, movement) : await api.paidOut(shiftId, movement);
  // The shift as the edge answered: what was paid in and out, and what the drawer should hold, which
  // a store whose count is not blind is shown.
  applyShift(response);
  return response.drawer_open;
}

// The drawer opened without a sale, with a manager's code and PIN (ADR-0165) — or with none, where
// the store enforces each person's own set and the person holds the act directly (ADR-0158).
export async function openDrawerNoSale(
  reasonCodeId: string,
  approval?: ApproverRequest,
): Promise<DrawerOutcome> {
  const response = await api.openDrawer({ reason_code_id: reasonCodeId, ...(approval ?? ownOverride()) });
  return response.drawer_open;
}
