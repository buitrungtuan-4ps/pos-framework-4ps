// "Áp dụng cho: … · ● N thay đổi chưa áp dụng → Xem & áp dụng" (ADR-0262 decisions 1–4): what HQ
// changed and has not applied, for the scope chosen here (the store in context, a brand, a group or
// every store), and one Áp dụng that applies it all. The pairs come from the
// cloud's own dry run (`lib/pending.ts`); applying calls the same per-node routes each screen's own
// button calls, in order. Each screen keeps its own Áp dụng.

import { createEffect, createResource, createSignal, For, on, onCleanup, Show } from "solid-js";
import { useLocation } from "@solidjs/router";

import { api } from "../api/client";
import { t, type MessageKey } from "../i18n";
import type { Brand, StoreGroup } from "../api/schemas";
import { apiMessage } from "../lib/errors";
import {
  applyPending,
  findPending,
  type PairOutcome,
  type PendingNode,
  type PendingPair,
} from "../lib/pending";
import { applyScope, scopeChoices, scopeKey, scopeOf, setApplyScope, storesIn } from "../lib/apply-scope";
import { stagedFor } from "../lib/staged";
import { screenHref, type ScreenId, screenIdAtPath, screenPathOf } from "../state/screens";
import { actingAdmin, storeId, storeName, tenantId } from "../state/session";
import { Drawer } from "./kit";
import { toast } from "./Toast";
import { Banner, Button } from "./ui";

const NODE_NAME: Record<PendingNode, MessageKey> = {
  locale: "pending.node.locale",
  store_profile: "pending.node.store_profile",
  capabilities: "pending.node.capabilities",
  tax: "pending.node.tax",
  reason_codes: "pending.node.reason_codes",
  inventory: "pending.node.inventory",
  floor: "pending.node.floor",
  permissions: "pending.node.permissions",
  campaigns: "pending.node.campaigns",
};

/** The nodes whose body only a screen's form holds. */
const STAGED: readonly PendingNode[] = ["locale", "store_profile", "capabilities"];

/** A form-driven node's body for `store`, as its screen's form last held it (`lib/staged.ts`). */
function stagedArgs(node: PendingNode, store: string): unknown {
  return stagedFor(store).find((row) => row.node === node)?.args;
}

/** The same call each node's own screen makes to apply it to one store, with the same body. */
async function publish(node: PendingNode, tenant: string, store: string): Promise<void> {
  const body = stagedArgs(node, store) as never;
  const calls: Record<PendingNode, () => Promise<unknown>> = {
    locale: () => api.publishLocale(tenant, store, body),
    store_profile: () => api.publishStoreProfile(tenant, store, body),
    capabilities: () => api.publishCapabilities(tenant, store, (body as { flags: Record<string, boolean> }).flags),
    tax: () => api.publishTax(tenant, store),
    reason_codes: () => api.publishReasonCodes(tenant, store),
    inventory: () => api.publishInventory(tenant, store),
    floor: () => api.publishFloor(tenant, store),
    permissions: () => api.publishPermissions(tenant, store),
    campaigns: () => api.publishCampaigns(tenant, store),
  };
  await calls[node]();
}

/** The screens that edit configuration, where the bar is shown even with nothing pending. */
const CONFIG_SCREENS: readonly ScreenId[] = [
  "storeHub", "openStore", "catalog", "taxRates", "fees", "campaigns", "storeSettings", "channels", "settings",
  "floor", "stations", "people", "reasonCodes", "inventory", "config",
];

/** Only a role that may apply sees the bar: owner and admin hold console.config.publish. */
function mayApply(): boolean {
  const role = actingAdmin()?.role;
  return role === "owner" || role === "admin";
}

/** Why `pair` was not applied in the last Áp dụng, in words, or `null`. */
function refusalOf(outcomes: readonly PairOutcome[], pair: PendingPair): string | null {
  const found = outcomes.find((row) => row.pair.node === pair.node && row.pair.storeId === pair.storeId);
  if (found?.outcome === "refused") {
    return found.reason;
  }
  return found?.outcome === "waiting" ? t("pending.waitsFor", { node: t(NODE_NAME[found.waitsFor]) }) : null;
}

/**
 * Re-checks a moment after a form's body changes, so typing does not send a dry run per key, and
 * asks before the page is left while a form's edit is pending: it lives in this page only.
 */
function useFormChecks(check: () => Promise<void>, pairs: () => readonly PendingPair[]): void {
  let pause: ReturnType<typeof setTimeout> | undefined;
  createEffect(
    on(
      () => stagedFor(storeId()),
      () => {
        clearTimeout(pause);
        pause = setTimeout(() => void check(), 800);
      },
      { defer: true },
    ),
  );
  const guard = (event: BeforeUnloadEvent) => {
    if (pairs().some((pair) => STAGED.includes(pair.node))) {
      event.preventDefault();
    }
  };
  window.addEventListener("beforeunload", guard);
  onCleanup(() => {
    clearTimeout(pause);
    window.removeEventListener("beforeunload", guard);
  });
}

