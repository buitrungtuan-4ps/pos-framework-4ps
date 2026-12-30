// "Áp dụng cho: … · ● N thay đổi chưa áp dụng → Xem & áp dụng" (ADR-0262 decisions 1–4): what HQ
// changed and has not applied, for the scope chosen here (the store in context, a brand, a country
// (ADR-0318), a group or every store), and one Áp dụng that applies it all. The pairs come from the
// cloud's own dry run (`lib/pending.ts`); applying calls the same per-node routes each screen's own
// button calls, in order. Each screen keeps its own Áp dụng. Register settings saved and not applied
// are listed one by one, by the scope they are saved at, each with "Apply this change"
// (`pending/SettingsReview.tsx`, ADR-0323 decisions 3–6). A save or an apply of a setting bumps
// `pendingRevision`, so the bar and the Settings area read what is pending again.

import { createEffect, createResource, createSignal, For, on, onCleanup, Show } from "solid-js";
import { useLocation } from "@solidjs/router";

import { api } from "../api/client";
import { listConfigDrafts, previewDraft, publishConfigDraft } from "../api/config-drafts";
import { saveSetting } from "../api/settings-save";
import { countryPlaces, NO_COUNTRY_PLACES } from "../api/country-scope";
import { t, type MessageKey } from "../i18n";
import type { Brand, StoreGroup } from "../api/schemas";
import type { CountryPlaces } from "../api/country-scope";
import { apiMessage } from "../lib/errors";
import {
  applyPending,
  bounded,
  findPending,
  PREVIEW_CONCURRENCY,
  type PairOutcome,
  type PendingCheck,
  type PendingNode,
  type PendingPair,
} from "../lib/pending";
import {
  applyScope, mayApplyScope as mayApply, notePendingChange, offeredLevels, pendingRevision, scopeChoices, scopeKey, scopeOf,
  setApplyScope, storesIn,
} from "../lib/apply-scope";
import { type PackOutcome, toastPackOutcome } from "../lib/country-pack";
import { copiedMenu } from "../lib/copied-menu";
import { countryName } from "../lib/setting-source";
import { menuUnknown, previewPair, publishPair } from "../lib/pending-calls";
import { screenHref, type ScreenId, screenIdAtPath, screenPathOf } from "../state/screens";
import { actingAdmin, storeId, storeName, tenantId } from "../state/session";
import { Drawer } from "./kit";
import { ChangeList } from "./pending/ChangeList";
import { PendingSettings } from "./pending/SettingsReview";
import { toast } from "./Toast";
import { Banner, Button } from "./ui";
import { chainStores } from "../lib/registry";

const NODE_NAME: Record<PendingNode, MessageKey> = {
  locale: "pending.node.locale",
  store_profile: "pending.node.store_profile",
  capabilities: "pending.node.capabilities",
  tax: "pending.node.tax",
  menu: "pending.node.menu",
  channels: "pending.node.channels",
  tender: "pending.node.tender",
  qr: "settings.nodes.node.qr",
  vendors: "settings.nodes.node.vendors",
  origins: "settings.nodes.node.origins",
  settings: "pending.node.settings",
  reason_codes: "pending.node.reason_codes",
  inventory: "pending.node.inventory",
  floor: "pending.node.floor",
  permissions: "pending.node.permissions",
};


/** The bar's calls: the client's, the saved drafts' (ADR-0331), and a setting saved unpublished. */
const calls = {
  ...api, previewDraft, listConfigDrafts, saveSetting,
  publishConfigDraft: (tenant: string, store: string, node: string) => publishConfigDraft(tenant, store, node),
};
/**
 * What the locales applied did to their countries' pack settings, once for the whole Áp dụng rather
 * than once per store: one store's in full, several stores' as counts.
 */
