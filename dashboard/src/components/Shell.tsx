// The frame every authenticated screen sits in (ADR-0060, Track F1): a top bar with the working
// tenant/store and the account menu; a grouped, scope-aware left nav; a breadcrumb strip; and a
// version footer. The locale switch and sign-out live in the account menu (Stage 6) — see
// `AccountMenu.tsx` for why they were folded in rather than standing beside it. The context inputs persist per browser (state/session.ts) and are a
// convenience, not an authorisation — the server's session cookie is what gates every call.

import {
  type Accessor,
  createEffect,
  createMemo,
  createSignal,
  For,
  lazy,
  onMount,
  type ParentProps,
  Show,
} from "solid-js";
import { A, useLocation, useNavigate } from "@solidjs/router";

import { api } from "../api/client";
import type { AdminRole } from "../api/types";
import { t } from "../i18n";
import {
  groupOpen,
  holdsCurrent,
  loadOpened,
  loadTechnical,
  type Opened,
  rememberOpened,
  rememberTechnical,
} from "../lib/nav-groups";
import { focusPage, useFocusOnPageChange, usePageName } from "../lib/page-place";
import { contextReady, type Scope } from "../lib/scoped";
import { APP_VERSION } from "../lib/version";
import { rememberCurrencies } from "../state/money";
import {
  actingAdmin,
  setActingAdmin,
  setAuthed,
  storeId,
  storeName,
  tenantId,
  tenantName,
} from "../state/session";
import {
  NAV_GROUPS,
  navScreenOf,
  type ScreenId,
  screensOpenedFrom,
  screenAtPath,
  screenHref,
  screenIdAtPath,
  screenPathOf,
  specOf,
} from "../state/screens";
import { AccountMenu } from "./AccountMenu";
import { CommandPalette, openPalette } from "./CommandPalette";
import { Icon } from "./icons";
import { ContextPicker } from "./ContextPicker";
import { RouteBoundary } from "./RouteBoundary";
import { NotificationBell, ToastHost } from "./Toast";

// A nav entry. `scope` (when set) tags the working context the screen needs, so the nav shows at a
// glance whether it is ready to open; a console-level screen omits it (no context, always openable).
// `roles` (when set) limits the entry to those admin roles — the server enforces the same gate, so
// this only hides what a role cannot use (ADR-0067).
// The nav's entries, their labels and their scopes all come from `state/screens`, which the router
// reads too — see that module for why these were merged. What stays here is only how they are
// *rendered*: the grouping headings, the role gate, and the context dot.

// Whether the signed-in admin's role clears a nav entry's role gate. An entry with no `roles` is open
// to all; a role-gated entry stays hidden until whoami loads (a brief, safe absence rather than a
// flash of an area the role cannot use).
function navItemVisible(id: ScreenId): boolean {
  const roles = specOf(id).roles;
  if (!roles) {
    return true;
  }
  const role = actingAdmin()?.role;
  return role !== undefined && (roles as readonly AdminRole[]).includes(role);
}

// Which piece of context a nav entry is waiting on.
//
// Called only for an entry whose context is *not* ready, which is the change. The marker used to be
// drawn for every scoped entry and filled with `bg-accent` — the brand colour, which in this palette
// is red — when the context *was* ready, leaving it hollow and all but invisible when the screen was
// blocked. So a nav full of red meant everything was fine, the entries an operator could not use
// looked like ordinary entries, and the one label a screen reader announced twenty times was
// "Context ready". Every dashboard convention reads a coloured dot as a thing needing attention.
//
// Now a ready entry carries no marker at all — that is the unremarkable state, and marking it is
// noise — and a blocked one is muted and says what it needs. `nav.scopeReady` went with the
// inversion: a label nobody needs on twenty entries.
// The pending-changes bar (ADR-0262) uses the kit's drawer, so it loads on demand: a static import
// here would pull the whole kit into the first paint (`tests/shell-bundle.test.ts`).
const LeaveGuard = lazy(() => import("./LeaveGuard").then((module) => ({ default: module.LeaveGuard })));
const PendingBar = lazy(() => import("./PendingBar").then((module) => ({ default: module.PendingBar })));