export function PendingBar() {
  const location = useLocation();
  const [pairs, setPairs] = createSignal<PendingPair[]>([]);
  const [open, setOpen] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [outcomes, setOutcomes] = createSignal<PairOutcome[]>([]);
  // The chain's stores, brands and groups, read once per chain, to resolve a scope to its stores.
  const [registry] = createResource(
    () => (tenantId() && mayApply() ? tenantId() : null),
    // A read that fails leaves the scope at the store in context, rather than failing the bar.
    async (tenant) => {
      try {
        const [stores, brands, groups] = await Promise.all([api.listStores(tenant), api.listBrands(tenant), api.listStoreGroups(tenant)]);
        return { stores, brands, groups };
      } catch {
        return { stores: [], brands: [], groups: [] };
      }
    },
  );
  const targets = () => storesIn(applyScope(), storeId(), registry()?.stores ?? [], registry()?.groups ?? []);
  const nameOf = (id: string) => registry()?.stores.find((row) => row.store_id === id)?.name ?? storeName();

  const check = async () => {
    const tenant = tenantId();
    const asked = scopeKey(applyScope()) + storeId();
    if (!tenant || !mayApply()) {
      setPairs([]);
      return;
    }
    const found = await findPending(targets(), async (node, at) => {
      if (STAGED.includes(node)) {
        const args = stagedArgs(node, at);
        // A form-driven node nobody has open is not known to differ: it is not counted.
        return args === undefined ? { unchanged: true, diff: null } : api.previewNode(tenant, at, node, args);
      }
      return api.previewNode(tenant, at, node);
    });
    // A scope or store switched mid-check answers for the old one; only the newest may write.
    if (tenantId() === tenant && scopeKey(applyScope()) + storeId() === asked) {
      setPairs(found);
    }
  };
  // Re-checked when the scope, the store or the screen changes: a screen left is usually a change saved.
  createEffect(
    on([tenantId, storeId, applyScope, () => registry(), () => location.pathname, () => actingAdmin()?.role], () => void check()),
  );
  useFormChecks(check, pairs);

  const applyAll = async () => {
    setBusy(true);
    const tenant = tenantId();
    const done = await applyPending(pairs(), (node, store) => publish(node, tenant, store), apiMessage);
    setBusy(false);
    setOutcomes(done);
    const applied = done.filter((row) => row.outcome === "applied").length;
    toast.ok(t("pending.result", { applied, left: done.length - applied }));
    await check();
    if (done.every((row) => row.outcome === "applied")) {
      setOpen(false);
    }
  };
  const onConfigScreen = () => CONFIG_SCREENS.includes(screenIdAtPath(screenPathOf(location.pathname)) as ScreenId);

  return (
    <Show when={mayApply() && tenantId() && (pairs().length > 0 || onConfigScreen())}>
      <BarRow count={pairs().length} onReview={() => setOpen(true)} registry={registry()} />
      <Drawer
        open={open()}
        title={t("pending.title")}
        closeLabel={t("action.close")}
        onClose={() => setOpen(false)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setOpen(false)}>
              {t("action.cancel")}
            </Button>
            <Button disabled={busy()} onClick={() => void applyAll()}>
              {t("pending.apply")}
            </Button>
          </>
        }
      >
        <p class="mb-3 text-sm text-ink-muted">{t("pending.hint")}</p>
        <ul class="flex flex-col gap-2" data-testid="pending-list">
          <For each={pairs()}>
            {(pair) => (
              <li class="rounded-token border border-line p-2 text-sm">
                <span class="font-medium text-ink">{t(NODE_NAME[pair.node])}</span>
                <span class="text-ink-muted"> · {nameOf(pair.storeId)} · {t("pending.fields", { count: pair.fields })}</span>
                <Show when={refusalOf(outcomes(), pair)}>
                  {(reason) => (
                    <div class="mt-1">
                      <Banner tone="danger" message={reason()} />
                    </div>
                  )}
                </Show>
              </li>
            )}
          </For>
        </ul>
      </Drawer>
    </Show>
  );
}

/** One row of fixed height: the scope, what is pending in it, and where the menu is applied. */
function BarRow(props: {
  count: number;
  onReview: () => void;
  registry: { brands: Brand[]; groups: StoreGroup[] } | undefined;
}) {
  return (
    <div
      role="status"
      data-testid="pending-bar"
      class="flex h-10 shrink-0 items-center gap-3 overflow-hidden whitespace-nowrap border-b border-line bg-surface-raised px-4 text-sm md:px-6"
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
              group: (name) => t("pending.scopeGroup", { name }),
            })}
          >
            {(choice) => <option value={choice.value}>{choice.label}</option>}
          </For>
        </select>
      </label>
      <Show when={props.count > 0} fallback={<span class="text-ink-muted">{t("pending.none")}</span>}>
        <span class="text-ink">
          <span aria-hidden="true" class="text-danger">● </span>
          {t("pending.count", { count: props.count })}
        </span>
        <button type="button" class="text-accent underline" onClick={() => props.onReview()}>
          {t("pending.review")}
        </button>
      </Show>
      {/* The bar does not carry the menu: nothing records which menu a store runs (ADR-0262). */}
      <a href={screenHref("catalog", tenantId(), "")} class="text-ink-muted underline" data-testid="pending-menu">
        {t("pending.menuElsewhere")}
      </a>
    </div>
  );
}
