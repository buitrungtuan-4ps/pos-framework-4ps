// The dashboard shell and routing (ADR-0060). On load we ask the server whether a super-admin
// session is live (`GET /admin/session`); until that resolves the app shows a neutral loading line,
// then either the authenticated area (inside the nav Shell) or the public login/setup screens. The
// guard is reactive: logging in or out changes `session` and the routes follow.
//
// # Every guarded screen is a separate chunk (roadmap v3 Q2)
//
// The three public screens are imported eagerly, because they are all an unauthenticated visitor
// can reach. Everything behind the auth guard is `lazy()`, so it is fetched when its route is first
// matched and not before.
//
// Before this, one 540 kB bundle held every screen, and the login page paid for all of them: the
// Reports charts, the Layout editor, all the Catalog sub-screens — downloaded before anyone could
// type a password. Vite had been printing its "chunks are larger than 500 kB" warning and
// recommending exactly this.
//
// The `.then` unwrapping is because the screens use named exports and `lazy` wants a default. It is
// ceremony, but renaming every screen's export to satisfy the loader would be a larger and less
// reversible change than one line of it each.

import {
  type Component,
  createEffect,
  createSignal,
  lazy,
  onMount,
  type ParentProps,
  Show,
} from "solid-js";
import {
  Navigate,
  Route,
  Router,
  useLocation,
  useParams,
  useSearchParams,
} from "@solidjs/router";

import { api, ApiError } from "./api/client";
import { Shell } from "./components/Shell";
import { SignInAgain } from "./components/SignInAgain";
import { Banner, Button, Skeleton } from "./components/ui";
import { locale, t } from "./i18n";
import { apiMessage } from "./lib/errors";
import { useDocumentTitle } from "./lib/page-place";
import {
  expired,
  session,
  setAuthed,
  setStoreId,
  setTenantId,
  storeId,
  tenantId,
} from "./state/session";
import { MOVED, SCREENS, type ScreenId, screenHref, TENANT_PREFIX } from "./state/screens";

// Public: reachable without a session, so they ship in the initial chunk.
import { AcceptInvite } from "./screens/AcceptInvite";
import { Login } from "./screens/Login";
import { Setup } from "./screens/Setup";

