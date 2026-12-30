// The console's screens, in one table — the single source of truth for the router, the nav, the
// breadcrumb labels and the command palette (ADR-0060, Track F1).
//
// # Why one table
//
// These four surfaces used to be four hand-maintained lists that had to agree: 28 `<Route>`s in
// `App.tsx`, the nav groups here, a 28-entry `CRUMB_KEY`, and the palette's own 11-entry `TARGETS`.
// Nothing checked them against each other, and the dashboard has no test runner — so a screen added
// to three of the four, or a path typo'd in one, was a 404 or a missing breadcrumb that only a human
// clicking through would find. Every surface now derives from `SCREENS`, and a `ScreenId` is a union
// of its keys: a typo is a compile error, and a screen that exists is automatically routable,
// nameable and reachable from the palette.
//
// # Context in the URL
//
// A tenant-scoped screen lives at `/t/<tenant>/<path>`; the store, when one is chosen, rides along as
// `?store=<id>`. That is the shape the console URL takes so a link can be shared and two tabs can sit
// on different tenants (F1). The tenant is a path segment because every tenant-scoped screen requires
// one — that is what `RequireContext` gates on — while the store is a query parameter because it is
// genuinely optional: most of these screens render perfectly well before a store is picked, and
// forcing an "unset" sentinel into the path would put a placeholder where a real id goes.
//
// A screen with `tenantScoped: false` is console-level — the alert list, the audit trail, the admin
// roster, the account screens — and keeps a bare path, because it has no tenant to carry.

import type { MessageKey } from "../i18n";
import type { AdminRole } from "../api/types";
import type { IconName } from "../components/icons";

/** The working context a screen needs before it can do anything useful. */
export type Scope = "tenant" | "store";

/** One screen: where it lives, what it is called, and what it needs. */
export type Screen = {
  /** The path under the tenant prefix, or the absolute path for a console-level screen. */
  readonly path: string;
  /** The i18n key for its name, used by the nav, the breadcrumb and the palette alike. */
  readonly key: MessageKey;
  /**
   * The context the screen needs, shown in the nav so an operator can see at a glance whether it is
   * ready to open. Absent means it needs none.
   */
  readonly scope?: Scope;
  /** When set, only these admin roles see it. The server enforces the same gate (ADR-0067). */
  readonly roles?: readonly AdminRole[];
  /**
   * Whether the screen lives under `/t/<tenant>`. `false` for the console-level screens, which have
   * no tenant to encode.
   */
  readonly tenantScoped: boolean;
  /** When `true`, the command palette offers it. Not every screen is worth a quick-switch entry. */
  readonly inPalette?: boolean;
  /**
   * The glyph the nav and the palette draw beside its name.
   *
   * Required, so a screen added without one is a compile error rather than the single gap in a
   * column of thirty icons. `IconName` is a type-only import: the union is checked here and the
   * geometry stays in the component that draws it.
   */
  readonly icon: IconName;
};

/** The roles that may reach the admin roster: owner and admin (the server gates *changes* to owner). */
const ADMIN_MANAGERS: readonly AdminRole[] = ["owner", "admin"];

