import { For, Show, createEffect, createSignal, onCleanup, onMount } from "solid-js";
import { A, useLocation } from "@solidjs/router";

import { api, deviceToken } from "../api/client";
import { customData } from "../state/custom-data";
import { type MessageKey, isAiDrafted, isReviewed, locale, localeName, nextLocale, setLocale, t } from "../i18n";
import { afterPaint } from "../lib/after-paint";
import { can, canAny } from "../state/permissions";
import { signedOut } from "../state/session";
import { tabsEnabled } from "../state/tabs";
import { drawerPerTill, kdsEnabled, loadSync, state, tablesEnabled } from "../state/store";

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
// `needs` is a predicate over the published capabilities, absent where a destination is unconditional.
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
const NAV: { href: string; key: MessageKey; needs?: () => boolean }[] = [
  { href: "/", key: "nav.floor", needs: () => tablesEnabled() && mayUseFloor() },
  {
    href: "/counter",
    key: "nav.counter",
    needs: () => canAny(["sales.line.add", "billing.bill.open", "billing.payment.take"]),
  },
  // A guest order that nobody confirms never reaches the kitchen (ADR-0116), so the queue needs to
  // be one tap from every screen rather than somewhere a server has to remember to look.
  { href: "/guests", key: "nav.confirm", needs: () => can("sales.order.confirm_qr") },
  // A bar's open tabs (ADR-0221), for whoever takes orders where the store keeps tabs.
  { href: "/tabs", key: "nav.tabs", needs: () => tabsEnabled() && can("sales.line.add") },
  { href: "/kds", key: "nav.kitchen", needs: () => kdsEnabled() && can("sales.ticket.bump") },
  { href: "/expo", key: "nav.pass", needs: () => kdsEnabled() && can("sales.ticket.bump") },
  {
    href: "/today",
    key: "nav.today",
    needs: () =>
      canAny(["billing.payment.take", "billing.receipt.reprint", "billing.bill.void_settled", "reports.takings.view"]),
  },
  // A package's custom records (ADR-0194), where the running package declares an object type.
  { href: "/records", key: "nav.records", needs: () => (customData().object_types ?? []).length > 0 },
  {
    href: "/shift",
    key: "nav.shift",
    // For anybody who may do one of the screen's acts and, where the store keeps a drawer per till,
    // for whoever may act on another till's (ADR-0167).
    needs: () =>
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
  { href: "/pair", key: "nav.pair", needs: () => deviceToken() === null },
  // Retiring a lost till (ADR-0091, production-readiness O1). Beside pairing, because it is the same
  // job from the other end: this is where a device stops being admitted.
  { href: "/devices", key: "nav.devices", needs: () => can("admin.device.manage") },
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
// or a notice arriving after the screen was shown left it part hidden.
function keepShownInView(path: () => string): (nav: HTMLElement) => void {
  let held: HTMLElement | undefined;
  // After the new screen is painted: scrolling reads the layout, and inside the tap it made the
  // screen switch's frame lay the page out twice (ADR-0208).
  const scrollShown = () =>
    void afterPaint().then(() =>
      held?.querySelector("a.text-ink")?.scrollIntoView({ block: "nearest", inline: "nearest" }),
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
  };
}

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
  return NAV.filter((item) => item.needs === undefined || item.needs());
}

// The language button: it names the language it switches to, in that language, and beside an
// AI-drafted language while it is shown says so (ADR-0273 decision 1).
function LanguageButton() {
  return (
    <>
      <button
        type="button"
        class="min-h-touch shrink-0 whitespace-nowrap rounded-token border border-line px-3 text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
        aria-label={t("status.language")}
        onClick={() => setLocale(nextLocale(locale()))}
      >
        {localeName(nextLocale(locale()))}
      </button>
      <Show when={isAiDrafted(locale()) && !isReviewed(locale())}>
        <span
          class="shrink-0 whitespace-nowrap rounded-token border border-line px-2 text-xs text-ink-muted"
          title={t("language.ai_draft")}
          data-testid="ai-draft-label"
        >
          {t("language.ai_draft_short")}
        </span>
      </Show>
    </>
  );
}

export function StatusBar() {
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
  // are. The language and theme stay: the first person to sign in may want them.
  const location = useLocation();
  const beforeSignIn = () => BEFORE_SIGN_IN.has(location.pathname);

  // Whether the phone's folded menu is open. Irrelevant from a tablet up, where nothing folds.
  const [menuOpen, setMenuOpen] = createSignal(false);

  const initial = document.documentElement.dataset["theme"] ?? "system";
  const [theme, setTheme] = createSignal(initial);
  const cycleTheme = () => {
    const next = theme() === "dark" ? "light" : "dark";
    document.documentElement.dataset["theme"] = next;
    setTheme(next);
  };

  // End the shift on this device: sign out and return to the sign-in screen (S0b, ADR-0084). The
  // device stays paired, so the next person only signs in, and holds nothing until they have.
  const signOut = async () => {
    await api.signOut();
    await signedOut();
    window.location.replace("/signin");
  };

  return (
    <header class="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-line bg-surface px-4 py-2 text-sm terminal:flex-nowrap">
      <A
        href="/"
        class="inline-flex min-h-touch min-w-touch shrink-0 items-center whitespace-nowrap rounded-token font-semibold no-underline text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
      >
        {t("app.brand")}
      </A>
      <span class="inline-flex shrink-0 items-center gap-2 whitespace-nowrap text-ink-muted" data-link={state.link}>
        <span class={`inline-block h-2.5 w-2.5 rounded-full ${linkColour()}`} aria-hidden="true" />
        {t(linkKey())}
      </span>
      <Show when={cloudNotice()}>
        {(notice) => (
          <span
            class="inline-flex shrink-0 items-center gap-2 whitespace-nowrap"
            classList={{
              "text-ink-muted": notice().tone === "muted",
              "text-awaiting": notice().tone === "warn",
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
        On a phone the destinations and the three settings fold behind one button (F7): wrapped
        in full they took four rows — about a third of a 390px screen — on every page, above the
        work. From a tablet up they sit in the bar as before; `tablet:flex` beats the phone's
        `hidden` because a variant is ordered after the base utility.
      */}
      <button
        type="button"
        class="ms-auto min-h-touch rounded-token border border-line px-3 text-ink tablet:hidden focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
        aria-expanded={menuOpen()}
        aria-controls="status-menu"
        onClick={() => setMenuOpen(!menuOpen())}
      >
        {t(menuOpen() ? "nav.menu_close" : "nav.menu")}
      </button>
      <div
        id="status-menu"
        class="w-full flex-col items-stretch gap-1 tablet:flex tablet:w-auto tablet:flex-1 tablet:flex-row tablet:flex-wrap tablet:items-center tablet:gap-x-3 terminal:min-w-0 terminal:flex-nowrap terminal:gap-x-2"
        classList={{ hidden: !menuOpen(), flex: menuOpen() }}
      >
        <Show when={!beforeSignIn()}>
        <nav ref={keepShownInView(() => location.pathname)}
          aria-label={t("nav.menu")}
          class="flex flex-col gap-1 overflow-x-auto text-ink-muted tablet:flex-row tablet:flex-wrap tablet:items-center terminal:min-w-0 terminal:flex-1 terminal:flex-nowrap"
        >
          <For each={navDestinations()}>
            {(item) => (
              <A
                href={item.href}
                class="inline-flex min-h-touch shrink-0 items-center whitespace-nowrap rounded-token px-2 no-underline hover:text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
                activeClass="text-ink"
                onClick={() => setMenuOpen(false)}
                end
              >
                {t(item.key)}
              </A>
            )}
          </For>
        </nav>
        </Show>
        <LanguageButton />
        <button
          type="button"
          class="min-h-touch shrink-0 whitespace-nowrap rounded-token border border-line px-3 text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
          aria-label={theme() === "dark" ? t("status.theme_light") : t("status.theme_dark")}
          onClick={cycleTheme}
        >
          {theme() === "dark" ? t("status.theme_light") : t("status.theme_dark")}
        </button>
        <Show when={!beforeSignIn()}>
          <button
            type="button"
            class="min-h-touch shrink-0 whitespace-nowrap rounded-token border border-line px-3 text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
            onClick={() => void signOut()}
          >
            {t("nav.signout")}
          </button>
        </Show>
      </div>
    </header>
  );
}