// Guarded: one chunk each, fetched when the route is first matched.
const Activation = lazy(() =>
  import("./screens/Activation").then((module) => ({ default: module.Activation })),
);
const Admins = lazy(() =>
  import("./screens/Admins").then((module) => ({ default: module.Admins })),
);
const Alerts = lazy(() =>
  import("./screens/Alerts").then((module) => ({ default: module.Alerts })),
);
const Audit = lazy(() =>
  import("./screens/Audit").then((module) => ({ default: module.Audit })),
);
const ApiKeys = lazy(() =>
  import("./screens/ApiKeys").then((module) => ({ default: module.ApiKeys })),
);
const CatalogShell = lazy(() =>
  import("./screens/catalog/CatalogShell").then((module) => ({ default: module.CatalogShell })),
);
const Config = lazy(() =>
  import("./screens/Config").then((module) => ({ default: module.Config })),
);
const Devices = lazy(() =>
  import("./screens/Devices").then((module) => ({ default: module.Devices })),
);
const Fees = lazy(() =>
  import("./screens/Fees").then((module) => ({ default: module.Fees })),
);
const Fleet = lazy(() =>
  import("./screens/Fleet").then((module) => ({ default: module.Fleet })),
);
const Inventory = lazy(() =>
  import("./screens/Inventory").then((module) => ({ default: module.Inventory })),
);
const Integrations = lazy(() =>
  import("./screens/Integrations").then((module) => ({ default: module.Integrations })),
);
const ReasonCodes = lazy(() =>
  import("./screens/ReasonCodes").then((module) => ({ default: module.ReasonCodes })),
);
const StoreGroups = lazy(() =>
  import("./screens/StoreGroups").then((module) => ({ default: module.StoreGroups })),
);
const Releases = lazy(() =>
  import("./screens/Releases").then((module) => ({ default: module.Releases })),
);
const Ota = lazy(() =>
  import("./screens/Ota").then((module) => ({ default: module.Ota })),
);
const Reconcile = lazy(() =>
  import("./screens/Reconcile").then((module) => ({ default: module.Reconcile })),
);
const ChainFindings = lazy(() =>
  import("./screens/ChainFindings").then((module) => ({ default: module.ChainFindings })),
);
const Floor = lazy(() =>
  import("./screens/Floor").then((module) => ({ default: module.Floor })),
);
const Media = lazy(() =>
  import("./screens/Media").then((module) => ({ default: module.Media })),
);
const Keys = lazy(() => import("./screens/Keys").then((module) => ({ default: module.Keys })));
const MySecurity = lazy(() =>
  import("./screens/MySecurity").then((module) => ({ default: module.MySecurity })),
);
const MySessions = lazy(() =>
  import("./screens/MySessions").then((module) => ({ default: module.MySessions })),
);
const NewStore = lazy(() =>
  import("./screens/NewStore").then((module) => ({ default: module.NewStore })),
);
const People = lazy(() =>
  import("./screens/People").then((module) => ({ default: module.People })),
);
const Reports = lazy(() =>
  import("./screens/Reports").then((module) => ({ default: module.Reports })),
);
const Stations = lazy(() =>
  import("./screens/Stations").then((module) => ({ default: module.Stations })),
);
const Packages = lazy(() =>
  import("./screens/Packages").then((module) => ({ default: module.Packages })),
);
const PackageDesigner = lazy(() =>
  import("./screens/PackageDesigner").then((module) => ({ default: module.PackageDesigner })),
);
const Settings = lazy(() =>
  import("./screens/Settings").then((module) => ({ default: module.Settings })),
);
const SettingsArea = lazy(() =>
  import("./screens/SettingsArea").then((module) => ({ default: module.SettingsArea })),
);
const SettingsHistory = lazy(() =>
  import("./screens/SettingsHistory").then((module) => ({ default: module.SettingsHistory })),
);
const EInvoices = lazy(() =>
  import("./screens/EInvoices").then((module) => ({ default: module.EInvoices })),
);
const StoreHub = lazy(() =>
  import("./screens/StoreHub").then((module) => ({ default: module.StoreHub })),
);
const Stores = lazy(() =>
  import("./screens/Stores").then((module) => ({ default: module.Stores })),
);
const Subjects = lazy(() =>
  import("./screens/Subjects").then((module) => ({ default: module.Subjects })),
);
const TaxRates = lazy(() =>
  import("./screens/TaxRates").then((module) => ({ default: module.TaxRates })),
);
const Translations = lazy(() =>
  import("./screens/Translations").then((module) => ({ default: module.Translations })),
);
const Webhooks = lazy(() =>
  import("./screens/Webhooks").then((module) => ({ default: module.Webhooks })),
);
const GatewayEndpoints = lazy(() =>
  import("./screens/GatewayEndpoints").then((module) => ({ default: module.GatewayEndpoints })),
);
const CustomData = lazy(() =>
  import("./screens/CustomData").then((module) => ({ default: module.CustomData })),
);
const Activity = lazy(() =>
  import("./screens/Activity").then((module) => ({ default: module.Activity })),
);
const OpenStore = lazy(() =>
  import("./screens/OpenStore").then((module) => ({ default: module.OpenStore })),
);
const StoreTechnician = lazy(() =>
  import("./screens/StoreTechnician").then((module) => ({ default: module.StoreTechnician })),
);
const Wording = lazy(() =>
  import("./screens/Wording").then((module) => ({ default: module.Wording })),
);


// The authenticated area: render the nav Shell around the matched child route, or bounce to login,
// which comes back here. A session that runs out keeps the page and asks over it. Exported for
// `tests/session-expiry.test.tsx`.
export function Guarded(props: ParentProps) {
  const location = useLocation();
  const from = () => `${location.pathname}${location.search}${location.hash}`;
  return (
    <>
      <Show when={session()} keyed fallback={<Navigate href="/login" state={{ from: from() }} />}>
        {(_person) => <Shell>{props.children}</Shell>}
      </Show>
      <Show when={expired()}>
        <SignInAgain />
      </Show>
    </>
  );
}