export const SCREENS = {
  // The tenant-scoped index is the per-store hub (ADR-0099): the first screen after picking a shop
  // answers "is this shop all right", and Reports — which answers "how much did it make" — moved to
  // its own path. A bookmark of `/t/<tenant>?store=X` therefore lands on the hub now; nothing 404s,
  // and Reports keeps every capability it had.
  storeHub: {
    path: "/",
    key: "nav.storeHub",
    scope: "store",
    tenantScoped: true,
    inPalette: true,
    icon: "gauge",
  },
  reports: {
    path: "/reports",
    key: "nav.reports",
    scope: "store",
    tenantScoped: true,
    inPalette: true,
    icon: "chart-column",
  },
  fleet: { path: "/fleet", key: "nav.fleet", scope: "tenant", tenantScoped: true, icon: "server" },
  ota: {
    path: "/ota",
    key: "nav.ota",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    icon: "arrow-down-to-line",
  },
  reconcile: {
    path: "/reconcile",
    key: "nav.reconcile",
    scope: "tenant",
    tenantScoped: true,
    icon: "refresh-cw",
  },
  // The contradictions the cloud refused between what a store claims its log hashes to and what the
  // cloud already holds (ADR-0131 decision 4, ADR-0132). Declared next to reconciliation because the
  // two are neighbours in kind — one asks whether the cloud's copy is *complete*, this one whether
  // it is *consistent* — but it navigates under compliance, where the question is asked from.
  chainFindings: {
    path: "/chain-findings",
    key: "nav.chainFindings",
    scope: "tenant",
    tenantScoped: true,
    icon: "shield-check",
  },
  // Console-level: alerts and the audit trail span every tenant, including server-wide conditions
  // that belong to none (ADR-0073), so neither takes a tenant in its URL.
  alerts: { path: "/alerts", key: "nav.alerts", tenantScoped: false, icon: "triangle-alert" },
  audit: { path: "/audit", key: "nav.audit", tenantScoped: false, icon: "history" },

  stores: {
    path: "/stores",
    key: "nav.stores",
    scope: "tenant",
    tenantScoped: true,
    inPalette: true,
    icon: "store",
  },
  newStore: {
    path: "/stores/new",
    key: "wizard.title",
    scope: "tenant",
    tenantScoped: true,
    inPalette: true,
    icon: "plus-circle",
  },
  // Store groups (ADR-0122): the named cohorts a tenant publishes to as one. Owner/admin only,
  // matching the server — organising the estate and pushing configuration to a slice of it are
  // both estate-level acts, not day-to-day authoring.
  storeGroups: {
    path: "/store-groups",
    key: "nav.storeGroups",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    inPalette: true,
    icon: "layers",
  },
  // Config releases (ADR-0125): the named sets of publishes a tenant ships as one decision. Beside
  // store groups and behind the same roles, because aiming a set of publishes at a cohort and
  // deciding what the cohort is are the same estate-level act.
  releases: {
    path: "/releases",
    key: "nav.releases",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    inPalette: true,
    icon: "calendar-clock",
  },
  catalog: {
    path: "/catalog",
    key: "nav.catalog",
    scope: "tenant",
    tenantScoped: true,
    inPalette: true,
    icon: "book-open",
  },
  campaigns: {
    path: "/campaigns",
    key: "nav.campaigns",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    icon: "megaphone",
  },
  inventory: {
    path: "/inventory",
    key: "nav.inventory",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    icon: "package",
  },
  // Reason codes (ADR-0115): the managed list a void, discount, comp, refund, drawer opening, staff
  // rejection, cash movement or stock correction must cite. Owner/admin only, matching the server's
  // console.reason_codes.manage — authoring the list is what upholds or defeats the fraud control.
  reasonCodes: {
    path: "/reason-codes",
    key: "nav.reasonCodes",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    icon: "clipboard-list",
  },
  // Vendor integrations (ADR-0153): which e-invoice provider, QR gateway, marketplace, courier or ERP
  // serves the tenant, configured from each provider's own schema. Owner/admin only, matching the
  // server's console.integrations.manage — a connection carries the credentials legal invoices and
  // payments go out under.
  integrations: {
    path: "/integrations",
    key: "nav.integrations",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    inPalette: true,
    icon: "plug-zap",
  },
  // Channels & payments (ADR-0080): removed in UI standard v2 step 4.9, every card a Settings group
  // now. The address stays (console routes are not published, and bookmarks still land): it opens
  // the sales channels and payment methods group (`ChannelsRedirect`), and "Cũng ở đây" no longer
  // names it (`TAB_OF_PARENT`).
  channels: {
    path: "/channels",
    key: "nav.channels",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    icon: "credit-card",
  },
  media: {
    path: "/media",
    key: "nav.media",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    icon: "image",
  },
  layout: {
    path: "/layout",
    key: "nav.layout",
    scope: "tenant",
    tenantScoped: true,
    inPalette: true,
    icon: "layout-grid",
  },
  floor: {
    path: "/floor",
    key: "nav.floor",
    scope: "store",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    icon: "armchair",
  },
  stations: {
    path: "/stations",
    key: "nav.stations",
    scope: "store",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    icon: "chef-hat",
  },
  // People (ADR-0070): the staff roster and who works where. Owner/admin only, matching the server's
  // console.people.read (ADR-0158) — a person's name and staff code are T1 personal data, which no
  // other role reads.
  people: {
    path: "/people",
    key: "nav.people",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    icon: "users",
  },

  // The raw config-tree editor (ADR-0033): the Settings area's "Advanced" since UI standard v2 step
  // 4.5, where its address now sits; `MOVED` keeps the old one. Opened from the Settings area since
  // step 4.9 (`OPENED_FROM`), once no flow needed it in the Kỹ thuật nav (ADR-0342).
  config: {
    path: "/settings/advanced",
    key: "nav.config",
    scope: "store",
    tenantScoped: true,
    inPalette: true,
    icon: "file-cog",
  },
  // Shared settings (ADR-0160 decision 3): every value a store may run differently, written once for
  // every store, a brand, a store group or one store. Drawn from the register the cloud serves, so a
  // setting added there needs only its translations to appear. Tenant-scoped rather than
  // store-scoped: a value for every store needs no store, and a store in context is only where the
  // screen opens. Open to every role, because reading is console.data.read; writing publishes, so it
  // is console.config.publish, and the screen hides its write controls from a role without it.
  //
  // `layers` rather than a glyph of its own: a value resolved through layers (the store, its groups,
  // its brand, every store) is what the screen is about, and the vendored set is transcribed, not
  // drawn (`components/icons.tsx`) — two screens already share a glyph where one fits both.
  // Packages (ADR-0189): the tenant's packages and the pin that says which version every store
  // runs. Owner/admin only, matching the server's console.config.publish — a pin republishes every
  // store.
  packages: {
    path: "/packages",
    key: "nav.packages",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    inPalette: true,
    icon: "package",
  },
  // The package designer (ADR-0189, ADR-0190 decision 8): a version opened as a draft, its parts
  // edited, checked by the cloud and published. Owner/admin only, matching the server's
  // console.packages.manage. `layout-grid` because what it builds is the till's screens.
  packageDesigner: {
    path: "/packages/design",
    key: "nav.packageDesigner",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    inPalette: true,
    icon: "layout-grid",
  },
  // Moved from `/settings` when the Settings area took that address (UI standard v2, step 4.1); it
  // stays the editor every setting of the area links to until step 4.3 brings the editors in.
  settings: {
    path: "/shared-settings",
    key: "nav.settings",
    scope: "tenant",
    tenantScoped: true,
    inPalette: true,
    icon: "layers",
  },
  // The Settings area (UI standard v2, step 4.1; ADR-0323): the register's settings in groups, with
  // what is not at its default and what is saved but not applied, and a search. A group is
  // `?group=<prefix>` on the same address. Read-only for now: each setting links to `settings`.
  settingsArea: {
    path: "/settings",
    key: "nav.settingsArea",
    scope: "tenant",
    tenantScoped: true,
    inPalette: true,
    icon: "settings",
  },
  // The settings history in words, with a rollback scoped by what and where (ADR-0246), and by
  // config version (UI standard v2 step 4.4). In the Settings area since then: `MOVED` keeps its
  // old address.
  settingsHistory: {
    path: "/settings/history",
    key: "nav.settingsHistory",
    scope: "tenant",
    tenantScoped: true,
    inPalette: true,
    icon: "layers",
  },
  storeSettings: {
    path: "/store-settings",
    key: "nav.storeSettings",
    scope: "store",
    tenantScoped: true,
    icon: "settings",
  },
  // E-invoices (ADR-0225, ADR-0240): the store's invoice symbol, before it trades and after its box
  // is replaced.
  einvoices: {
    path: "/einvoices",
    key: "nav.einvoices",
    scope: "store",
    tenantScoped: true,
    inPalette: true,
    icon: "receipt",
  },
  taxRates: { path: "/tax-rates", key: "nav.taxRates", scope: "tenant", tenantScoped: true, icon: "percent" },
  // Fees (ADR-0159): the service charges and other fees a bill carries, written for every store, a
  // brand or one store. Owner and admin only, as the server's reads are: a fee's rate and amount
  // are prices, behind console.reports.revenue.
  fees: {
    path: "/fees",
    key: "nav.fees",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    inPalette: true,
    icon: "receipt",
  },
  translations: {
    path: "/translations",
    key: "nav.translations",
    scope: "tenant",
    tenantScoped: true,
    inPalette: true,
    icon: "languages",
  },
  subjects: {
    path: "/subjects",
    key: "nav.subjects",
    scope: "tenant",
    roles: ["owner"],
    tenantScoped: true,
    icon: "shield-user",
  },

  apiKeys: {
    path: "/api-keys",
    key: "nav.apiKeys",
    scope: "tenant",
    tenantScoped: true,
    inPalette: true,
    icon: "key",
  },
  devices: {
    path: "/devices",
    key: "nav.devices",
    scope: "tenant",
    tenantScoped: true,
    inPalette: true,
    icon: "monitor-smartphone",
  },
  activation: {
    path: "/activation",
    key: "nav.activation",
    scope: "store",
    tenantScoped: true,
    inPalette: true,
    icon: "plug-zap",
  },
  // Console-level: the admin roster is the console's own users, not a tenant's.
  admins: { path: "/admins", key: "nav.admins", roles: ADMIN_MANAGERS, tenantScoped: false, icon: "user-cog" },
  // The deployment's own keys (ADR-0280): fingerprints, how each is kept and rotated. Owner only,
  // matching the server's gate.
  keys: { path: "/keys", key: "nav.keys", roles: ["owner"], tenantScoped: false, icon: "key" },

  // A tenant's gateway endpoints (ADR-0198): the https targets its stores' lookups go to.
  gatewayEndpoints: {
    path: "/gateway-endpoints",
    key: "nav.gatewayEndpoints",
    scope: "tenant",
    roles: ADMIN_MANAGERS,
    tenantScoped: true,
    inPalette: true,
    icon: "server",
  },

  webhooks: {
    path: "/webhooks",
    key: "nav.webhooks",
    scope: "tenant",
    tenantScoped: true,
    inPalette: true,
    icon: "webhook",
  },

  // Console-level: the signed-in admin's own sessions and security, which no tenant owns.
  mySessions: { path: "/my-sessions", key: "nav.mySessions", tenantScoped: false, icon: "monitor-check" },
  mySecurity: { path: "/my-security", key: "nav.mySecurity", tenantScoped: false, icon: "shield-check" },
  customData: { path: "/custom-data", key: "nav.customData", scope: "store", tenantScoped: true, icon: "clipboard-list" },
  activity: { path: "/activity", key: "nav.activity", scope: "store", tenantScoped: true, icon: "chart-column" },
  openStore: { path: "/open-store", key: "nav.openStore", scope: "store", tenantScoped: true, icon: "clipboard-list" },
  storeTechnician: { path: "/stores/technician", key: "nav.storeTechnician", scope: "store", tenantScoped: true, icon: "key" },
  // Languages & wording (ADR-0273): opened from Shared settings (`OPENED_FROM`) and the account
  // menu's language picker.
  wording: { path: "/wording", key: "nav.wording", scope: "tenant", tenantScoped: true, inPalette: true, icon: "languages" },
} as const satisfies Record<string, Screen>;

