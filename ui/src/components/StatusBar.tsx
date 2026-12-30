import { Show, createEffect, createSignal, onCleanup, onMount } from "solid-js";
import { A, useLocation } from "@solidjs/router";

import { api, deviceToken } from "../api/client";
import { customData } from "../state/custom-data";
import { type MessageKey, t } from "../i18n";
import { afterPaint } from "../lib/after-paint";
import { moreCue } from "../lib/more-cue";
import { can, canAny } from "../state/permissions";
import { signedOut } from "../state/session";
import { tabsEnabled } from "../state/tabs";
import { drawerPerTill, kdsEnabled, loadSync, state, tablesEnabled } from "../state/store";
import { DeviceMenuButton, DeviceMenuPanel } from "./DeviceMenu";
import { Nav, allowedDestinations } from "../kit/Nav";
import { Notice } from "../kit/Notice";

// The screens a device sees before anyone is signed in on it.
const BEFORE_SIGN_IN: ReadonlySet<string> = new Set(["/pair", "/signin", "/setup"]);

// What the bar says about the cash shift, per state (the wire tokens are the edge's `SHIFT_STATE_*`).
const SHIFT_STATE_LABELS: Readonly<Record<string, MessageKey>> = {
  SHIFT_STATE_OPEN: "status.shift_open",
  SHIFT_STATE_COUNTED: "status.shift_counted",
  SHIFT_STATE_CLOSED: "status.shift_closed",
};

// How often the bar asks the edge about the cloud (ADR-0137). The edge caches the depth for five
// seconds, so a floor of tablets polling at this rate costs it one count per window between them.
const SYNC_POLL_MS = 15_000;

// What the bar says about the cloud, or null when there is nothing worth a word: a connected store
// with a shallow outbox, or an edge that has not answered yet. "Offline" only when the drain has
// actually failed to reach the cloud — a demo with no cloud at all is not offline, it is unconnected,
// and it says so only once its backlog is deep enough to matter.
function cloudNotice(): { key: MessageKey; tone: "muted" | "warn" | "danger" } | null {
  const sync = state.sync;
  if (sync === null) {
    return null;
  }
  switch (sync.outbox_level) {
    case "OUTBOX_LEVEL_HIGH":
    case "OUTBOX_LEVEL_BEYOND":
      return { key: "status.outbox_high", tone: "danger" };
    case "OUTBOX_LEVEL_ELEVATED":
      return { key: "status.outbox_elevated", tone: "warn" };
    default:
      return sync.cloud_link === "CLOUD_LINK_OFFLINE"
        ? { key: "status.cloud_offline", tone: "muted" }
        : null;
  }
}

// What waits to be sent, in bills, not events (ADR-0264): a sale is a dozen events and one bill.
// An edge older than the count sends none, and the bar says only that something is being sent.
function waitingText(): string {
  const bills = state.sync?.outbox_bills ?? 0;
  return bills > 0 ? t("status.bills_waiting", { count: bills }) : t("status.sending");
}