/** Asks who is signed in before anything is drawn. Only a refusal means nobody is: a cloud that is
 * restarting says so, and is asked again, rather than showing a sign-in page that would fail too. */
export function Started(props: ParentProps) {
  const [ready, setReady] = createSignal(false);
  const [failure, setFailure] = createSignal("");
  const ask = async () => {
    setFailure("");
    try {
      await api.session();
      setAuthed(true);
      setReady(true);
    } catch (caught) {
      if (caught instanceof ApiError && caught.isUnauthorized) {
        setReady(true);
      } else {
        setFailure(apiMessage(caught));
      }
    }
  };
  onMount(() => void ask());
  return (
    <Show
      when={ready()}
      fallback={
        <Show when={failure()} fallback={<Skeleton label={t("common.loading")} rows={4} class="p-6" />}>
          {(message) => (
            <div class="flex flex-col items-start gap-4 p-6">
              <Banner tone="danger" message={message()} />
              <Button onClick={() => void ask()}>{t("app.tryAgain")}</Button>
            </div>
          )}
        </Show>
      }
    >
      {props.children}
    </Show>
  );
}

// Every guarded screen, by id. A `Record<ScreenId, …>` rather than a list, so a screen added to
// `SCREENS` without a component here does not compile — the router cannot fall behind the table.
const COMPONENTS: Record<ScreenId, Component> = {
  storeHub: StoreHub,
  reports: Reports,
  fleet: Fleet,
  ota: Ota,
  reconcile: Reconcile,
  chainFindings: ChainFindings,
  alerts: Alerts,
  audit: Audit,
  stores: Stores,
  newStore: NewStore,
  catalog: CatalogShell,
  inventory: Inventory,
  reasonCodes: ReasonCodes,
  integrations: Integrations,
  storeGroups: StoreGroups,
  releases: Releases,
  media: Media,
  floor: Floor,
  stations: Stations,
  people: People,
  config: Config,
  packages: Packages,
  packageDesigner: PackageDesigner,
  settings: Settings,
  settingsArea: SettingsArea,
  settingsHistory: SettingsHistory,
  einvoices: EInvoices,
  taxRates: TaxRates,
  fees: Fees,
  translations: Translations,
  subjects: Subjects,
  apiKeys: ApiKeys,
  devices: Devices,
  activation: Activation,
  admins: Admins,
  webhooks: Webhooks,
  gatewayEndpoints: GatewayEndpoints,
  mySessions: MySessions,
  mySecurity: MySecurity,
  keys: Keys,
  customData: CustomData,
  activity: Activity,
  openStore: OpenStore,
  storeTechnician: StoreTechnician,
  wording: Wording,
};

const TENANT_SCOPED = (Object.keys(SCREENS) as ScreenId[]).filter(
  (id) => SCREENS[id].tenantScoped,
);
const CONSOLE_LEVEL = (Object.keys(SCREENS) as ScreenId[]).filter(
  (id) => !SCREENS[id].tenantScoped,
);