/** Every screen's id. A `ScreenId` that is not in [`SCREENS`] does not compile. */
export type ScreenId = keyof typeof SCREENS;

/**
 * One screen's spec, widened from the `as const` literal.
 *
 * `as const satisfies` is what makes `ScreenId` a union of real keys, but it also gives each entry a
 * literal type that omits the optional fields it does not set — so `SCREENS[id].roles` is a type
 * error on an entry without roles. This reads the entry back as the declared shape.
 */
/**
 * Addresses a screen had before it moved, under the tenant prefix, and the screen each now opens:
 * an old bookmark or a link in a ticket still lands.
 */
export const MOVED: Readonly<Record<string, ScreenId>> = {
  "/settings-history": "settingsHistory",
  "/config": "config",
};

export function specOf(screen: ScreenId): Screen {
  return SCREENS[screen];
}

/**
 * The screens the nav does not list, each opened from the screen named beside it (UX Phase 2).
 *
 * The HQ review counted 42 nav entries in 9 groups, and asked for 20 or fewer outside the technical
 * area. A screen that is a part of another one's job is reached from it: the wizard from Stores,
 * activation from Devices, the till layout, the pictures and the stock from the menu, and from the
 * Settings area every other screen a store's settings are on: the settings history, the wording
 * (ADR-0273), Shared settings, Store settings and the raw configuration (UI standard v2 step 4.9,
 * so settings live in one place; Channels & payments' old address redirects into it). Its route, its deep links and its palette entry are
 * unchanged; the shell lists it under its parent's page ("Cũng ở đây: …"), marks the parent as
 * where the operator is in the nav, and puts the parent in the breadcrumb.
 *
 * Declared before `NAV_GROUPS` on purpose: `scripts/step-budget.mjs` reads the nav ids as the string
 * literals after the nav grouping's declaration, and these are exactly the ids that must not count as
 * one sidebar click away.
 */