type NavGroup = (typeof NAV_GROUPS)[number];

// The HQ groups, the technical ones under the collapsed Kỹ thuật heading, and the account's own.
const plainGroups = NAV_GROUPS.filter((group) => !group.technical && group.key !== "nav.group.account");
const technicalGroups = NAV_GROUPS.filter((group) => group.technical);
const accountGroups = NAV_GROUPS.filter((group) => group.key === "nav.group.account");
const technicalScreens = technicalGroups.flatMap((group) => group.items);

function scopeHint(scope: Scope): string {
  return scope === "store" ? t("nav.scopeNeedsStore") : t("nav.scopeNeedsTenant");
}

type NavGroupProps = {
  group: NavGroup;
  opened: Accessor<Opened | undefined>;
  setOpened: (opened: Opened) => void;
  navScreen: Accessor<ScreenId | undefined>;
  openScreen: Accessor<ScreenId | undefined>;
};

// One nav group: its heading, which is the accordion's toggle, and its entries.
function NavGroupView(props: NavGroupProps) {
  const group = props.group;
  const items = createMemo(() => group.items.filter(navItemVisible));
  const open = () =>
    groupOpen({
      key: group.key,
      items: group.items,
      opened: props.opened(),
      current: props.navScreen(),
    });
  // A closed group holding the open screen says so, because the entry that would
  // have said it is `hidden`. Without this the accordion can put you somewhere the
  // nav does not admit to — the one way collapsing groups can lose an operator.
  const holdsIt = () => !open() && holdsCurrent(group.items, props.navScreen());
  return (
    <Show when={items().length > 0}>
      <div>
        {/* The heading is the toggle, and its accessible name is the group's own name:
            `aria-expanded` carries the state, so a second label saying "collapse"
            would be the state announced twice and wrong half the time.

            Open and closed are told apart three ways at once — the ink goes from
            muted to full, the weight from medium to semibold, and the marker turns —
            because one of the three was all the old heading had and it was the
            smallest one. `md:min-h-8` is the density: 48px is the touch minimum and
            it stays below `md`, where a heading is tapped; with a mouse a 32px row
            is the difference between eight headings that fit and eight that scroll. */}
        <button
          type="button"
          aria-expanded={open()}
          aria-controls={`nav-group-${group.key}`}
          onClick={() => props.setOpened(rememberOpened(open() ? null : group.key))}
          class={`flex min-h-touch w-full items-center justify-between gap-2 rounded-token px-3 text-xs uppercase tracking-wide transition-colors hover:bg-canvas md:min-h-8 ${
            open() ? "font-semibold text-ink" : "font-medium text-ink-muted"
          }`}
        >
          <span class="flex items-center gap-2">
            {t(group.key)}
            <Show when={holdsIt()}>
              <span
                aria-label={t("nav.groupHoldsCurrent")}
                title={t("nav.groupHoldsCurrent")}
                class="h-1.5 w-1.5 shrink-0 rounded-full bg-selected-ink"
              />
            </Show>
          </span>
          {/* One glyph turned rather than two glyphs swapped: the turn is the same
              information and it shows the two states are one control. The house
              reduced-motion rule in `app.css` flattens the transition to nothing,
              so the rotation still lands — it just does not travel. */}
          <span
            aria-hidden="true"
            class={`shrink-0 transition-transform ${open() ? "rotate-90" : ""}`}
          >
            ▸
          </span>
        </button>
        <ul
          id={`nav-group-${group.key}`}
          class="flex flex-col gap-0.5"
          hidden={!open()}
        >
          <For each={items()}>
            {(id) => {
              const scope = () => specOf(id).scope;
              const blocked = () => {
                const need = scope();
                return need !== undefined && !contextReady(need);
              };
              // Read from the same table the router reads, rather than from the
              // link's own `activeClass`: that matches on a path *prefix*, so the
              // wizard at `/stores/new` used to light Stores up as well. `aria-current`
              // is said from it too: `<A>` marks only a link whose query is the address's,
              // and a screen keeps its filters and its open group there.
              const here = () => props.openScreen() === id;
              return (
                <li>
                  <A
                    // The step gate's handle on a nav click: `scripts/step-budget.mjs`
                    // requires this attribute to exist, and `tests/replay.spec.mjs`
                    // clicks the entry by it. Keyed by screen id rather than by label,
                    // because the label is translated and the id is what a declared
                    // `{ nav: … }` step names.
                    data-nav={id}
                    // The link carries the working context, so copying it out of the
                    // address bar gives somebody else the same screen on the same
                    // tenant.
                    href={screenHref(id, tenantId(), storeId())}
                    end={specOf(id).path === "/"}
                    aria-current={here() ? "page" : undefined}
                    // One class per state rather than a base plus an `activeClass`:
                    // the two would set the same properties under different
                    // variants, and which of `hover:bg-canvas` and an active
                    // `bg-selected` wins is decided by their order in the generated
                    // stylesheet — which a class list cannot state. The row you are
                    // on is an accent tint, not the `surface-raised` that every
                    // hovered row also wore.
                    class={`flex min-h-touch items-center justify-between gap-2 rounded-token px-3 py-2 text-base transition-colors md:min-h-0 md:py-1.5 ${
                      here()
                        ? "bg-selected font-semibold text-selected-ink"
                        : `hover:bg-canvas ${blocked() ? "text-ink-muted" : "text-ink"}`
                    }`}
                  >
                    <span class="flex items-center gap-2">
                      <Icon name={specOf(id).icon} />
                      {t(specOf(id).key)}
                    </span>
                    {/* Only a screen that cannot be opened yet is marked. A screen
                        that is ready is the unremarkable case and carries nothing. */}
                    <Show when={blocked() ? scope() : undefined}>
                      {(need) => (
                        <span
                          aria-label={scopeHint(need())}
                          title={scopeHint(need())}
                          class="h-2 w-2 shrink-0 rounded-full border border-ink-muted bg-transparent"
                        />
                      )}
                    </Show>
                  </A>
                </li>
              );
            }}
          </For>
        </ul>
      </div>
    </Show>
  );
}

