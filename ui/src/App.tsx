import { Show, onCleanup, onMount, type Component, type ParentProps } from "solid-js";
import { Route, Router, useLocation } from "@solidjs/router";

import { ApiError, api, deviceToken } from "./api/client";
import { MINIMUM_EDGE_VERSION, edgeIsBehind, edgeVersion } from "./api/edgeVersion";
import { edgeIsSuperseded, edgeLeaseIsAhead } from "./api/leaseStanding";
import { LiveLink } from "./api/live";
import { whenPaired } from "./api/credentials";
import { IdleLock } from "./components/IdleLock";
import { ReloadOffer, quietAt } from "./components/ReloadOffer";
import { AppFrame } from "./kit/AppFrame";
import { ScrollRegion } from "./kit/ScrollRegion";
import { lazyScreen } from "./components/LazyScreen";
import { ScreenReactions } from "./components/ScreenReactions";
import { StatusBar } from "./components/StatusBar";
import { LanguageNotice } from "./components/DeviceMenu";
import { t } from "./i18n";
import { moveTo, storeTrustDecision, takeHandover } from "./lib/store-lan-tls";
import { Floor } from "./screens/Floor";
import { Order } from "./screens/Order";
import { TableScreens } from "./screens/kept";
import { Pay } from "./screens/Pay";
import { Confirm } from "./screens/Confirm";
import { Takeaway } from "./screens/Takeaway";
import { Tabs } from "./screens/Tabs";
import { SignIn } from "./screens/SignIn";
import { VersionScreen } from "./screens/VersionScreen";
import { locked } from "./state/session";
import { StoreGate, StoreDataBanner } from "./components/StoreData";
import { bootAnswered, bootFailed, prime, readAgain, storeLoaded } from "./state/engine";
import { loadConfiguration, loadStore } from "./state/registry";
import { SCREENS, SCREEN_IDS, type ScreenId } from "./state/screens";
import { fold, setLink, state } from "./state/store";

// The screens a till opens rarely, each its own chunk loaded when first opened (migration plan step
// 6.2, `./components/LazyScreen.tsx`): what the boot measurement
// (`docs/metrics/till-boot-2026-12-phase-6.md`) showed was worth taking out of the entry. The kiosk is one device's whole app, and no till draws it.
const Claim = lazyScreen(() => import("./screens/Claim").then((module) => module.Claim));
const Devices = lazyScreen(() => import("./screens/Devices").then((module) => module.Devices));
const Expo = lazyScreen(() => import("./screens/Expo").then((module) => module.Expo));
const KioskApp = lazyScreen(() => import("./components/KioskApp").then((module) => module.KioskApp));
const Kds = lazyScreen(() => import("./screens/Kds").then((module) => module.Kds));
const Pairing = lazyScreen(() => import("./screens/Pairing").then((module) => module.Pairing));
const Records = lazyScreen(() => import("./screens/Records").then((module) => module.Records));
const Setup = lazyScreen(() => import("./screens/Setup").then((module) => module.Setup));
const Shift = lazyScreen(() => import("./screens/Shift").then((module) => module.Shift));
const Today = lazyScreen(() => import("./screens/Today").then((module) => module.Today));

// Shown when this app is newer than the store server answering it (ADR-0111). It names both
// versions and nothing else: the operator cannot fix it, and the person who can needs the two
// numbers. It never blocks a sale — ADR-0024 settled that principle one tier down, and a version
// string is not a reason to refuse a customer.
function VersionDrift() {
  return (
    <Show when={edgeIsBehind()}>
      <div
        role="status"
        class="border-b border-line border-s-4 border-s-accent bg-surface-raised px-4 py-2"
      >
        <p class="text-sm font-semibold text-ink">{t("version.behind_title")}</p>
        <p class="text-sm text-ink-muted">
          {t("version.behind_detail", {
            required: MINIMUM_EDGE_VERSION,
            running: edgeVersion() ?? "",
          })}
        </p>
      </div>
    </Show>
  );
}

// Shown when a replacement machine has taken this shop (ADR-0123). Unlike the version banner this
// one describes a refusal the operator will actually meet: this box will not seat a table, open a
// counter order or open a shift, so it says which of those still work here and where the new ones
// go. It still does not block anything on the screen — every control is needed to finish the
// tables this box already holds, and the refusal itself lives on the store server.
function Superseded() {
  return (
    <Show when={edgeIsSuperseded()}>
      <div
        role="alert"
        class="border-b border-line border-s-4 border-s-danger bg-surface-raised px-4 py-2"
      >
        <p class="text-sm font-semibold text-ink">{t("lease.superseded_title")}</p>
        <p class="text-sm text-ink-muted">{t("lease.superseded_detail")}</p>
        <p class="text-sm text-ink-muted">{t("lease.superseded_recovery")}</p>
      </div>
    </Show>
  );
}

