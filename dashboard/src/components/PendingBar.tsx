// "● N thay đổi chưa áp dụng → Xem & áp dụng" (ADR-0262 decisions 1–3): what HQ changed for the store
// in context and has not applied, and one Áp dụng that applies it all. The pairs come from the
// cloud's own dry run (`lib/pending.ts`); applying calls the same per-node routes each screen's own
// button calls, in order. Each screen keeps its own Áp dụng.

import { createEffect, createSignal, For, on, Show } from "solid-js";
import { useLocation } from "@solidjs/router";

import { api } from "../api/client";
import { t, type MessageKey } from "../i18n";
import { apiMessage } from "../lib/errors";
import {
  applyPending,
  findPending,
  type PairOutcome,
  type PendingNode,
  type PendingPair,
} from "../lib/pending";
import { actingAdmin, storeId, storeName, tenantId } from "../state/session";
import { Drawer } from "./kit";
import { toast } from "./Toast";
import { Banner, Button } from "./ui";

const NODE_NAME: Record<PendingNode, MessageKey> = {
  tax: "pending.node.tax",
  reason_codes: "pending.node.reason_codes",
  inventory: "pending.node.inventory",
  floor: "pending.node.floor",
  permissions: "pending.node.permissions",
  campaigns: "pending.node.campaigns",
};

/** The same call each node's own screen makes to apply it to one store. */
async function publish(node: PendingNode, tenant: string, store: string): Promise<void> {
  const calls: Record<PendingNode, () => Promise<unknown>> = {
    tax: () => api.publishTax(tenant, store),
    reason_codes: () => api.publishReasonCodes(tenant, store),
    inventory: () => api.publishInventory(tenant, store),
    floor: () => api.publishFloor(tenant, store),
    permissions: () => api.publishPermissions(tenant, store),
    campaigns: () => api.publishCampaigns(tenant, store),
  };
  await calls[node]();
}

/** Only a role that may apply sees the bar: owner and admin hold console.config.publish. */
function mayApply(): boolean {
  const role = actingAdmin()?.role;
  return role === "owner" || role === "admin";
}

export function PendingBar() {
  const location = useLocation();
  const [pairs, setPairs] = createSignal<PendingPair[]>([]);
  const [open, setOpen] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [outcomes, setOutcomes] = createSignal<PairOutcome[]>([]);

  const check = async () => {
    const tenant = tenantId();
    const store = storeId();
    if (!tenant || !store || !mayApply()) {
      setPairs([]);
      return;
    }
    const found = await findPending([store], async (node, at) => api.previewNode(tenant, at, node));
    // A store switched mid-check answers for the old store; only the newest context may write.
    if (tenantId() === tenant && storeId() === store) {
      setPairs(found);
    }
  };
  // Re-checked when the store or the screen changes: a screen left is usually a change saved.
  createEffect(on([tenantId, storeId, () => location.pathname, () => actingAdmin()?.role], () => void check()));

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

  const refusal = (pair: PendingPair) => {
    const found = outcomes().find((row) => row.pair.node === pair.node && row.pair.storeId === pair.storeId);
    if (found?.outcome === "refused") {
      return found.reason;
    }
    return found?.outcome === "waiting" ? t("pending.waitsFor", { node: t(NODE_NAME[found.waitsFor]) }) : null;
  };

  return (
    <Show when={pairs().length > 0}>
      <div
        role="status"
        data-testid="pending-bar"
        class="flex h-10 shrink-0 items-center gap-3 overflow-hidden whitespace-nowrap border-b border-line bg-surface-raised px-4 text-sm md:px-6"
      >
        <span class="text-ink">
          <span aria-hidden="true" class="text-danger">● </span>
          {t("pending.count", { count: pairs().length, store: storeName() })}
        </span>
        <button type="button" class="text-accent underline" onClick={() => setOpen(true)}>
          {t("pending.review")}
        </button>
      </div>
      <Drawer
        open={open()}
        title={t("pending.title", { store: storeName() })}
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
                <span class="text-ink-muted"> · {t("pending.fields", { count: pair.fields })}</span>
                <Show when={refusal(pair)}>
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