// Every destination, and what the store has to do for it to be one.
//
// `allowed` is a predicate over the published capabilities, absent where a destination is
// unconditional; the kit's `Nav` draws only the destinations whose predicate holds.
// A counter cafe has no floor and no kitchen board; offering either is the failure `tips_enabled` was
// published to stop — an action the store cannot honour, presented as though it could.
//
// It also asks what the signed-in person may do (ADR-0158 decision 6): a screen whose every act they
// lack is not a destination for them. Each entry names the catalogue permissions its screen's acts
// need, never a role or a preset, because HQ renames and edits every preset (ADR-0266). The floor
// is for whoever takes orders or payments at a table, and Today for whoever takes payments or reads
// the day's bills, so a cook's bar is the kitchen and the pass (ux-store #1). Pairing stays a
// device's own errand. An act held only with approval still offers its screen, which asks for the
// approver there (`can`).
//
// The floor link is dropped rather than relabelled on a counter store, because `/` is still home
// there: it draws the counter list instead (see `App.tsx`), and a link to the page you are on is not
// navigation. `nav.counter` below is the one that names it.
const NAV: { href: string; key: MessageKey; allowed?: () => boolean }[] = [
  { href: "/", key: "nav.floor", allowed: () => tablesEnabled() && mayUseFloor() },
  {
    href: "/counter",
    key: "nav.counter",
    allowed: () => canAny(["sales.line.add", "billing.bill.open", "billing.payment.take"]),
  },
  // A guest order that nobody confirms never reaches the kitchen (ADR-0116), so the queue needs to
  // be one tap from every screen rather than somewhere a server has to remember to look.
  { href: "/guests", key: "nav.confirm", allowed: () => can("sales.order.confirm_qr") },
  // A bar's open tabs (ADR-0221), for whoever takes orders where the store keeps tabs.
  { href: "/tabs", key: "nav.tabs", allowed: () => tabsEnabled() && can("sales.line.add") },
  { href: "/kds", key: "nav.kitchen", allowed: () => kdsEnabled() && can("sales.ticket.bump") },
  { href: "/expo", key: "nav.pass", allowed: () => kdsEnabled() && can("sales.ticket.bump") },
  {
    href: "/today",
    key: "nav.today",
    allowed: () =>
      canAny(["billing.payment.take", "billing.receipt.reprint", "billing.bill.void_settled", "reports.takings.view"]),
  },
  // A package's custom records (ADR-0194), where the running package declares an object type.
  { href: "/records", key: "nav.records", allowed: () => (customData().object_types ?? []).length > 0 },
  {
    href: "/shift",
    key: "nav.shift",
    // For anybody who may do one of the screen's acts and, where the store keeps a drawer per till,
    // for whoever may act on another till's (ADR-0167).
    allowed: () =>
      canAny([
        "cash.shift.open",
        "cash.shift.close",
        "cash.movement.record",
        "cash.drawer.open_no_sale",
      ]) ||
      (drawerPerTill() && can("cash.shift.manage_other_till")),
  },
  // Pairing is done once per device (ux-store #20): a paired device that showed it on every screen
  // invited a cashier to start it again. A device that is not paired still reaches it from sign-in.
  { href: "/pair", key: "nav.pair", allowed: () => deviceToken() === null },
  // Retiring a lost till (ADR-0091, production-readiness O1). Beside pairing, because it is the same
  // job from the other end: this is where a device stops being admitted.
  { href: "/devices", key: "nav.devices", allowed: () => can("admin.device.manage") },
];

// The persistent status bar. It names the store link (to the edge on the LAN), the cloud when there is
// something to say about it — "Offline — selling normally" and how many events are waiting, amber
// and then red as the backlog deepens, never a block (ADR-0137) — the open shift, the language, and
// a theme toggle. Nothing here ever moves between states; only its text and colour change.
//
// # Why every control here is `min-h-touch`
//
// `docs/ui-ux.md` §1 principle 2 asks for 48 px, and this bar was the one place in the till that
// ignored it: the ten destinations were bare text in a `flex` that could not wrap, so each was a
// 20 px-high target and together they were 488 px wide — which is what made **every route** scroll
// sideways on a phone, against `app.css`'s own promise not to. The bar wraps now and each
// destination is padded to the token, which costs vertical room on a phone and is the correct
// trade: a target a finger cannot hit during service is not navigation.
// On a till (terminal, 1024px up) the bar is one row (UX-13): it wrapped to two or three rows,
// pushing the work down on every screen. What does not fit of the destinations scrolls sideways,
// as the kitchen board's station tabs do, and the screen being shown is scrolled into view. Answers
// the ref for the destinations' `nav`.
//
// The bar's other items (the link and cloud notices, the shift) change width as their reads come
// in, which narrows or widens the destinations; the shown one is scrolled into view again then too,
// or a notice arriving after the screen was shown left it part hidden. The edge with destinations
// past it fades (`../lib/more-cue.ts`), and the fade is the row's scroll padding, so the shown one
// lands clear of it.
function keepShownInView(path: () => string): (nav: HTMLElement) => void {
  let held: HTMLElement | undefined;
  // After the new screen is painted: scrolling reads the layout, and inside the tap it made the
  // screen switch's frame lay the page out twice (ADR-0208).
  const scrollShown = () =>
    void afterPaint().then(() =>
      held?.querySelector('a[aria-current="page"]')?.scrollIntoView({ block: "nearest", inline: "nearest" }),
    );
  createEffect(() => {
    void path();
    scrollShown();
  });
  const resized = typeof ResizeObserver === "function" ? new ResizeObserver(scrollShown) : undefined;
  onCleanup(() => resized?.disconnect());
  return (nav) => {
    held = nav;
    resized?.observe(nav);
    moreCue(nav);
  };
}