// And the quieter one: this box holds a lease generation ahead of the cloud's. It keeps selling
// (ADR-0123 decision 2), because the likeliest cause is a config rollback and refusing would stop
// every till in the shop at once — but somebody should look at it, and the till is where a person
// is.
function LeaseAhead() {
  return (
    <Show when={edgeLeaseIsAhead()}>
      <div
        role="status"
        class="border-b border-line border-s-4 border-s-awaiting bg-surface-raised px-4 py-2"
      >
        <p class="text-sm font-semibold text-ink">{t("lease.ahead_title")}</p>
        <p class="text-sm text-ink-muted">{t("lease.ahead_detail")}</p>
      </div>
    </Show>
  );
}

// Shown on every screen while no country's rules act at this store (ADR-0390 decision 3): none is
// published, and no bill opens, or this store server's release has none for the published one.
function CountryNotice() {
  const none = () => state.countryStanding === "COUNTRY_NONE";
  return (
    <Show when={none() || state.countryStanding === "COUNTRY_NOT_CARRIED"}>
      <div
        role="alert"
        data-outcome="country-notice"
        class="border-b border-line border-s-4 border-s-danger bg-surface-raised px-4 py-2"
      >
        <p class="text-sm font-semibold text-ink">{none() ? t("country.none_title") : t("country.not_carried_title")}</p>
        <p class="text-sm text-ink-muted">{none() ? t("country.none_detail") : t("country.not_carried_detail")}</p>
      </div>
    </Show>
  );
}

// The shell every screen sits inside: the bounded frame (`kit/AppFrame.tsx`, ADR-0321 decision 1),
// the status bar and the banners pinned above the routed view. It is the Router's root so
// navigation from the status bar works, while the live link runs above it for the app's lifetime.
//
// The routed view sits in the frame's default scrolling body, so a screen not yet drawn on the kit
// scrolls as it always has; a screen drawn on the kit fills it with its own `Screen` and scrolls only
// its own regions.
//
// The idle lock sits beside it rather than inside it. While the till is locked the screen stays
// mounted under the lock, with what it holds, and `inert`: nothing on it can be reached by a tap or a
// key until a PIN opens the lock (`components/IdleLock.tsx`).
function Shell(props: ParentProps) {
  const location = useLocation();
  return (
    <>
      <AppFrame
        inert={locked()}
        status={<StatusBar />}
        banners={
          <>
            <ScreenReactions />
            <Superseded />
            <LeaseAhead />
            <CountryNotice />
            <VersionDrift />
            <LanguageNotice />
            <ReloadOffer quiet={() => quietAt(location.pathname)} />
            <StoreDataBanner />
          </>
        }
      >
        {/* `data-store` says whether the store's load has finished, for a replay to wait on before
            typing: the screen drawn before the load starts is replaced while it runs. */}
        <main class="flex min-h-0 flex-1 flex-col" data-store={storeLoaded() ? "loaded" : "loading"}>
          <ScrollRegion body>
            <StoreGate>{props.children}</StoreGate>
          </ScrollRegion>
        </main>
      </AppFrame>
      <IdleLock />
    </>
  );
}

// Every routed screen, by id. A `Record<ScreenId, …>` rather than a list, so a screen added to
// `SCREENS` without a component here does not compile: the router cannot fall behind the table.
const COMPONENTS: Record<ScreenId, Component> = {
  floor: Floor,
  tableOrder: Order,
  tablePay: Pay,
  kds: Kds,
  expo: Expo,
  counter: Takeaway,
  counterOrder: Order,
  guests: Confirm,
  tabs: Tabs,
  today: Today,
  records: Records,
  shift: Shift,
  pair: Pairing,
  devices: Devices,
  setup: Setup,
  signIn: SignIn,
  versionScreen: VersionScreen,
};

// Send the browser somewhere without stacking a history entry, and without looping when it is already
// there — the boot gate's one way of moving the operator on.
function sendTo(path: string): void {
  if (window.location.pathname !== path) {
    window.location.replace(path);
  }
}

// The floor and a table's order screen are drawn by one layout that keeps both mounted
// (`screens/kept.tsx`), so the router draws nothing of its own at either address.
const KEPT: ReadonlySet<ScreenId> = new Set<ScreenId>(["floor", "tableOrder"]);
const DRAWN_BY_LAYOUT: Component = () => null;