/** "Cũng ở đây": the screens the nav does not list (`OPENED_FROM`), under the one they open from. */
function OpenedFromStrip(props: {
  navScreen: Accessor<ScreenId | undefined>;
  openScreen: Accessor<ScreenId | undefined>;
}) {
  // The other screens opened from this one's nav entry, which the nav does not list
  // (`OPENED_FROM`). The open screen is left out: the breadcrumb already names it.
  const openedHere = createMemo(() =>
    screensOpenedFrom(props.navScreen()).filter((id) => id !== props.openScreen() && navItemVisible(id)),
  );  return (
    <Show when={openedHere().length > 0}>
      <nav
        aria-label={t("nav.openedFrom")}
        class="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-line px-4 py-1.5 text-sm md:px-6"
      >
        <span class="text-ink-muted">{t("nav.openedFrom")}</span>
        <For each={openedHere()}>
          {(id) => (
            <A
              data-nav={id}
              href={screenHref(id, tenantId(), storeId())}
              class="inline-flex min-h-touch items-center gap-1.5 rounded-token px-2 text-accent underline md:min-h-0"
            >
              <Icon name={specOf(id).icon} />
              {t(specOf(id).key)}
            </A>
          )}
        </For>
      </nav>
    </Show>
  );
}

/** The search button's face: named for what it does, with its shortcut for the eye only. */
function PaletteLabel() {
  return (
    <>
      <Icon name="search" class="h-5 w-5 shrink-0" />
      <span class="sr-only">{t("palette.open")}</span>
      <kbd aria-hidden="true" class="hidden rounded border border-line px-1 text-xs text-ink-muted sm:inline-block">
        {t("palette.shortcut")}
      </kbd>
    </>
  );
}