/** `label` with how many guest orders wait for staff, for somebody who may answer them (ADR-0116). */
function counted(label: string): string {
  const waiting = can("sales.order.confirm_qr") ? (state.sync?.guest_orders_waiting ?? 0) : 0;
  return waiting === 0 ? label : `${label} (${waiting})`;
}

const navLabel = (item: { href: string; key: MessageKey }) =>
  item.href === "/guests" ? counted(t(item.key)) : t(item.key);

/** Whether the signed-in person takes orders or payments at a table: the floor's acts. */
export function mayUseFloor(): boolean {
  return canAny(["sales.table.manage", "sales.line.add", "billing.payment.take"]);
}

/**
 * Where a sign-in that would land on `/` lands instead. `/` is the floor on a store with tables, so a
 * person who may do nothing there lands on their first destination: the kitchen, for a cook. On a
 * store without tables `/` is the counter list, and stays home.
 */
export function landingFor(route: string): string {
  if (route !== "/" || !tablesEnabled() || mayUseFloor()) {
    return route;
  }
  return navDestinations()[0]?.href ?? "/";
}

/** The destinations this device and its signed-in person are offered, in the bar's order. */
export function navDestinations(): readonly { href: string; key: MessageKey }[] {
  return allowedDestinations(NAV);
}

/**
 * The link to the store's edge: a dot and its words. On a phone the bar is one row while all is well
 * (it took two, on every screen), so there a link that is up is its dot, named to a screen reader,
 * and one that is not says so in words.
 */
function LinkState() {
  const linkKey = (): MessageKey => {
    switch (state.link) {
      case "open":
        return "status.connected";
      case "connecting":
        return "status.connecting";
      default:
        return "status.reconnecting";
    }
  };
  const linkColour = () => (state.link === "open" ? "bg-ok" : "bg-awaiting");
  return (
    <span class="inline-flex shrink-0 items-center gap-2 whitespace-nowrap text-ink-muted" data-link={state.link}>
      <span class={`inline-block h-2.5 w-2.5 rounded-full ${linkColour()}`} aria-hidden="true" />
      <span classList={{ "sr-only tablet:not-sr-only": state.link === "open" }}>{t(linkKey())}</span>
    </span>
  );
}

/**
 * Ends the shift on this device: signs out and returns to the sign-in screen (S0b, ADR-0084). The
 * device stays paired, so the next person only signs in, and holds nothing until they have. A sign-out
 * the store server did not make is said: whoever walks away then would leave the till signed in.
 */
function SignOut(props: { readonly onStillIn: (stillIn: boolean) => void }) {
  const signOut = async () => {
    props.onStillIn(false);
    try {
      await api.signOut();
    } catch {
      props.onStillIn(true);
      return;
    }
    await signedOut();
    window.location.replace("/signin");
  };
  return (
    <button
      type="button"
      class="min-h-touch shrink-0 whitespace-nowrap rounded-token border border-line px-3 text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus"
      onClick={() => void signOut()}
    >
      {t("nav.signout")}
    </button>
  );
}