// Reads the working context out of the URL and into the signals every screen already reads.
//
// The URL is what makes a console link shareable and lets two tabs sit on different tenants, which
// localStorage alone could never do (it is per-origin, so a second tab would fight the first).
// localStorage is the *memory* of the last context, for the redirect that turns a bare `/people`
// back into a real URL — and, since ADR-0120, for every navigation that does not name a store.
// Exported for `tests/context-route.test.tsx`. A test that re-creates this effect would be
// asserting a copy of the rule rather than the rule, and the copy is free to drift; ADR-0120's
// distinction is subtle enough that the real component is what wants pinning.
export function TenantContext(props: ParentProps) {
  const params = useParams<{ tenant: string }>();
  const [search] = useSearchParams<{ store?: string }>();
  createEffect(() => {
    const fromUrl = params.tenant ?? "";
    if (fromUrl && fromUrl !== tenantId()) {
      // Clears the remembered store as well, a store belonging to a tenant — see `setTenantId`.
      setTenantId(fromUrl);
    }
    // An absent `?store=` is **silence, not a denial**
    // ([ADR-0120](../../docs/adr/0120-navigation-preserves-the-working-context.md)). Only 7 of 26
    // screens are store-scoped, so `screenHref` gives the other 19 a link with no `?store=` — and
    // while this read treated that as "clear it", walking from Devices to Translations and back
    // destroyed the store the operator had chosen two clicks earlier, in the signal and in
    // localStorage both. A URL that names a store still wins; one that says nothing now leaves the
    // memory alone.
    const asserted = search.store;
    if (asserted !== undefined && asserted !== storeId()) {
      setStoreId(asserted);
    }
  });
  return <>{props.children}</>;
}

// A bare screen path — an old bookmark, a link made before this shape existed — redirected to the
// remembered tenant. With no tenant remembered it lands on the index, where the context picker is
// the first thing an operator sees (F0).
function LegacyRedirect(props: { screen: ScreenId }) {
  return <Navigate href={screenHref(props.screen, tenantId(), storeId())} />;
}

// A console-level screen reached under a tenant prefix — `/t/<tenant>/alerts`, a link someone built
// by hand or a script that prefixed every path. The screen has no tenant to carry, so the URL sheds
// it; the tenant itself is still taken by `TenantContext` above. Before this the path matched no
// route and rendered a blank page (V-3). Exported for `tests/context-route.test.tsx`.
export function ConsoleLevelRedirect(props: { screen: ScreenId }) {
  return <Navigate href={SCREENS[props.screen].path} />;
}

export function App() {
  // Keep the document title and `<html lang>` in step with the active locale — set on first render
  // (not only on a later switch) so a deep-linked, freshly loaded tab is already correct (F1).
  useDocumentTitle();
  createEffect(() => {
    document.documentElement.lang = locale();
  });

  return (
    <Started>
      <Router>
        <Route path="/login" component={Login} />
        <Route path="/setup" component={Setup} />
        <Route path="/invite" component={AcceptInvite} />
        <Route path="/" component={Guarded}>
          {/* Tenant-scoped screens live under `/t/<tenant>`, so a link carries the context it was
              read under. The store rides in `?store=` where a screen uses one. */}
          <Route path={`${TENANT_PREFIX}/:tenant`} component={TenantContext}>
            {TENANT_SCOPED.map((id) => (
              <Route path={SCREENS[id].path} component={COMPONENTS[id]} />
            ))}
            {CONSOLE_LEVEL.map((id) => (
              <Route path={SCREENS[id].path} component={() => <ConsoleLevelRedirect screen={id} />} />
            ))}
            {Object.entries(MOVED).map(([path, id]) => (
              <Route path={path} component={() => <LegacyRedirect screen={id} />} />
            ))}
          </Route>
          {/* Console-level screens span every tenant, so they keep a bare path. */}
          {CONSOLE_LEVEL.map((id) => (
            <Route path={SCREENS[id].path} component={COMPONENTS[id]} />
          ))}
          {/* The pre-context landing: no tenant chosen yet, or none remembered. The Shell's picker
              is the first thing here, which is what F0's context gate exists for. It renders the hub
              (ADR-0099), whose `RequireContext` is the panel that asks for a store — the same screen
              a chosen context lands on, so the bare root and `/t/<tenant>?store=X` do not disagree
              about what the console's front page is. */}
          <Route path="/" component={COMPONENTS.storeHub} />
          {/* Old bookmarks. Every tenant-scoped path that used to be absolute still resolves, now by
              redirecting through the remembered tenant. */}
          {TENANT_SCOPED.filter((id) => SCREENS[id].path !== "/").map((id) => (
            <Route path={SCREENS[id].path} component={() => <LegacyRedirect screen={id} />} />
          ))}
        </Route>
      </Router>
    </Started>
  );
}