function toastPacks(packs: readonly PackOutcome[]): void {
  if (packs.length === 1) {
    toastPackOutcome(packs[0] ?? null);
    return;
  }
  const failed = packs.filter((row) => "failure" in row).length;
  const filled = packs.filter((row) => "fill" in row && row.fill.filled.length > 0).length;
  if (filled > 0) {
    toast.ok(t("pending.packFilled", { count: filled }));
  }
  if (failed > 0) {
    toast.error(t("pending.packFailed", { count: failed }));
  }
}

/** Applies `pairs`, then says how many applied and what the locales did to their countries' packs. */
async function applyAndSay(tenant: string, pairs: readonly PendingPair[]): Promise<PairOutcome[]> {
  // The country registry is one read per Áp dụng, not one per store whose locale applies.
  let countries: ReturnType<typeof api.listCountries> | undefined;
  const packs: PackOutcome[] = [];
  const applyCalls = { ...calls, listCountries: () => (countries ??= api.listCountries()) };
  const done = await applyPending(pairs, (node, store) => publishPair(applyCalls, tenant, node, store, (o) => packs.push(o)), apiMessage);
  const applied = done.filter((row) => row.outcome === "applied").length;
  toast.ok(t("pending.result", { applied, left: done.length - applied }));
  toastPacks(packs);
  return done;
}

/** A pending node in words, as the bar names it ("Kênh bán"). */
export function pendingNodeName(node: PendingNode): string {
  return t(NODE_NAME[node]);
}

/** The screens that edit configuration, where the bar is shown even with nothing pending. */
const CONFIG_SCREENS: readonly ScreenId[] = [
  "storeHub", "openStore", "catalog", "taxRates", "fees", "settings", "settingsArea",
  "floor", "stations", "people", "reasonCodes", "inventory", "config",
];

/** Whether the screen at `path` edits configuration. */
const onConfigScreen = (path: string) => CONFIG_SCREENS.includes(screenIdAtPath(screenPathOf(path)) as ScreenId);

/** Why `pair` was not applied in the last Áp dụng, in words, or `null`. */
function refusalOf(outcomes: readonly PairOutcome[], pair: PendingPair): string | null {
  const found = outcomes.find((row) => row.pair.node === pair.node && row.pair.storeId === pair.storeId);
  if (found?.outcome === "refused") {
    return found.reason;
  }
  return found?.outcome === "waiting" ? t("pending.waitsFor", { node: t(NODE_NAME[found.waitsFor]) }) : null;
}

/** Asks before the page is left while a menu copied for a new store waits: it lives in this page only. */
function useLeaveGuard(pairs: () => readonly PendingPair[]): void {
  const guard = (event: BeforeUnloadEvent) => {
    if (pairs().some((pair) => pair.node === "menu" && copiedMenu(pair.storeId) !== undefined)) {
      event.preventDefault();
    }
  };
  window.addEventListener("beforeunload", guard);
  onCleanup(() => window.removeEventListener("beforeunload", guard));
}

/** What a check of one scope found, and how many stores that scope holds. */
type Found = PendingCheck & {
  readonly asked: string;
  readonly total: number;
  /** How many of them have a menu node that names no menu (ADR-0267 decision 4). */
  readonly menuMissing: number;
};

/** What the check could not say: the stores beyond its bound, and the dry runs without an answer. */
function partOf(found: Found | null): string {
  if (found === null) {
    return "";
  }
  return [
    found.total > found.stores.length ? t("pending.partStores", { checked: found.stores.length, total: found.total }) : "",
    found.failed > 0 ? t("pending.partFailed", { count: found.failed }) : "",
  ]
    .filter((sentence) => sentence !== "")
    .join(" ");
}

/** That stores still hold the reason list HQ emptied, or `null`: a fact to know, not a failed check. */
const heldReasons = (found: Found | null) => (found?.reasonsHeld ? t("pending.reasonsHeld", { count: found.reasonsHeld }) : null);