export const OPENED_FROM: Partial<Record<ScreenId, ScreenId>> = {
  newStore: "stores",
  storeTechnician: "stores",
  activation: "devices",
  settingsHistory: "settingsArea",
  layout: "catalog",
  media: "catalog",
  inventory: "catalog",
  wording: "settingsArea",
  settings: "settingsArea",
  storeSettings: "settingsArea",
  channels: "settingsArea",
  config: "settingsArea",
};

/** The screen whose nav entry stands for `screen`: its parent when it has one, else itself. */
export function navScreenOf(screen: ScreenId | undefined): ScreenId | undefined {
  return screen === undefined ? undefined : (OPENED_FROM[screen] ?? screen);
}

/**
 * The screens opened from another that are part of its page now, so its "Cũng ở đây" list does not
 * name them again: Màn hình bán, the `layout` tab of Thực đơn (UX Phase 5), and Channels & payments,
 * whose cards are all Settings groups since step 4.9 and whose address redirects to one. Each stays
 * in `OPENED_FROM`, which still marks its parent in the nav and the breadcrumb for the old address.
 */
export const TAB_OF_PARENT: ReadonlySet<ScreenId> = new Set<ScreenId>(["layout", "channels"]);

/** The screens "Cũng ở đây" lists under `screen`, in declaration order: those opened from it, less its tabs. */
export function screensOpenedFrom(screen: ScreenId | undefined): ScreenId[] {
  return (Object.keys(OPENED_FROM) as ScreenId[]).filter((id) => OPENED_FROM[id] === screen && !TAB_OF_PARENT.has(id));
}