export function StatusBar() {
  // Poll the cloud link while this device is paired. A paired device that nobody has signed in to
  // yet is refused the read, which costs nothing and leaves the bar as it was.
  onMount(() => {
    const poll = () => {
      if (deviceToken() !== null) {
        void loadSync();
      }
    };
    poll();
    const timer = setInterval(poll, SYNC_POLL_MS);
    onCleanup(() => clearInterval(timer));
  });

  // Whether nobody is signed in yet: pairing, signing in, activating the store. The destinations and
  // "Sign out" are hidden there, because every one of them only bounced back to sign-in, and a
  // till that offers the kitchen before anyone has signed in looks like it has forgotten who you
  // are. The device menu (language and theme) stays: the first person to sign in may want it.
  const location = useLocation();
  const beforeSignIn = () => BEFORE_SIGN_IN.has(location.pathname);

  // Whether the phone's folded menu is open. Irrelevant from a tablet up, where nothing folds.
  const [menuOpen, setMenuOpen] = createSignal(false);

  const [stillIn, setStillIn] = createSignal(false);

  return (
    <>
      <header class="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-line bg-surface px-4 py-2 text-sm terminal:flex-nowrap">
        <A
          href="/"
          class="inline-flex min-h-touch min-w-touch shrink-0 items-center whitespace-nowrap rounded-token font-semibold no-underline text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus"
        >
          {t("app.brand")}
        </A>
        <LinkState />
        <Show when={cloudNotice()}>
          {(notice) => (
            <span
              class="order-last inline-flex w-full shrink-0 items-center gap-2 whitespace-nowrap tablet:order-none tablet:w-auto"
              classList={{
                "text-ink-muted": notice().tone === "muted",
                "text-warning-ink": notice().tone === "warn",
                "text-danger font-semibold": notice().tone === "danger",
              }}
              role="status"
              data-outcome="cloud-notice"
            >
              <span
                class="inline-block h-2.5 w-2.5 rounded-full"
                classList={{
                  "bg-awaiting": notice().tone !== "danger",
                  "bg-danger": notice().tone === "danger",
                }}
                aria-hidden="true"
              />
              {t(notice().key)}
              <Show when={(state.sync?.outbox_depth ?? 0) > 0}>
                <span class="tabular-nums" data-outcome="cloud-waiting">
                  {"· "}
                  {waitingText()}
                </span>
              </Show>
            </span>
          )}
        </Show>
        <Show
          when={state.shift}
          fallback={<span class="shrink-0 whitespace-nowrap text-ink-muted">{t("status.no_shift")}</span>}
        >
          {(shift) => (
            <span class="shrink-0 whitespace-nowrap text-ink-muted">
              {/* A sentence per state, not the wire token spliced into one: "Ca open" is what a
                  Vietnamese till read when the state was lower-cased into a translated template. */}
              {t(SHIFT_STATE_LABELS[shift().state] ?? "status.shift_open")}
            </span>
          )}
        </Show>
        {/*
          On a phone the destinations and sign-out fold behind one button (F7): wrapped in full
          they took four rows — about a third of a 390px screen — on every page, above the work.
          From a tablet up they sit in the bar as before; `tablet:flex` beats the phone's `hidden`
          because a variant is ordered after the base utility. The fold opens under the device
          menu's button (`order-last`), which stays in the bar on every class. The language and the
          theme are in the device menu (`DeviceMenu.tsx`), not here.
        */}
        <button
          type="button"
          class="ms-auto min-h-touch rounded-token border border-line px-3 text-ink tablet:hidden focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus"
          aria-expanded={menuOpen()}
          aria-controls="status-menu"
          onClick={() => setMenuOpen(!menuOpen())}
        >
          {menuOpen() ? t("nav.menu_close") : counted(t("nav.menu"))}
        </button>
        <div
          id="status-menu"
          class="order-last w-full flex-col items-stretch gap-1 tablet:order-none tablet:flex tablet:w-auto tablet:flex-1 tablet:flex-row tablet:flex-wrap tablet:items-center tablet:gap-x-3 terminal:min-w-0 terminal:flex-nowrap terminal:gap-x-2"
          classList={{ hidden: !menuOpen(), flex: menuOpen() }}
        >
          <Show when={!beforeSignIn()}>
            <Nav
              ref={keepShownInView(() => location.pathname)}
              label={t("nav.menu")}
              items={NAV.map((item) => ({ href: item.href, label: navLabel(item), allowed: item.allowed }))}
              onNavigate={() => setMenuOpen(false)}
              class="terminal:flex-1"
            />
          </Show>
          <Show when={!beforeSignIn()}>
            <SignOut onStillIn={setStillIn} />
          </Show>
        </div>
        <DeviceMenuButton />
      </header>
      <Notice message={stillIn() ? t("nav.signout_failed") : null} class="mx-4 my-2" data-outcome="sign-out-failed" />
      <DeviceMenuPanel />
    </>
  );
}
