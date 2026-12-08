import { For, Show, createSignal, onMount } from "solid-js";
import { useNavigate } from "@solidjs/router";

import { ApproverFields } from "../components/ApproverFields";
import { ClosedCard } from "../components/ClosedCard";
import { Handover, ReprintSlip, handingOver } from "../components/Handover";
import { DayClosed, ShiftXButton } from "../components/ShiftXRead";
import { ShiftNotices } from "../components/ShiftNotices";
import { CountField } from "../components/CountField";
import { AssigneeField, DrawerOwner } from "../components/DrawerOwner";
import { Keypad } from "../components/Keypad";
import { PageHeader } from "../components/ui";
import { SafeDrop } from "../components/SafeDrop";
import { PendingSettle } from "../components/PendingSettle";
import { OpenTabsWarning } from "../components/OpenTabsWarning";
import { RefusalPanel } from "../components/RefusalPanel";
import { useOwnShiftActs } from "../state/shift-acts";
import { useMovementAct, useNoSaleAct } from "../state/cash-acts";
import { useDrawerListAct } from "../state/drawer-list-acts";
import { CashTotals } from "../components/ShiftCashLines";
import type { ApproverRequest, DrawerEntry, DrawerOutcome, ShiftResponse } from "../api/schemas";
import { t, type MessageKey } from "../i18n";
import { WhyNoReason } from "../components/StoreData";
import { money, type Money } from "../lib/money";
import {
  currencyExponent,
  drawerPerTill,
  formatAmount,
  loadDrawers,
  loadShift,
  ownTill,
  parseAmount,
  reasonsFor,
  state,
  storeCurrency,
} from "../state/store";
import { openingFloatMinor } from "../state/session";
import { printOutcomeKey } from "../lib/print";
import { asksApprover, can } from "../state/permissions";
import { overrideAsks } from "../state/drawer-access";
import { EMPTY_COUNT, fieldAmount } from "../state/cash-count";
import { RegionsContext, type Regions } from "../../../packages/package-renderer/src/regions";
import { NO_ACTS, PackageScreen } from "../package/screen";

// The reason list's three acts for the drawer (ADR-0115), as `/api/reason-codes` spells them.
const PAID_IN = "REASON_ACTION_CASH_PAID_IN";
const PAID_OUT = "REASON_ACTION_CASH_PAID_OUT";
const DRAWER_OPEN = "REASON_ACTION_DRAWER_OPEN";
// …and the close's, where the store asks a reason of a large over or short (ADR-0167 decision 12).
const CASH_VARIANCE = "REASON_ACTION_CASH_VARIANCE";

// What to tell the cashier about the drawer after an act that opened it (ADR-0165). A drawer that
// should have sprung and did not is said in red, because cash is waiting to go in or come out; a
// till with no drawer connected says to use the key, quietly, because that is its ordinary state.
function drawerKey(outcome: DrawerOutcome): MessageKey {
  switch (outcome) {
    case "OPENED":
      return "shift.drawer_opened";
    case "NO_DRAWER":
      return "shift.drawer_no_drawer";
    default:
      return "pay.drawer_unavailable";
  }
}

// The refusals an act on a drawer in the list words for itself (ADR-0167): the till's one sentence
// for each speaks of a table or of this device, where it is the drawer picked that changed.
const DRAWER_REASONS: Readonly<Record<string, MessageKey>> = {
  TRANSITION_REFUSED: "error.drawer_changed",
  SHIFT_ALREADY_OPEN: "error.drawer_already_open",
  NOT_A_TILL: "error.drawer_not_a_till",
};

// Where a drawer in the list stands: closed, its shift open, or counted and waiting to close.
type DrawerPhase = "closed" | "open" | "counted";

function drawerPhase(drawer: DrawerEntry): DrawerPhase {
  if (drawer.shift === null) {
    return "closed";
  }
  return drawer.shift.state === "SHIFT_STATE_COUNTED" ? "counted" : "open";
}

// A drawer's handle in the list: its till. The store's one drawer has none, and is never listed.
type ShiftCard = "cash" | "count" | "handover";
const cardClass = (on: boolean) =>
  `min-h-touch rounded-token border px-2 text-sm font-semibold ${on ? "border-primary bg-surface text-ink" : "border-line text-ink-muted"}`;

const tillKey = (drawer: DrawerEntry) => drawer.terminal_device_id ?? "";

// A drawer's till by name, or one the store no longer lists, whose shift is still open.
const drawerName = (drawer: DrawerEntry) => drawer.name ?? t("shift.drawer_unlisted");

// What a drawer closed from the list came to, by its till's name.
interface ClosedDrawer {
  name: string;
  shift: ShiftResponse;
}