/** The check of what is pending at `targets`, the stores of the scope chosen in the bar. */
function createCheck(targets: () => readonly string[]) {
  const [found, setFound] = createSignal<Found | null>(null);
  let newest = 0;
  const check = async () => {
    const mine = ++newest;
    const wanted = () => mine === newest;
    const tenant = tenantId();
    const asked = [tenant, scopeKey(applyScope()), storeId()].join();
    // What was found for another scope is not this one's to show, or to apply.
    if (!tenant || !mayApply() || found()?.asked !== asked) {
      setFound(null);
    }
    if (!tenant || !mayApply()) {
      return;
    }
    const total = targets().length;
    const checked = await findPending(targets(), (at) => listConfigDrafts(tenant, at), (node, at) => previewPair(calls, tenant, node, at), wanted);
    const unknown = await bounded(checked.stores, PREVIEW_CONCURRENCY, (at) => menuUnknown(calls, tenant, at), wanted);
    // A newer check, of this scope or another, has the answer; an older one stops asking.
    if (wanted()) {
      setFound({ ...checked, asked, total, menuMissing: unknown.filter(Boolean).length });
    }
  };
  onCleanup(() => (newest += 1));
  return { found, check };
}

export function PendingBar() {
  const location = useLocation();
  const [open, setOpen] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [outcomes, setOutcomes] = createSignal<PairOutcome[]>([]);
  // The chain's stores, brands, groups and countries, read once per chain, to resolve a scope to its
  // stores. Countries that cannot be read cost the country choices, not the bar.
  const [registry] = createResource(
    () => (tenantId() && mayApply() ? tenantId() : null),
    // A read that fails leaves the scope at the store in context, rather than failing the bar.
    async (tenant) => {
      try {
        const [stores, brands, groups, places] = await Promise.all([
          chainStores(api, tenant), api.listBrands(tenant), api.listStoreGroups(tenant),
          countryPlaces(tenant).catch(() => NO_COUNTRY_PLACES),
        ]);
        return { stores, brands, groups, places };
      } catch {
        return { stores: [], brands: [], groups: [], places: NO_COUNTRY_PLACES };
      }
    },
  );
  const targets = () =>
    storesIn(applyScope(), storeId(), registry()?.stores ?? [], registry()?.groups ?? [], registry()?.places.located ?? []);
  const nameOf = (id: string) => registry()?.stores.find((row) => row.store_id === id)?.name ?? storeName();

  const { found, check } = createCheck(targets);
  const pairs = () => found()?.pairs ?? [];
  // Re-checked when the scope, the store or the screen changes: a screen left is usually a change saved.
  createEffect(
    on([tenantId, storeId, applyScope, () => registry(), () => location.pathname, () => actingAdmin()?.role, pendingRevision], () => void check()),
  );
  useLeaveGuard(pairs);

  const applyAll = async () => {
    setBusy(true);
    const tenant = tenantId();
    const done = await applyAndSay(tenant, pairs());
    setBusy(false);
    setOutcomes(done);
    await check();
    if (done.some((row) => row.pair.node === "settings" && row.outcome === "applied")) {
      notePendingChange();
    }
    if (done.every((row) => row.outcome === "applied")) {
      setOpen(false);
    }
  };

  return (
    <Show when={mayApply() && tenantId() && (pairs().length > 0 || onConfigScreen(location.pathname))}>
      <BarRow found={found()} openReview={() => setOpen(true)} registry={registry()} />
      <Drawer
        open={open()}
        title={t("pending.title")}
        closeLabel={t("action.close")}
        onClose={() => setOpen(false)}
        asks={false}
        footer={
          <>
            <Button variant="secondary" onClick={() => setOpen(false)}>
              {t("action.cancel")}
            </Button>
            <Button data-step="applyAll" disabled={busy()} onClick={() => void applyAll()}>
              {t("pending.apply")}
            </Button>
          </>
        }
      >
        <p class="mb-3 text-sm text-ink-muted">{t("pending.hint")}</p>
        <Show when={partOf(found())}>{(part) => <div class="mb-3"><Banner tone="danger" message={part()} /></div>}</Show>
        <Show when={heldReasons(found())}>{(held) => <p class="mb-3 text-sm text-ink-muted">{held()}</p>}</Show>
        <PendingSettings tenant={tenantId()} pairs={pairs()} registry={registry()} storeName={nameOf} onApplied={notePendingChange} />
        <ChangeList
          tenant={tenantId()}
          pairs={pairs()}
          nodeName={(pair) => t(NODE_NAME[pair.node])}
          storeName={nameOf}
          refusal={(pair) => refusalOf(outcomes(), pair)}
          onChanged={() => void check()}
        />
      </Drawer>
    </Show>
  );
}