/** What the tab calls a screen: its name, then the store a store's screen is about, else the chain. */
function pageParts(id: ScreenId | undefined): string[] {
  const spec = id && specOf(id);
  if (!spec) {
    return [];
  }
  const place = !spec.tenantScoped ? "" : (spec.scope === "store" && storeName()) || tenantName();
  return [t(spec.key), place];
}

/** The first stop of the Tab key: past the header and the sidebar, to the page. Seen only while it has the focus. */
function SkipLink(props: { page: () => HTMLElement | undefined }) {
  return (
    <a
      href="#console-page"
      onClick={(event) => {
        event.preventDefault();
        const page = props.page();
        if (page) focusPage(page);
      }}
      class="sr-only focus:not-sr-only focus:absolute focus:start-4 focus:top-3 focus:z-(--z-bar) focus:rounded-token focus:bg-surface-raised focus:px-4 focus:py-3 focus:text-sm focus:font-medium focus:text-ink focus:shadow-overlay"
    >
      {t("shell.skipToPage")}
    </a>
  );
}

/** Which build of the console this is, for a bug report. */
function VersionFooter() {
  return (
    <footer class="shrink-0 border-t border-line px-4 py-2 text-xs text-ink-muted md:px-6">
      <span>{t("app.title")}</span>
      <span aria-hidden="true"> · </span>
      <span>{t("shell.version", { version: APP_VERSION })}</span>
    </footer>
  );
}