/**
 * The nav's grouping, referring to screens by id so a rename cannot silently orphan an entry.
 *
 * # Grouped by what HQ does, in the order it does it (UX Phase 2, "Đường đi cho HQ")
 *
 * The groups used to be named after how the console was built — Operations, Stores & devices,
 * Settings, Packages, Access & integrations, Compliance — and an HQ reviewer who is not an engineer
 * could not guess where anything was: the settings history sat under Packages, the store's own
 * settings were spread over three groups, and the screens for an engineer (packages, fleet cells,
 * OTA rings, chain integrity, API keys, gateway endpoints) sat between the ones HQ uses every day.
 *
 * The groups now follow the level a job is done at: the overview; opening a store (the store, its
 * legal details, its machines); the menu and its prices, which are the chain's; running one store
 * (how it sells, its shared settings, its floor, kitchen and e-invoices); the people; the vendors
 * it is connected to; and the history of what was changed and applied. Everything an engineer
 * needs is under one collapsed **Kỹ thuật** heading (`technical`), in groups of its own.
 *
 * Six entries is still the ceiling for a group, so each one is readable at a glance; the technical
 * area is three groups for that reason, not one long list.
 *
 * # Why a group has no icon
 *
 * With the accordion (`lib/nav-groups.ts`) the headings are the surface an operator scans and the
 * entries are the transient half, so an icon on the heading put a second glyph column above and
 * inset from the entries' own.
 */