// The cash shift: open with a float, pay cash in and out, enter the blind count (the screen shows
// nothing about what is expected), then close to reveal the variance. The blindness is the control
// — counting before the expectation is shown (§11.1) — so the count field never sits beside an
// expected figure. What was paid in and out is shown, because the cashier entered it: it says
// nothing about the cash taken on bills, which is the part the close keeps to itself.
//
// Two of the store's settings change that (ADR-0160 decision 2). `shift.opening_float_minor` fills
// in the float, which the cashier may change before opening. `shift.blind_close` off has the edge
// send what the drawer should hold, and then, and only then, the count field shows it.
//
// Where the store keeps a drawer per till (ADR-0167), all of that is this till's own drawer, which
// comes first, on its till's own float. A device that is no till says so and offers no drawer of
// its own. Below it, for a person who may act on another till's drawer, every till's drawer: start
// one or several, count one, and close one or several together, each with a manager's code and PIN
// where the person needs one. What the store waits to change to, and a drawer open past its
// business day, are said wherever they apply.
//
// A close over or short by more than the store allows (`shift.variance_reason_minor`, ADR-0167
// decision 12) is answered with the variance its count fixed and the store's reasons for one, and a
// reason closes it. The count is final by then, so this shows what the close reveals anyway.
export function Shift() {
  const [amount, setAmount] = createSignal("");
  // The float field holds the store's float until the cashier types, and what they typed from then
  // on, an emptied field included. Set back after each act, so the next opening fills it in again.
  const [floatTyped, setFloatTyped] = createSignal(false);
  const [emptyAsked, setEmptyAsked] = createSignal(false);
  // The float or the count note by note, where the store counts so (ADR-0186): its total is sent.
  const [counted, setCounted] = createSignal(EMPTY_COUNT);
  // A paid in or out (ADR-0165 decision 1): the amount is typed first, then **Paid in** or **Paid
  // out** says which way, then a reason records it. Two taps after the number.
  const [movementAmount, setMovementAmount] = createSignal("");
  const [direction, setDirection] = createSignal<"in" | "out" | null>(null);
  const [moved, setMoved] = createSignal<{ key: MessageKey; amount: Money } | null>(null);
  // What came of the drawer for that movement, said beside it rather than under the no-sale button.
  const [movementDrawer, setMovementDrawer] = createSignal<DrawerOutcome | null>(null);
  // A drawer opened without a sale (decision 3): a manager's code and PIN, then the reason.
  const [openingDrawer, setOpeningDrawer] = createSignal(false);
  const [approverCode, setApproverCode] = createSignal("");
  const [approverPin, setApproverPin] = createSignal("");
  const [drawer, setDrawer] = createSignal<DrawerOutcome | null>(null);

  const shift = () => state.shift;
  const phase = () => shift()?.state ?? "NONE";

  // An open shift is one card at a time (ux-store #17): cash in and out, the count and close, or
  // the handover, each with its own keypad, rather than every keypad on one long page. Only the
  // cards the person may use are offered, and the first of them is shown until another is picked.
  const [chosenCard, setChosenCard] = createSignal<ShiftCard | null>(null);
  const cards = (): ShiftCard[] => [
    ...(can("cash.movement.record") ? (["cash"] as const) : []),
    ...(can("cash.shift.close") ? (["count"] as const) : []),
    ...(can("cash.shift.close") && can("cash.shift.open") && !noTill() ? (["handover"] as const) : []),
  ];
  const card = () => {
    const chosen = chosenCard();
    return chosen !== null && cards().includes(chosen) ? chosen : cards()[0];
  };
  const showCash = () => setChosenCard("cash");
  const showCount = () => setChosenCard("count");
  const showHandover = () => setChosenCard("handover");

  // Every drawer the store keeps, and which of them is this device's, where it keeps one per till.
  const drawers = () => state.drawers?.drawers ?? [];
  const ownDrawer = () => {
    const own = ownTill();
    return own === undefined
      ? undefined
      : drawers().find((drawer) => drawer.terminal_device_id === own);
  };
  // A device that is no till has no drawer of its own (decision 6).
  const noTill = () => drawerPerTill() && ownTill() === undefined;
  // Every till's drawer, for a person who may act on another till's, directly or with a manager's
  // approval (decision 3; ADR-0158 decision 6, the till hides what a person cannot do).
  const listShown = () => drawerPerTill() && can("cash.shift.manage_other_till");
  // The model the store has published while a drawer still open keeps the other (decision 8).
  const waiting = () => state.drawers?.waiting_drawer_model;

  // What the drawer should hold, as the edge reports it to a store whose count is not blind. Read
  // again when the screen opens on a shift still trading, so it includes the cash taken since the
  // shift was last read. A closed shift is left as it is, so its variance stays on screen.
  onMount(() => {
    const current = state.shift;
    if (current !== null && current.state !== "SHIFT_STATE_CLOSED") {
      void loadShift();
    }
    void loadDrawers();
  });

  // Every act on this till's own drawer waits for the one out to be answered.
  const navigate = useNavigate();
  // Opening, counting and closing it are money acts (`../state/shift-acts`): pending until the edge
  // answers, re-read rather than re-sent when it does not, and the fields cleared once it commits.
  const acts = useOwnShiftActs(() => {
    setAmount("");
    setFloatTyped(false);
    setCounted(EMPTY_COUNT);
  });
  onMount(() => {
    acts.resume();
    const shiftId = state.shift?.shiftId;
    if (shiftId !== undefined) movements.resume(shiftId);
  });
  const ownBusy = () =>
    acts.pending() !== null || movements.pending() !== null || noSale.sending();

  // A float as the cashier would type it: whole units of the currency, which is all the keypad
  // types. Nothing fills in for no float, as before the setting, nor for one that is not a whole
  // number of units, rather than open the shift on a different amount.
  const wholeUnits = (minor: number) => {
    const unit = 10 ** currencyExponent();
    return minor > 0 && minor % unit === 0 ? String(minor / unit) : "";
  };
  // The store's float, or where the store keeps a drawer per till this till's own (decision 4).
  const floatMinor = () => ownDrawer()?.default_float.amount_minor ?? openingFloatMinor();
  const storeFloat = () => wholeUnits(floatMinor());
  const floatText = () => (floatTyped() ? amount() : storeFloat());
  const typeFloat = (text: string) => {
    setFloatTyped(true);
    setAmount(text);
  };
  const floatParsed = () => fieldAmount(floatText(), counted());

  // Parsed in the store's own currency, not a literal (roadmap E5): the minor-unit scale differs
  // between currencies, so parsing a typed figure as VND on a two-decimal currency would be out by
  // a factor of a hundred on the store's own cash count.
  const parsed = () => fieldAmount(amount(), counted());
  const movementParsed = () => {
    const value = parseAmount(movementAmount());
    return value !== null && value > 0 ? value : null;
  };

  // Cash in and out and drops to the safe are money acts (`../state/cash-acts`): the screen says
  // what was recorded once the edge commits it, and what the drawer did where its answer says.
  const [drops, setDrops] = createSignal(0);
  const movements = useMovementAct((done) => {
    const key = { paid_in: "shift.paid_in_recorded", paid_out: "shift.paid_out_recorded", safe_drop: "shift.safe_drop_recorded" } as const;
    setMoved({ key: key[done.kind], amount: money(storeCurrency(), done.minor) });
    setMovementDrawer(done.drawer);
    if (done.kind === "safe_drop") setDrops(drops() + 1);
    else {
      setDirection(null);
      setMovementAmount("");
    }
  });
  const recordMovement = (way: "in" | "out", reasonCodeId: string) => {
    const current = shift();
    const value = movementParsed();
    if (current && value !== null) movements.move(current.shiftId, way, value, reasonCodeId);
  };

  const closeDrawerPanel = () => {
    setOpeningDrawer(false);
    setApproverCode("");
    setApproverPin("");
  };

  // A manager's code and PIN, where the person needs an approver for the drawer: everybody, where
  // the store does not enforce each person's own set (ADR-0158).
  const drawerAsks = () => asksApprover("cash.drawer.open_no_sale");
  const noSale = useNoSaleAct((outcome) => {
    setDrawer(outcome);
    closeDrawerPanel();
  });
  const openDrawer = (reasonCodeId: string) => {
    const approval = drawerAsks()
      ? { approver_code: approverCode(), approver_pin: approverPin() }
      : undefined;
    return noSale.open(reasonCodeId, approval);
  };

  const approverReady = () =>
    !ownBusy() &&
    (!drawerAsks() || (approverCode().trim() !== "" && approverPin().trim() !== ""));

  // The taps the step budget counts, named for what the operator is doing (`ui/scripts/step-budget.mjs`
  // resolves a declared step to the handler its element calls).
  const askPaidIn = () => setDirection("in");
  const askPaidOut = () => setDirection("out");
  const movementReason = (reasonCodeId: string) => {
    const way = direction();
    if (way !== null) {
      recordMovement(way, reasonCodeId);
    }
  };
  const askOpenDrawer = () => {
    setDrawer(null);
    setOpeningDrawer(true);
  };
  const drawerReason = (reasonCodeId: string) => void openDrawer(reasonCodeId);

  // The taps the step budget counts on this till's own drawer.
  // A float of nothing where the till has one to start with is asked again rather than recorded
  // (found in the phase-10 demo): an untouched counter totals 0, and a drawer opened on 0 that holds
  // its float closes over by the float. The second tap records 0, as the cashier then meant.
  const openShift = () => {
    const value = floatParsed();
    if (value === null) return;
    if (value.minor === 0 && floatMinor() > 0 && !emptyAsked()) return setEmptyAsked(true);
    setEmptyAsked(false);
    acts.open(value.minor, value.breakdown);
  };
  const countShift = () => {
    const value = parsed();
    const current = shift();
    if (value !== null && current) acts.count(current.shiftId, value.minor, value.breakdown);
  };
  const closeShift = () => {
    const current = shift();
    if (current) acts.close(current.shiftId);
  };
  // Where the store asks a reason first, the close's refusal brings the figures to ask it with.
  const varianceReason = (reasonCodeId: string) => {
    const current = shift();
    if (current) {
      acts.close(current.shiftId, reasonCodeId);
    }
  };
  // Only for the shift it was asked of: one closed meanwhile from the list asks nothing more.
  const owedHere = () => {
    const owed = acts.owed();
    return owed !== null && owed.shift_id === shift()?.shiftId ? owed : null;
  };

  // ---- every till's drawer (ADR-0167 decision 3) ----
  //
  // Which drawers are picked, the float or count typed for one, the approver for another till's,
  // and what the last act on them came to.
  const [picked, setPicked] = createSignal<readonly string[]>([]);
  const [listAmount, setListAmount] = createSignal("");
  const [listFloatTyped, setListFloatTyped] = createSignal(false);
  const [listCode, setListCode] = createSignal("");
  const [listPin, setListPin] = createSignal("");
  const [startedDrawers, setStartedDrawers] = createSignal<{
    started: string[];
    missed: string[];
    refusal: string | null;
  } | null>(null);
  const [countedDrawer, setCountedDrawer] = createSignal<string | null>(null);
  const [closedDrawers, setClosedDrawers] = createSignal<{
    drawers: ClosedDrawer[];
    slip?: string;
  } | null>(null);
  // The drawers a close was refused for until each has a reason, and the reasons given so far.
  const [owedDrawers, setOwedDrawers] = createSignal<readonly ShiftResponse[]>([]);
  const [givenReasons, setGivenReasons] = createSignal<Readonly<Record<string, string>>>({});

  // The drawers picked, as the list reads now, all in one state: what the list offers is what that
  // state allows. A drawer the list no longer has, or one that moved on, drops out.
  const pickedDrawers = () => {
    const chosen = drawers().filter((drawer) => picked().includes(tillKey(drawer)));
    const [first] = chosen;
    return first === undefined
      ? []
      : chosen.filter((drawer) => drawerPhase(drawer) === drawerPhase(first));
  };
  const pickedPhase = (): DrawerPhase | null => {
    const [first] = pickedDrawers();
    return first === undefined ? null : drawerPhase(first);
  };

  // Another till's drawer also takes `cash.shift.manage_other_till`, which a person may hold only
  // with a manager's approval: their code and PIN, for this one act, dropped after it.
  // A drawer that is another person's takes the override too, under the same approver (decision 9).
  const othersPicked = () =>
    pickedDrawers().some((drawer) => drawer.terminal_device_id !== ownTill());
  const listAsks = () =>
    (othersPicked() && asksApprover("cash.shift.manage_other_till")) ||
    pickedDrawers().some((drawer) => overrideAsks(drawer.shift?.assigned_employee_id));
  // Whom another till's drawer starting now is for, where the store assigns drawers.
  const [assignee, setAssignee] = createSignal("");
  const listApproval = (): ApproverRequest | undefined =>
    listAsks() ? { approver_code: listCode(), approver_pin: listPin() } : undefined;
  const listReady = () =>
    !listBusy() && (!listAsks() || (listCode().trim() !== "" && listPin().trim() !== ""));

  // One drawer picked to start fills in its own float, which the person may change; several start
  // each on its own.
  const listFloatText = () => {
    const [only] = pickedDrawers();
    return listFloatTyped() || only === undefined
      ? listAmount()
      : wholeUnits(only.default_float.amount_minor);
  };
  const typeListFloat = (text: string) => {
    setListFloatTyped(true);
    setListAmount(text);
  };
  const startReady = () =>
    listReady() && (pickedDrawers().length > 1 || parseAmount(listFloatText()) !== null);

  // A figure a close answered, or nothing where it answered none.
  const amountOf = (amount: Money | undefined) =>
    formatAmount(amount ?? money(storeCurrency(), 0));
  const drawerState = (drawer: DrawerEntry) => {
    switch (drawerPhase(drawer)) {
      case "closed":
        return t("shift.drawer_closed");
      case "counted":
        return t("shift.drawer_counted");
      default:
        return drawer.opened_clock === undefined
          ? t("shift.drawer_open")
          : t("shift.drawer_open_since", { time: drawer.opened_clock });
    }
  };

  // A tap picks a drawer, or puts it back. Drawers in one state go together, since they start or
  // close together; one in another state, or an open one, which is counted alone, picks afresh.
  const pickDrawer = (drawer: DrawerEntry) => {
    const key = tillKey(drawer);
    const current = pickedDrawers();
    listAct.dismiss();
    setStartedDrawers(null);
    setCountedDrawer(null);
    setClosedDrawers(null);
    setListAmount("");
    setListFloatTyped(false);
    if (owedDrawers().length > 0) {
      setOwedDrawers([]);
      setGivenReasons({});
      setListCode("");
      setListPin("");
    }
    if (current.some((chosen) => tillKey(chosen) === key)) {
      setPicked(current.filter((chosen) => tillKey(chosen) !== key).map(tillKey));
      return;
    }
    const [first] = current;
    const together =
      drawerPhase(drawer) !== "open" &&
      first !== undefined &&
      drawerPhase(first) === drawerPhase(drawer);
    setPicked(together ? [...current.map(tillKey), key] : [key]);
  };

  // The list's acts are money acts (`../state/drawer-list-acts`). The approver is dropped after each
  // whatever came of it, but for a close refused until its drawers have a reason, which the reason
  // step sends again at once with it.
  let closingNames = new Map<string, string>();
  const [closedUnread, setClosedUnread] = createSignal(false);
  const listAct = useDrawerListAct((done) => {
    if ("started" in done) {
      setStartedDrawers((was) => ({ started: [...(was?.started ?? []), done.started], missed: was?.missed ?? [], refusal: null }));
    } else if ("counted" in done) {
      setCountedDrawer(done.counted);
      setPicked([]);
      setListAmount("");
    } else if ("owed" in done) {
      setOwedDrawers(done.owed);
      return;
    } else {
      setOwedDrawers([]);
      setGivenReasons({});
      setClosedUnread("closedRead" in done);
      if ("closed" in done) {
        const drawersClosed = done.closed.shifts.map((closedShift) => ({ name: closingNames.get(closedShift.shift_id) ?? "", shift: closedShift }));
        setClosedDrawers({ drawers: drawersClosed, slip: done.closed.slip });
      }
      setPicked([]);
    }
    setListCode("");
    setListPin("");
  }, DRAWER_REASONS);
  const listBusy = () => listAct.pending() !== null;

  // Starts each drawer picked, one request each, so the edge records each start, the approver's
  // code and PIN going with each other till's. The first refusal stops it — a wrong PIN is not tried
  // again against the lockout — and so does one with no answer, which is checked before any other
  // is sent; the screen says which started and which did not.
  const startDrawers = async () => {
    const chosen = pickedDrawers();
    const approval = listApproval();
    const typed = chosen.length === 1 ? parseAmount(listFloatText()) : null;
    setStartedDrawers({ started: [], missed: [], refusal: null });
    let missed: DrawerEntry[] = [];
    for (const [index, drawer] of chosen.entries()) {
      const till = tillKey(drawer);
      const own = till === ownTill();
      await listAct.start(till, drawerName(drawer), typed ?? drawer.default_float.amount_minor, own ? undefined : approval, own ? undefined : assignee());
      if (!listAct.went()) {
        missed = chosen.slice(listAct.phase() === "idle" ? index : index + 1);
        break;
      }
    }
    setPicked(missed.map(tillKey));
    setListAmount("");
    setListFloatTyped(false);
    setStartedDrawers((was) => ({ started: was?.started ?? [], missed: missed.map(drawerName), refusal: null }));
    setListCode("");
    setListPin("");
  };

  // The blind count of the one open drawer picked: what it should hold is on screen only where the
  // read carries it, never worked out here.
  const countDrawer = () => {
    const [drawer] = pickedDrawers();
    const value = parseAmount(listAmount());
    if (drawer !== undefined && drawer.shift !== null && value !== null) {
      void listAct.count(drawer.shift.shift_id, drawerName(drawer), value, listApproval());
    }
  };

  // Closes the counted drawers picked: one on its own, or several in one act, every one or none,
  // under one approver (decision 10). Each drawer's figures come back, with what printed.
  const closeDrawers = () => {
    closingNames = new Map<string, string>();
    for (const drawer of pickedDrawers()) {
      if (drawer.shift !== null) {
        closingNames.set(drawer.shift.shift_id, drawerName(drawer));
      }
    }
    void listAct.close([...closingNames.keys()], listApproval(), givenReasons());
  };

  // A reason for one drawer owed one; once each has its reason, the close goes again with them.
  const drawerVarianceReason = (shiftId: string, reasonCodeId: string) => {
    const given = { ...givenReasons(), [shiftId]: reasonCodeId };
    setGivenReasons(given);
    if (owedDrawers().every((owed) => given[owed.shift_id] !== undefined)) {
      closeDrawers();
    }
  };
  const owedName = (owed: ShiftResponse) => {
    const listed = drawers().find((drawer) => drawer.shift?.shift_id === owed.shift_id);
    return listed === undefined ? "" : drawerName(listed);
  };

  // The regions the default package's `shift` screen arranges (`../package/regions.tsx`).
  const regions: Regions = {
    shift_screen: () => <>
  <section
    class="mx-auto max-w-md p-4"
    classList={{
      "tablet:grid tablet:max-w-5xl tablet:grid-cols-2 tablet:items-start tablet:gap-6":
        listShown(),
    }}
  >
    {/* This device's own drawer, and beside it on a tablet every till's (ADR-0167). */}
    <div>
    <PageHeader title={t("shift.title")} />
    <DayClosed />

    <ShiftNotices
      waiting={waiting()}
      noTill={noTill()}
      ownName={ownDrawer()?.name ?? undefined}
      dayEnded={shift()?.dayEnded === true && phase() !== "SHIFT_STATE_CLOSED"}
    />
    <DrawerOwner own approver />

    <Show when={acts.pending() ?? movements.pending()}>
      {(out) => <PendingSettle act={out().act} phase={out().phase} amount="" onLeave={() => navigate("/")} />}
    </Show>
    <RefusalPanel message={acts.refusal() ?? movements.refusal()} onDismiss={() => (acts.dismiss(), movements.dismiss())} />
    <Show when={acts.unread()}>
      <p class="mb-3 text-sm text-ink-muted" role="status" data-outcome="shift-closed-unread">
        {t("shift.closed_unread")}
      </p>
    </Show>
    {/* After a close, its card comes first, above the next opening (UX-14). */}
    <Show when={phase() === "SHIFT_STATE_CLOSED" && !handingOver() && shift()?.variance}>
      {(variance) => (
        <div data-outcome="shift-closed">
          <ClosedCard shift={shift() ?? { shiftId: "", state: "" }} variance={variance()} />
        </div>
      )}
    </Show>

    <Show
      when={
        (phase() === "NONE" || phase() === "SHIFT_STATE_CLOSED") &&
        !handingOver() &&
        can("cash.shift.open") &&
        !noTill()
      }
    >
      <CountField
        id="float"
        label={t("shift.float_label", { currency: storeCurrency() })}
        text={floatText()}
        onText={(text) => { setEmptyAsked(false); typeFloat(text); }}
        count={counted()}
        onCount={(count) => { setEmptyAsked(false); setCounted(count); }}
        step="floatKeypad"
        target={floatMinor() > 0 ? money(storeCurrency(), floatMinor()) : undefined}
      />
      <Show when={emptyAsked()}>
        <p class="mt-3 rounded-token border border-awaiting px-3 py-2 text-ink" role="alert" data-outcome="float-empty">
          {t("shift.float_empty", { target: formatAmount(money(storeCurrency(), floatMinor())) })}
        </p>
      </Show>
      <button
        type="button"
        class="mt-3 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink disabled:opacity-50"
        disabled={floatParsed() === null || ownBusy()}
        data-step="openShift"
        onClick={() => openShift()}
      >
        {t(emptyAsked() ? "shift.open_empty" : "shift.open")}
      </button>
    </Show>

    <Show when={phase() === "SHIFT_STATE_OPEN"}>
      <p class="text-ink-muted" data-outcome="shift-open">
        {t(shift()?.expected ? "shift.open_hint_not_blind" : "shift.open_hint")}
      </p>
      <Show when={cards().length > 1}>
        <div class="mt-3 grid grid-cols-3 gap-2" role="tablist" aria-label={t("shift.cards")} data-outcome="shift-cards">
          <Show when={cards().includes("cash")}><button type="button" role="tab" aria-selected={card() === "cash"} class={cardClass(card() === "cash")} data-step="showCash" onClick={() => showCash()}>{t("shift.card_cash")}</button></Show>
          <Show when={cards().includes("count")}><button type="button" role="tab" aria-selected={card() === "count"} class={cardClass(card() === "count")} data-step="showCount" onClick={() => showCount()}>{t("shift.card_count")}</button></Show>
          <Show when={cards().includes("handover")}><button type="button" role="tab" aria-selected={card() === "handover"} class={cardClass(card() === "handover")} data-step="showHandover" onClick={() => showHandover()}>{t("shift.card_handover")}</button></Show>
        </div>
      </Show>

      {/*
        Cash in and out of the drawer outside a sale (ADR-0165). The amount comes first, so the
        two taps after it are the whole act: which way, and why.
      */}
      <Show when={card() === "cash"}>
      <div class="mt-4 rounded-token border border-line bg-surface p-3">
        <h2 class="font-semibold">{t("shift.cash_title")}</h2>
        <label class="mt-2 block text-sm text-ink-muted" for="movement-amount">
          {t("shift.cash_amount_label", { currency: storeCurrency() })}
        </label>
        <input
          id="movement-amount"
          inputmode="numeric"
          class="mt-1 w-full rounded-token border border-line bg-surface p-3 tabular-nums"
          value={movementAmount()}
          onInput={(event) => setMovementAmount(event.currentTarget.value)}
        />
        {/* At once, with the field (UX-14): the amount is the first thing typed. */}
        <Keypad value={movementAmount()} onChange={setMovementAmount} notes data-step="movementKeypad" />
        <div class="mt-3 grid grid-cols-2 gap-2">
          <button
            type="button"
            class="min-h-touch rounded-token border border-line bg-surface font-semibold disabled:opacity-50"
            classList={{ "border-primary": direction() === "in" }}
            disabled={movementParsed() === null || reasonsFor(PAID_IN).length === 0}
            aria-describedby="why-movement-reasons"
            data-step="askPaidIn"
            onClick={() => askPaidIn()}
          >
            {t("shift.paid_in")}
          </button>
          <button
            type="button"
            class="min-h-touch rounded-token border border-line bg-surface font-semibold disabled:opacity-50"
            classList={{ "border-primary": direction() === "out" }}
            disabled={movementParsed() === null || reasonsFor(PAID_OUT).length === 0}
            aria-describedby="why-movement-reasons"
            data-step="askPaidOut"
            onClick={() => askPaidOut()}
          >
            {t("shift.paid_out")}
          </button>
          <SafeDrop
            busy={ownBusy()}
            dropped={drops()}
            onDrop={(minor, breakdown, reasonCodeId) => {
              const current = shift();
              if (current) movements.drop(current.shiftId, minor, breakdown, reasonCodeId);
            }}
          />
        </div>
        <WhyNoReason action={PAID_OUT} id="why-movement-reasons" />
        <Show when={direction()}>
          {(way) => (
            <>
              <p class="mt-3 text-sm text-ink-muted">
                {t(way() === "in" ? "shift.paid_in_reason" : "shift.paid_out_reason")}
              </p>
              <div class="mt-2 grid grid-cols-2 gap-2">
                <For each={reasonsFor(way() === "in" ? PAID_IN : PAID_OUT)}>
                  {(reason) => (
                    <button
                      type="button"
                      class="min-h-touch rounded-token border border-line bg-surface px-3 text-left disabled:opacity-50"
                      disabled={movementParsed() === null || ownBusy()}
                      data-step="movementReason"
                      onClick={() => movementReason(reason.reason_code_id)}
                    >
                      {reason.display_name}
                    </button>
                  )}
                </For>
              </div>
              <button
                type="button"
                class="mt-3 min-h-touch rounded-token border border-line px-3 text-sm"
                onClick={() => setDirection(null)}
              >
                {t("common.cancel")}
              </button>
            </>
          )}
        </Show>
        <Show when={moved()}>
          {(done) => (
            <p class="mt-3 text-sm" role="status" data-outcome="cash-moved">
              {t(done().key, { amount: formatAmount(done().amount) })}
            </p>
          )}
        </Show>
        <Show when={movementDrawer()}>
          {(outcome) => (
            <p
              class="mt-1 text-sm"
              classList={{
                "text-ink-muted": outcome() !== "DRAWER_UNAVAILABLE",
                "text-danger": outcome() === "DRAWER_UNAVAILABLE",
              }}
              role="status"
              data-outcome="movement-drawer"
            >
              {t(drawerKey(outcome()))}
            </p>
          )}
        </Show>
        <CashTotals paidIn={shift()?.paidIn} paidOut={shift()?.paidOut} dropped={shift()?.dropped} />
      </div>
      </Show>

      <Show when={card() === "count"}>
      <CountField
        id="count"
        label={t("shift.count_label", { currency: storeCurrency() })}
        text={amount()}
        onText={setAmount}
        count={counted()}
        onCount={setCounted}
        step="countKeypad"
      >
        {/* Only where the store's count is not blind: a blind store is sent no expectation. */}
        <Show when={shift()?.expected}>
          {(expected) => (
            <p class="mt-1 text-sm tabular-nums" data-outcome="shift-expected">
              {t("shift.expected_now", { amount: formatAmount(expected()) })}
            </p>
          )}
        </Show>
      </CountField>
      <button
        type="button"
        class="mt-3 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink disabled:opacity-50"
        disabled={parsed() === null || ownBusy()}
        data-step="countShift"
        onClick={() => countShift()}
      >
        {t("shift.enter_count")}
      </button>
      </Show>
    </Show>

    <Show when={phase() === "SHIFT_STATE_COUNTED"}>
      <p class="text-ink-muted" data-outcome="shift-counted">
        {t("shift.counted_hint")}
      </p>
      <OpenTabsWarning />
      <Show when={can("cash.shift.close")}>
      <button
        type="button"
        class="mt-3 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink disabled:opacity-50"
        disabled={ownBusy()}
        data-step="closeShift"
        onClick={() => closeShift()}
      >
        {t("shift.close")}
      </button>
      </Show>
      <Show when={owedHere()}>
        {(owed) => (
          <div class="mt-3 rounded-token border border-line bg-surface p-3" data-outcome="variance-owed">
            <p class="font-semibold">{t("shift.variance_reason")}</p>
            <p class="mt-1 text-sm text-ink-muted tabular-nums">
              {t("shift.drawer_figures", {
                expected: amountOf(owed().expected_amount),
                counted: amountOf(owed().counted_amount),
              })}
            </p>
            <p class="text-danger tabular-nums">
              {t("shift.variance")} {amountOf(owed().variance)}
            </p>
            <div class="mt-2 grid grid-cols-2 gap-2">
              <For each={reasonsFor(CASH_VARIANCE)}>
                {(reason) => (
                  <button
                    type="button"
                    class="min-h-touch rounded-token border border-line bg-surface px-3 text-left disabled:opacity-50"
                    disabled={ownBusy()}
                    data-step="varianceReason"
                    onClick={() => varianceReason(reason.reason_code_id)}
                  >
                    {reason.display_name}
                  </button>
                )}
              </For>
            </div>
            <button
              type="button"
              class="mt-3 min-h-touch rounded-token border border-line px-3 text-sm"
              onClick={() => acts.clearOwed()}
            >
              {t("common.cancel")}
            </button>
          </div>
        )}
      </Show>
    </Show>

    {/* The handover, one flow from the outgoing count to the incoming opening (ADR-0187). */}
    <Show
      when={
        handingOver() ||
        (phase() === "SHIFT_STATE_OPEN" && card() === "handover") ||
        (phase() === "SHIFT_STATE_COUNTED" && can("cash.shift.close") && can("cash.shift.open") && !noTill())
      }
    >
      <Handover />
    </Show>
    <ReprintSlip drawer={drawers().find((entry) => entry.shift?.shift_id === shift()?.shiftId)} />
    <ShiftXButton />

    {/*
      The drawer opened without a sale (ADR-0165 decision 3), in every state of the shift: it moves
      no cash, so it needs no open shift. A manager's code and PIN, then the reason.
    */}
    <div class="mt-6">
      <Show
        when={openingDrawer()}
        fallback={
          <Show when={can("cash.drawer.open_no_sale") && !noTill()}>
          <button
            type="button"
            class="min-h-touch w-full rounded-token border border-line text-sm disabled:opacity-50"
            disabled={reasonsFor(DRAWER_OPEN).length === 0}
            aria-describedby="why-drawer-reasons"
            data-step="askOpenDrawer"
            onClick={() => askOpenDrawer()}
          >
            {t("shift.open_drawer")}
          </button>
          <WhyNoReason action={DRAWER_OPEN} id="why-drawer-reasons" />
          </Show>
        }
      >
        <div class="rounded-token border border-line bg-surface p-3">
          <h2 class="font-semibold">{t("shift.open_drawer_title")}</h2>
          <Show when={drawerAsks()}>
          <p class="mt-1 text-sm text-ink-muted">{t("shift.open_drawer_manager")}</p>
          <ApproverFields
            id="no-sale-approver"
            code={approverCode()}
            pin={approverPin()}
            onCode={setApproverCode}
            onPin={setApproverPin}
            codeLabel={t("shift.approver_code")}
            pinLabel={t("shift.approver_pin")}
          />
          </Show>
          <p class="mt-3 text-sm text-ink-muted">{t("shift.open_drawer_reason")}</p>
          <div class="mt-2 grid grid-cols-2 gap-2">
            <For each={reasonsFor(DRAWER_OPEN)}>
              {(reason) => (
                <button
                  type="button"
                  class="min-h-touch rounded-token border border-line bg-surface px-3 text-left disabled:opacity-50"
                  disabled={!approverReady()}
                  data-step="drawerReason"
                  onClick={() => drawerReason(reason.reason_code_id)}
                >
                  {reason.display_name}
                </button>
              )}
            </For>
          </div>
          <Show when={noSale.sending()}>
            <p class="mt-2 text-sm" role="status" data-outcome="no-sale-pending">{t("shift.opening_drawer")}</p>
          </Show>
          <RefusalPanel message={noSale.refusal()} onDismiss={noSale.dismiss} />
          <button
            type="button"
            class="mt-3 min-h-touch rounded-token border border-line px-3 text-sm"
            onClick={() => closeDrawerPanel()}
          >
            {t("common.cancel")}
          </button>
        </div>
      </Show>
      <Show when={drawer()}>
        {(outcome) => (
          <p
            class="mt-2 text-sm"
            classList={{
              "text-ink-muted": outcome() !== "DRAWER_UNAVAILABLE",
              "text-danger": outcome() === "DRAWER_UNAVAILABLE",
            }}
            role="status"
            data-outcome="drawer-opened"
          >
            {t(drawerKey(outcome()))}
          </p>
        )}
      </Show>
    </div>
    </div>

    <Show when={listShown()}>
      <div class="mt-6 tablet:mt-0" data-outcome="drawers">
        <h2 class="font-semibold">{t("shift.drawers_title")}</h2>
        <p class="mt-1 text-sm text-ink-muted">{t("shift.drawers_hint")}</p>
        <div class="mt-2 grid grid-cols-1 gap-2">
          <For each={drawers()}>
            {(drawer) => (
              <button
                type="button"
                class="min-h-touch rounded-token border border-line bg-surface p-3 text-left"
                classList={{ "border-primary": picked().includes(tillKey(drawer)) }}
                aria-pressed={picked().includes(tillKey(drawer))}
                data-step="pickDrawer"
                onClick={() => pickDrawer(drawer)}
              >
                <span class="flex items-baseline justify-between gap-2">
                  <span class="font-semibold">{drawerName(drawer)}</span>
                  <Show when={drawer.terminal_device_id === ownTill()}>
                    <span class="text-sm text-ink-muted">{t("shift.drawer_this_till")}</span>
                  </Show>
                </span>
                <span class="block text-sm text-ink-muted">{drawerState(drawer)}</span>
                <span class="block text-sm text-ink-muted tabular-nums">
                  {t("shift.drawer_float", {
                    amount: formatAmount(drawer.shift?.opening_float ?? drawer.default_float),
                  })}
                </span>
                {/* Only where the read carries it: never worked out here. */}
                <Show when={drawer.shift?.expected_amount}>
                  {(expected) => (
                    <span class="block text-sm tabular-nums">
                      {t("shift.expected_now", { amount: formatAmount(expected()) })}
                    </span>
                  )}
                </Show>
                <DrawerOwner assignee={drawer.shift?.assigned_employee_id} />
                <Show when={drawer.shift?.day_ended === true}>
                  <span class="mt-1 block text-sm font-semibold text-danger" data-outcome="drawer-day-ended">
                    {t("shift.drawer_day_ended")}
                  </span>
                </Show>
              </button>
            )}
          </For>
        </div>

        <Show when={pickedPhase()}>
          {(picking) => (
            <div class="mt-3 rounded-token border border-line bg-surface p-3">
              <Show when={picking() === "closed" && pickedDrawers().length === 1}>
                <label class="block text-sm text-ink-muted" for="drawer-float">
                  {t("shift.float_label", { currency: storeCurrency() })}
                </label>
                <input
                  id="drawer-float"
                  inputmode="numeric"
                  class="mt-1 w-full rounded-token border border-line bg-surface p-3 tabular-nums"
                  value={listFloatText()}
                  onInput={(event) => typeListFloat(event.currentTarget.value)}
                />
                <Keypad value={listFloatText()} onChange={typeListFloat} />
              </Show>
              <Show when={picking() === "closed" && pickedDrawers().length > 1}>
                <p class="text-sm text-ink-muted">{t("shift.drawers_own_floats")}</p>
              </Show>
              <Show when={picking() === "open"}>
                <label class="block text-sm text-ink-muted" for="drawer-count">
                  {t("shift.count_label", { currency: storeCurrency() })}
                </label>
                <input
                  id="drawer-count"
                  inputmode="numeric"
                  class="mt-1 w-full rounded-token border border-line bg-surface p-3 tabular-nums"
                  value={listAmount()}
                  onInput={(event) => setListAmount(event.currentTarget.value)}
                />
                <Keypad value={listAmount()} onChange={setListAmount} />
              </Show>
              <Show when={picking() === "closed" && othersPicked()}>
                <AssigneeField value={assignee()} onChange={setAssignee} />
              </Show>
              <Show when={listAsks()}>
                <p class="mt-3 text-sm text-ink-muted">{t("shift.other_till_manager")}</p>
                <ApproverFields
                  id="drawer-approver"
                  code={listCode()}
                  pin={listPin()}
                  onCode={setListCode}
                  onPin={setListPin}
                  codeLabel={t("shift.approver_code")}
                  pinLabel={t("shift.approver_pin")}
                />
              </Show>
              <Show when={picking() === "closed"}>
                <button
                  type="button"
                  class="mt-3 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink disabled:opacity-50"
                  disabled={!startReady()}
                  data-step="startDrawers"
                  onClick={() => void startDrawers()}
                >
                  {t("shift.start_drawers", { count: pickedDrawers().length })}
                </button>
              </Show>
              <Show when={picking() === "open"}>
                <button
                  type="button"
                  class="mt-3 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink disabled:opacity-50"
                  disabled={!listReady() || parseAmount(listAmount()) === null}
                  data-step="countDrawer"
                  onClick={() => countDrawer()}
                >
                  {t("shift.enter_count")}
                </button>
              </Show>
              <Show when={picking() !== "closed" && pickedDrawers().length === 1}>
                <ReprintSlip drawer={pickedDrawers()[0]} />
              </Show>
              <Show when={picking() === "counted"}>
                <button
                  type="button"
                  class="mt-3 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink disabled:opacity-50"
                  disabled={!listReady()}
                  data-step="closeDrawers"
                  onClick={() => closeDrawers()}
                >
                  {t("shift.close_drawers", { count: pickedDrawers().length })}
                </button>
              </Show>
              <Show when={picking() === "counted" && owedDrawers().length > 0}>
                <div class="mt-3" data-outcome="drawers-variance-owed">
                  <p class="font-semibold">{t("shift.variance_reason")}</p>
                  <For each={owedDrawers()}>
                    {(owed) => (
                      <div class="mt-3 tabular-nums" data-outcome="drawer-variance-owed">
                        <p class="font-semibold">{owedName(owed)}</p>
                        <p class="text-sm text-ink-muted">
                          {t("shift.drawer_figures", {
                            expected: amountOf(owed.expected_amount),
                            counted: amountOf(owed.counted_amount),
                          })}
                        </p>
                        <p class="text-danger">
                          {t("shift.variance")} {amountOf(owed.variance)}
                        </p>
                        <div class="mt-2 grid grid-cols-2 gap-2">
                          <For each={reasonsFor(CASH_VARIANCE)}>
                            {(reason) => (
                              <button
                                type="button"
                                class="min-h-touch rounded-token border border-line bg-surface px-3 text-left disabled:opacity-50"
                                classList={{
                                  "border-primary":
                                    givenReasons()[owed.shift_id] === reason.reason_code_id,
                                }}
                                aria-pressed={givenReasons()[owed.shift_id] === reason.reason_code_id}
                                disabled={listBusy()}
                                data-step="drawerVarianceReason"
                                onClick={() =>
                                  drawerVarianceReason(owed.shift_id, reason.reason_code_id)
                                }
                              >
                                {reason.display_name}
                              </button>
                            )}
                          </For>
                        </div>
                      </div>
                    )}
                  </For>
                </div>
              </Show>
            </div>
          )}
        </Show>

        <Show when={listAct.pending()}>
          {(out) => <PendingSettle act={out().act} phase={out().phase} amount="" onLeave={() => navigate("/")} />}
        </Show>
        <RefusalPanel message={listAct.refusal()} onDismiss={listAct.dismiss} />
        <Show when={closedUnread()}>
          <p class="mt-3 text-sm text-ink-muted" role="status" data-outcome="drawers-closed-unread">
            {t("shift.closed_unread")}
          </p>
        </Show>
        <Show when={startedDrawers()}>
          {(done) => (
            <div class="mt-3 text-sm" role="status">
              <Show when={done().started.length > 0}>
                <p data-outcome="drawers-started">
                  {t("shift.drawers_started", { names: done().started.join(", ") })}
                </p>
              </Show>
              <Show when={done().missed.length > 0}>
                <p class="text-danger" data-outcome="drawers-not-started">
                  {t("shift.drawers_not_started", { names: done().missed.join(", ") })}
                </p>
              </Show>
              <Show when={done().refusal}>{(refusal) => <p class="text-danger">{refusal()}</p>}</Show>
            </div>
          )}
        </Show>
        <Show when={countedDrawer()}>
          {(name) => (
            <p class="mt-3 text-sm" role="status" data-outcome="drawer-counted">
              {t("shift.drawer_counted_done", { name: name() })}
            </p>
          )}
        </Show>
        <Show when={closedDrawers()}>
          {(done) => (
            <div class="mt-3 rounded-token border border-line bg-surface p-4" data-outcome="drawers-closed">
              <p class="font-semibold">{t("shift.drawers_closed", { count: done().drawers.length })}</p>
              <For each={done().drawers}>
                {(closed) => (
                  <div class="mt-3 tabular-nums" data-outcome="drawer-closed">
                    <p class="font-semibold">{closed.name}</p>
                    <p class="text-ink-muted">
                      {t("shift.drawer_figures", {
                        expected: amountOf(closed.shift.expected_amount),
                        counted: amountOf(closed.shift.counted_amount),
                      })}
                    </p>
                    <p
                      classList={{
                        "text-danger": (closed.shift.variance?.amount_minor ?? 0) !== 0,
                        "text-ok": (closed.shift.variance?.amount_minor ?? 0) === 0,
                      }}
                    >
                      {t("shift.variance")} {amountOf(closed.shift.variance)}
                    </p>
                    <Show when={closed.shift.shift_report_print}>
                      {(outcome) => (
                        <p class="text-sm text-ink-muted" role="status">
                          {t(printOutcomeKey(outcome(), "shift.report_printed"))}
                        </p>
                      )}
                    </Show>
                  </div>
                )}
              </For>
              {/* One slip for them all, where the store's close report combines them. */}
              <Show when={done().slip}>
                {(slip) => (
                  <p class="mt-3 text-sm text-ink-muted" role="status" data-outcome="drawers-slip">
                    {t(printOutcomeKey(slip(), "shift.combined_printed"))}
                  </p>
                )}
              </Show>
            </div>
          )}
        </Show>
      </div>
    </Show>
  </section>
    </>,
  };
  return <RegionsContext.Provider value={regions}><PackageScreen screenId="shift" host={NO_ACTS} /></RegionsContext.Provider>;
}