export function Shell(props: ParentProps) {
  const navigate = useNavigate();
  const location = useLocation();

  // The nav under `md`. A disclosure rather than a modal overlay: it stays in the document flow and
  // pushes the page down, so there is no focus trap to get wrong and no scroll to lock. Navigating
  // closes it — an operator who has picked a screen is done with the menu — and so does Escape.
  const [navOpen, setNavOpen] = createSignal(false);
  createEffect(() => {
    // Read the path so this re-runs on every navigation, including one from the command palette.
    void location.pathname;
    setNavOpen(false);
  });

  // Which group the operator opened, `null` if they closed the one that was open, and `undefined`
  // if they have never said — which is when the containment rule in `lib/nav-groups.ts` answers.
  const [opened, setOpened] = createSignal<Opened | undefined>(loadOpened());
  // The screen the operator is standing on, by id. Matched on the path alone, so it is exact: the
  // wizard at `/stores/new` is `newStore` and not a second, dimmer version of `stores`.
  const openScreen = () => screenIdAtPath(screenPathOf(location.pathname));
  // The screen whose nav entry stands for the open one: a screen opened from another (the wizard
  // from Stores, the till layout from the menu) is not listed, so its parent is where the operator is.
  const navScreen = () => navScreenOf(openScreen());
  let page: HTMLElement | undefined;
  usePageName(() => pageParts(openScreen()));
  useFocusOnPageChange(openScreen, () => page);

  // Whether the Kỹ thuật heading is open: the operator's answer when they gave one, else whether it
  // holds the screen they are on, by the same containment rule the groups follow.
  const [technical, setTechnical] = createSignal<boolean | undefined>(loadTechnical());
  const navProps = { opened, setOpened, navScreen, openScreen };
  const technicalOpen = () => technical() ?? holdsCurrent(technicalScreens, navScreen());

  // Learn who is signed in once the authenticated frame mounts, so the nav can gate the roster to
  // the roles that may reach it and the screens can greet the operator. A failure here is not fatal:
  // the session is already proven live (the Shell only renders when authed), so we simply leave the
  // role-gated entries hidden rather than blocking the console.
  onMount(() => {
    void api
      .whoami()
      .then(setActingAdmin)
      .catch(() => setActingAdmin(null));
    // How many decimals each currency has, for every screen that draws or edits money
    // ([ADR-0135](../../../docs/adr/0135-the-console-reads-money-the-way-the-till-does.md)). Here
    // rather than per screen because the reports, the hub headline and the menu price editor all
    // need it and none of them owns it.
    //
    // A failure is swallowed for the reason whoami's is: the compiled-in fallbacks in
    // `state/money.ts` cover the currencies it names, and any other is drawn `—` and takes no typing
    // rather than a guess. Blocking the frame on it would be worse.
    void api
      .listCountries()
      .then(rememberCurrencies)
      .catch(() => undefined);
  });

  const logout = async () => {
    await api.logout().catch(() => undefined);
    setAuthed(false);
    setActingAdmin(null);
    navigate("/login", { replace: true });
  };

  // The breadcrumb: the working context (tenant, then store, each shown once set) then the page.
  const crumbs = (): string[] => {
    const trail: string[] = [];
    const screen = screenAtPath(screenPathOf(location.pathname));
    // The working context leads the trail only on a screen that is scoped to it. Admins, Audit and
    // Alerts span every tenant; "Demo Pizza › Bến Thành › Admins" claimed the roster belonged to
    // one shop, which is the kind of wrong that a breadcrumb exists to prevent.
    if (screen?.tenantScoped !== false) {
      if (tenantName()) {
        trail.push(tenantName());
      }
      if (storeName()) {
        trail.push(storeName());
      }
    }
    // A screen opened from another names that one first: "Thực đơn › Bố cục".
    const parent = navScreen();
    const open = openScreen();
    if (parent !== undefined && parent !== open) {
      trail.push(t(specOf(parent).key));
    }
    trail.push(screen ? t(screen.key) : t("app.title"));
    return trail;
  };

  return (
    <div
      // From `md` up the shell is the viewport: the header stays, and the nav and the page scroll
      // in their own boxes. That is what stops a long nav from making the whole page tall and
      // pushing the page's own content off the bottom. Below `md` nothing is bounded, because
      // there the nav is a disclosure that pushes the page down — squeezing the page into a
      // shrinking box instead would be a different, worse control. The header, the breadcrumb and
      // the footer are `shrink-0` for the same reason the boxes exist: with the shell bounded, a
      // short viewport would otherwise squeeze the fixed furniture instead of the scrolling page.
      class="flex min-h-full flex-col md:h-full md:overflow-hidden"
      onKeyDown={(event) => {
        if (event.key === "Escape" && navOpen()) {
          setNavOpen(false);
        }
      }}
    >
      <SkipLink page={() => page} />
      <header class="flex shrink-0 flex-wrap items-center gap-3 border-b border-line bg-surface px-4 py-3">
        <button
          type="button"
          aria-label={t("nav.menu")}
          title={t("nav.menu")}
          aria-expanded={navOpen()}
          aria-controls="console-nav"
          onClick={() => setNavOpen(!navOpen())}
          class="flex min-h-touch items-center rounded-token border border-line bg-surface-raised px-3 text-sm text-ink md:hidden"
        >
          <Icon name="menu" class="h-5 w-5 shrink-0" />
        </button>
        <span class="text-lg font-semibold text-ink">{t("app.title")}</span>
        <div class="flex flex-1 flex-wrap items-center gap-2">
          <ContextPicker />
        </div>
        <button
          type="button"
          title={t("palette.open")}
          aria-keyshortcuts="Control+K Meta+K"
          onClick={openPalette}
          class="flex min-h-touch items-center gap-2 rounded-token border border-line bg-surface-raised px-3 text-sm text-ink transition-colors hover:bg-surface focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus"
        >
          <PaletteLabel />
        </button>
        <NotificationBell />
        <AccountMenu onSignOut={() => void logout()} />
      </header>
      <div class="flex flex-1 flex-col md:min-h-0 md:flex-row">
        <nav
          id="console-nav"
          aria-label={t("nav.menu")}
          class={`${navOpen() ? "block" : "hidden"} border-b border-line bg-surface md:block md:w-60 md:shrink-0 md:overflow-y-auto md:border-b-0 md:border-e`}
        >
          {/* One click of vertical rhythm between groups: with the accordion the headings sit
              together as a list, and a wide gap between them reads as eight separate things
              rather than one index. */}
          <div class="flex flex-col gap-0.5 p-2">
            <For each={plainGroups}>{(group) => <NavGroupView group={group} {...navProps} />}</For>
            {/* Kỹ thuật: what an engineer needs and HQ does not, under one heading that stays
                closed until it is opened or holds the screen the operator is on (UX Phase 2). */}
            <div data-nav-section="technical" class="mt-2 border-t border-line pt-2">
              <button
                type="button"
                aria-expanded={technicalOpen()}
                aria-controls="nav-technical"
                title={t("nav.technicalHint")}
                onClick={() => setTechnical(rememberTechnical(!technicalOpen()))}
                class={`flex min-h-touch w-full items-center justify-between gap-2 rounded-token px-3 text-xs uppercase tracking-wide transition-colors hover:bg-canvas md:min-h-8 ${
                  technicalOpen() ? "font-semibold text-ink" : "font-medium text-ink-muted"
                }`}
              >
                <span class="flex items-center gap-2">
                  {t("nav.technical")}
                  <Show when={!technicalOpen() && holdsCurrent(technicalScreens, navScreen())}>
                    <span
                      aria-label={t("nav.groupHoldsCurrent")}
                      title={t("nav.groupHoldsCurrent")}
                      class="h-1.5 w-1.5 shrink-0 rounded-full bg-selected-ink"
                    />
                  </Show>
                </span>
                <span
                  aria-hidden="true"
                  class={`shrink-0 transition-transform ${technicalOpen() ? "rotate-90" : ""}`}
                >
                  ▸
                </span>
              </button>
              <div id="nav-technical" class="flex flex-col gap-0.5 ps-2" hidden={!technicalOpen()}>
                <For each={technicalGroups}>{(group) => <NavGroupView group={group} {...navProps} />}</For>
              </div>
            </div>
            <For each={accountGroups}>{(group) => <NavGroupView group={group} {...navProps} />}</For>
          </div>
        </nav>
        <div class="flex flex-1 flex-col md:min-h-0 md:min-w-0">
          <nav
            aria-label={t("shell.breadcrumb")}
            class="flex shrink-0 flex-wrap items-center gap-1 border-b border-line px-4 py-2 text-sm text-ink-muted md:px-6"
          >
            <ol class="flex flex-wrap items-center gap-1">
              <For each={crumbs()}>
                {(crumb, index) => {
                  const isLast = () => index() === crumbs().length - 1;
                  return (
                    <li class="inline-flex items-center gap-1">
                      <Show when={index() > 0}>
                        <span aria-hidden="true">›</span>
                      </Show>
                      <span
                        class={isLast() ? "text-ink" : ""}
                        aria-current={isLast() ? "page" : undefined}
                      >
                        {crumb}
                      </span>
                    </li>
                  );
                }}
              </For>
            </ol>
          </nav>
          <PendingBar />
          {/* "Cũng ở đây": the screens the nav does not list, under the one they open from. */}
          <OpenedFromStrip navScreen={navScreen} openScreen={openScreen} />
          {/* A page is bounded, and the bound is generous rather than tight: 1280px keeps a wide
              table wide while stopping a form from stretching to the full 1440 of a laptop, where
              a label sat at the far left of the screen and its input at the far right (V2). The
              side padding is on this element and nothing inside it re-adds a gutter, so the
              measure is decided once. */}
          <main id="console-page" ref={page} tabindex={-1} class="flex-1 overflow-y-auto p-4 md:p-6">
            <div class="mx-auto w-full max-w-(--size-page)"><RouteBoundary>{props.children}</RouteBoundary></div>
          </main>
          <VersionFooter />
        </div>
      </div>
      <ToastHost />
      <CommandPalette /><LeaveGuard />
    </div>
  );
}