export function App() {
  // A page that has just moved to HTTPS keeps the token it carried, before anything reads it.
  takeHandover(window.location);
  // A box being claimed (ADR-0148) is not a store server yet: `pos-edge claim` serves this page and
  // `GET /api/claim`, and nothing else. So it gets the page alone — no status bar, no navigation, no
  // sign-out and no live link. Each of those reaches for a store that does not exist yet, and on the
  // box's own screen they offered a person reading a code off it a row of places that all failed.
  // A kiosk draws self-order alone (ADR-0224), apart from the shell whose reads it may not make.
  if (window.location.pathname.startsWith("/kiosk")) {
    return <KioskApp />;
  }
  if (window.location.pathname.startsWith("/claim")) {
    return (
      <main class="flex h-full flex-col" data-outcome="claim">
        <LanguageNotice />
        <Claim />
      </main>
    );
  }

  const link = new LiveLink({
    onEvent: fold,
    onResync: () =>
      // A resync says this client fell behind, so what it holds may be stale — and the events it
      // missed are exactly the ones it will never be sent. Re-reading is the answer: the same reads
      // the boot gate makes, merged over whatever the fold has since established. What it missed
      // may include a new configuration, so every entry is read again (ADR-0173).
      readAgain(),
    // A new configuration is live on the edge: read again what it changed, without a new sign-in
    // (ADR-0160, ADR-0173).
    onConfigApplied: (changed) => void loadConfiguration(changed),
    // What a link that was down missed comes back on the link itself: the edge replays it after the
    // position the link names, or says `resync`, which reads everything again (`./api/live`).
    onStatus: setLink,
  });
  // The device half of the boot gate, once the store server itself is known to be usable: pair, then
  // sign in, then draw the store.
  const routeDevice = () => {
    // An unpaired device cannot reach the edge at all (ADR-0084); send it to pair before it tries to
    // draw the store, rather than letting the first call fail.
    if (deviceToken() === null) {
      sendTo("/pair");
      return;
    }
    // A store whose `store_lan_tls` node left `OFF` serves HTTPS too (ADR-0281). A till that trusts
    // the root moves there with its token; one that does not stays on HTTP while the store is
    // `OFFERED` and is shown the trust step once it is `REQUIRED`. A store that is `OFF` costs one
    // read here and changes nothing; a page already on HTTPS skips even that.
    void storeTrustDecision().then(({ decision }) => {
      if (decision.kind === "move") {
        moveTo(decision.origin);
        return;
      }
      if (decision.kind === "trust" && decision.required) {
        sendTo("/pair");
        return;
      }
      routeSignedIn();
    });
  };
  const routeSignedIn = () => {
    // Paired, but a command needs a signed-in employee (S0b): confirm one is signed in before drawing
    // the store, and route to sign-in if not. A `401` here means the token is stale — the device must
    // re-pair.
    void api
      .session()
      .then((session) => {
        bootAnswered();
        // A kiosk runs its own screen until a person who may leave it signs in.
        if (session.device_class === "DEVICE_CLASS_KIOSK" && !(session.permissions ?? []).includes("admin.kiosk.exit")) {
          sendTo("/kiosk");
          return;
        }
        if (!session.signed_in) {
          sendTo("/signin");
          return;
        }
        // What this person may do and when the till locks, from the read already in hand, so the
        // till hides what they cannot do before it draws the store (ADR-0158 decision 6), and the
        // store's load does not read it a second time.
        prime("session", session);
        // Signed in: draw the store's real floor, its own price book, the console's button plan and
        // its money settings (ADR-0072, ADR-0066, ADR-0105, E5). A failure or an empty node leaves
        // the never-blank fallback in place. The sign-in screen loads the same set on success,
        // because a device that signs in navigates client-side and never reaches this again.
        void loadStore(["session"]);
      })
      .catch((caught) => {
        if (caught instanceof ApiError && caught.isUnauthorized) {
          bootAnswered();
          sendTo("/pair");
          return;
        }
        bootFailed(caught, routeSignedIn);
      });
  };

  onMount(() => {
    link.start();
    // A device that pairs connects its link at once (`./api/live`).
    whenPaired(() => link.reconnectNow());
    // A store server provisioned for a cloud must be activated once before it can sync (ADR-0050,
    // ADR-0086); until then the operator belongs on `/setup`. Activation is checked ahead of pairing
    // because it is the box's own standing, not this device's — but it never blocks trading: a store
    // server with no cloud does not mount the route at all, and a keyring that cannot be read answers
    // an error, so a rejection here carries straight on to the counter (ADR-0001).
    void api
      .activation()
      .then((standing) => {
        if (!standing.activated) {
          sendTo("/setup");
          return;
        }
        routeDevice();
      })
      .catch(() => routeDevice());
  });
  onCleanup(() => {
    whenPaired(null);
    link.stop();
  });

  return (
    <Router root={Shell}>
      <Route path="/" component={TableScreens}>
        {SCREEN_IDS.filter((id) => KEPT.has(id)).map((id) => (
          <Route path={SCREENS[id].path} component={DRAWN_BY_LAYOUT} />
        ))}
      </Route>
      {SCREEN_IDS.filter((id) => !KEPT.has(id)).map((id) => (
        <Route path={SCREENS[id].path} component={COMPONENTS[id]} />
      ))}
    </Router>
  );
}