export const NAV_GROUPS: readonly {
  key: MessageKey;
  items: readonly ScreenId[];
  /** Under the collapsed "Kỹ thuật" heading, for an engineer rather than HQ. */
  technical?: true;
}[] = [
  // Is the shop all right, what did it make, and what is on fire.
  { key: "nav.group.overview", items: ["storeHub", "reports", "alerts"] },
  // Opening a store: the checklist, the store itself, and the machines it runs on. The checklist
  // still leads to the e-invoice symbol a new store needs.
  { key: "nav.group.setup", items: ["openStore", "stores", "devices"] },
  // What is sold and for how much: the chain's menu, its promotions, its tax and its fees.
  { key: "nav.group.menu", items: ["catalog", "campaigns", "taxRates", "fees"] },
  // Running one store: its settings, in one place, its floor and kitchen, and its e-invoices, whose
  // invoice list and correction requests are read every day and whose symbol is set once. Shared settings,
  // Store settings and Channels & payments are opened from the Settings area (`OPENED_FROM`, step
  // 4.9), whose groups hold what they used to edit, so the menu is nineteen entries.
  { key: "nav.group.store", items: ["settingsArea", "floor", "stations", "einvoices"] },
  // The staff and the reasons they must give to override the till.
  { key: "nav.group.people", items: ["people", "reasonCodes"] },
  // The vendors the chain is connected to: e-invoice provider, QR wallet, delivery apps.
  { key: "nav.group.connect", items: ["integrations"] },
  // What was applied together, and what was changed, by whom.
  { key: "nav.group.history", items: ["releases", "audit"] },
  // Kỹ thuật: the boxes, their software and the books' integrity.
  {
    key: "nav.group.techServers",
    items: ["fleet", "ota", "packages", "packageDesigner", "reconcile", "chainFindings"],
    technical: true,
  },
  // Kỹ thuật: who and what may reach the console, or be reached from it.
  {
    key: "nav.group.techAccess",
    items: ["admins", "apiKeys", "webhooks", "gatewayEndpoints", "storeGroups"],
    technical: true,
  },
  // Kỹ thuật: keys, translations, custom data and data-subject requests (Decree 13). The raw
  // configuration is the Settings area's Advanced since step 4.9 (`OPENED_FROM`).
  {
    key: "nav.group.techData",
    items: ["keys", "translations", "customData", "subjects", "activity"],
    technical: true,
  },
  // The signed-in admin's own account, which belongs to no tenant.
  { key: "nav.group.account", items: ["mySessions", "mySecurity"] },
];

/** The tenant path prefix. One constant so the router and the link builder cannot drift apart. */
export const TENANT_PREFIX = "/t";

/** The query parameter the chosen store rides in. */
export const STORE_PARAM = "store";

/**
 * The URL for `screen`, carrying the working context.
 *
 * A tenant-scoped screen becomes `/t/<tenant><path>`, plus `?store=<store>` when a store is chosen.
 * Without a tenant it falls back to the bare path, which the router redirects to the context picker —
 * that is the pre-context state a fresh install starts in, not an error.
 *
 * A console-level screen ignores both: it has no tenant to carry, and adding one would imply a
 * scoping the screen does not have.
 */
export function screenHref(screen: ScreenId, tenant: string, store: string): string {
  const spec = specOf(screen);
  if (!spec.tenantScoped) {
    return spec.path;
  }
  if (!tenant) {
    return spec.path;
  }
  // The index screen is `/t/<tenant>`, not `/t/<tenant>/`, so the two forms do not both exist.
  const base =
    spec.path === "/"
      ? `${TENANT_PREFIX}/${encodeURIComponent(tenant)}`
      : `${TENANT_PREFIX}/${encodeURIComponent(tenant)}${spec.path}`;
  // A store is only carried where it means something. Appending `?store=` to a screen that never
  // reads one would put a parameter in a shared link that the recipient's screen silently ignores.
  if (store && spec.scope === "store") {
    return `${base}?${STORE_PARAM}=${encodeURIComponent(store)}`;
  }
  return base;
}

/** The screen whose path matches `path`, or `undefined` — used to label the breadcrumb. */
export function screenAtPath(path: string): Screen | undefined {
  const id = screenIdAtPath(path);
  return id === undefined ? undefined : SCREENS[id];
}

/**
 * The id of the screen at `path`, or `undefined`.
 *
 * The id rather than the spec, for the callers that need to ask a question *about* the screen rather
 * than render it — the nav asks which group holds the open screen, and a group lists ids.
 */
export function screenIdAtPath(path: string): ScreenId | undefined {
  const ids = Object.keys(SCREENS) as ScreenId[];
  return ids.find((id) => SCREENS[id].path === path);
}

/**
 * The screen path inside `location.pathname` — the part after `/t/<tenant>`, or the whole path for a
 * console-level screen.
 *
 * `/t/01ABC/people` is the `people` screen; so is a bare `/people` arriving from an old bookmark.
 * Both must resolve to the same entry, or the breadcrumb reads "Demo Pizza" with no page name on
 * exactly the URLs this change introduced.
 */
export function screenPathOf(pathname: string): string {
  if (!pathname.startsWith(`${TENANT_PREFIX}/`)) {
    return pathname;
  }
  const afterPrefix = pathname.slice(TENANT_PREFIX.length + 1);
  const slash = afterPrefix.indexOf("/");
  // `/t/<tenant>` with nothing after it is the index screen.
  return slash === -1 ? "/" : afterPrefix.slice(slash);
}