/** The scope, what is pending in it, and where the menu is applied: one row of fixed height, which wraps on a phone so that Review is never cut off. */
function BarRow(props: {
  /** `null` while the first check of this scope runs. */
  found: Found | null;
  openReview: () => void;
  registry: { brands: Brand[]; groups: StoreGroup[]; places: CountryPlaces } | undefined;
}) {
  const count = () => props.found?.pairs.length ?? 0;
  return (
    <div
      data-testid="pending-bar"
      class="flex min-h-10 shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-line bg-surface-raised px-4 py-1 text-sm md:h-10 md:flex-nowrap md:overflow-hidden md:whitespace-nowrap md:px-6 md:py-0"
    >
      <label class="flex items-center gap-2 text-ink-muted">
        {t("pending.scope")}
        <select
          value={scopeKey(applyScope())}
          onChange={(event) => setApplyScope(scopeOf(event.currentTarget.value))}
          class="h-8 rounded-token border border-line bg-surface px-2 text-ink"
        >
          <For
            each={scopeChoices(storeName(), props.registry?.brands ?? [], props.registry?.groups ?? [], {
              store: (name) => t("pending.scopeStore", { name }),
              all: t("pending.scopeAll"),
              brand: (name) => t("pending.scopeBrand", { name }),
              country: (code) => t("pending.scopeCountry", { name: countryName(code) }),
              group: (name) => t("pending.scopeGroup", { name }),
            }, props.registry?.places.countries ?? [], offeredLevels())}
          >
            {(choice) => <option value={choice.value}>{choice.label}</option>}
          </For>
        </select>
      </label>
      <Show when={count() > 0} fallback={<Show when={props.found === null || (partOf(props.found) === "" && heldReasons(props.found) === null)}><span role="status" class="text-ink-muted"><Show when={props.found} fallback={t("pending.checking")}><span data-outcome="nothing-pending">{t("pending.none")}</span></Show></span></Show>}>
        {/* The count alone is announced when it changes, not the picker beside it with every scope in it. */}
        <span role="status" class="text-ink">
          <span aria-hidden="true" class="text-danger">● </span>
          {t("pending.count", { count: count() })}
        </span>
        <button type="button" class="text-ink underline" data-step="openReview" onClick={() => props.openReview()}>
          {t("pending.review")}
        </button>
      </Show>
      <Show when={partOf(props.found)}>
        {(part) => (
          <span role="status" class="min-w-0 truncate text-danger" title={part()} data-testid="pending-part">
            {part()}
          </span>
        )}
      </Show>
      <Show when={heldReasons(props.found)}>
        {(held) => (
          <span role="status" class="min-w-0 truncate text-ink-muted" title={held()} data-testid="pending-reasons-held">
            {held()}
          </span>
        )}
      </Show>
      {/* A store whose menu node names no menu has its menu applied once on the Menu screen (ADR-0267). */}
      <Show when={props.found?.menuMissing}>
        <a href={screenHref("catalog", tenantId(), "")} class="text-ink-muted underline" data-testid="pending-menu">
          {t("pending.menuElsewhere", { count: props.found?.menuMissing ?? 0 })}
        </a>
      </Show>
    </div>
  );
}
