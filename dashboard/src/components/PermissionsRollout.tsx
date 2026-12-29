// "Kiểm tra quyền từng người" on People (ADR-0272): how many of the chain's stores do not check each
// person's permissions yet, how many of those are ready to move, and the list of them. Each store
// opens its readiness panel in place (`PermissionsReadiness.tsx`), where it is moved or paused.
//
// The count comes from `GET /admin/people/readiness`, which judges each store as the store read
// does: it compares roles with the permission catalogue and nothing else, never what anybody did at
// the till, and names no person.

import { createEffect, createSignal, For, on, Show } from "solid-js";

import { api } from "../api/client";
import { tenantPermissionsReadiness } from "../api/permissions-switch";
import type { TenantPermissionsReadiness } from "../api/schemas";
import { t } from "../i18n";
import { LOADING, type Panel, panelOf } from "../lib/panel";
import { PermissionsReadinessPanel } from "./PermissionsReadiness";
import { Banner, Button, Card, Skeleton, StatusBadge } from "./ui";
import { chainStores } from "../lib/registry";

interface Rollout {
  readonly count: TenantPermissionsReadiness;
  readonly names: ReadonlyMap<string, string>;
}

async function readRollout(tenant: string): Promise<Rollout> {
  const [count, stores] = await Promise.all([tenantPermissionsReadiness(tenant), chainStores(api, tenant)]);
  return { count, names: new Map(stores.map((store) => [store.store_id.toUpperCase(), store.name])) };
}

/** The summary line: every store checks, or how many do not and how many of those are ready. */
function summary(count: TenantPermissionsReadiness): string {
  if (count.not_checking === 0) return t("rollout.allChecking", { stores: count.stores });
  return t("rollout.notChecking", { count: count.not_checking, stores: count.stores, ready: count.ready });
}

/** The chain's stores that do not check each person's permissions yet, read whenever the chain changes. */
export function PermissionsRollout(props: { tenant: string }) {
  const [panel, setPanel] = createSignal<Panel<Rollout> | null>(null);
  const [open, setOpen] = createSignal("");
  const [reloads, setReloads] = createSignal(0);
  createEffect(
    on(
      () => [props.tenant, reloads()] as const,
      ([tenant]) => {
        if (!tenant) return setPanel(null);
        setPanel(LOADING);
        void panelOf(readRollout(tenant), setPanel);
      },
    ),
  );
  const loaded = () => {
    const current = panel();
    return current?.state === "ready" ? current.value : null;
  };
  const failure = () => {
    const current = panel();
    return current?.state === "failed" ? current.message : "";
  };
  return (
    <Card
      title={t("rollout.title")}
      actions={
        <Button variant="ghost" onClick={() => setReloads((count) => count + 1)}>
          {t("rollout.refresh")}
        </Button>
      }
    >
      <Show when={panel()?.state === "loading"}>
        <Skeleton label={t("common.loading")} rows={2} />
      </Show>
      <Show when={failure()}>{(reason) => <Banner tone="danger" message={t("rollout.unread", { reason: reason() })} />}</Show>
      <Show when={loaded()}>
        {(rollout) => (
          <div class="flex flex-col gap-3" data-testid="permissions-rollout">
            <p role="status" class="text-sm text-ink">
              {summary(rollout().count)}{" "}
              <Show when={rollout().count.not_checking > 0}>
                <a class="text-accent underline" href="#permissions-rollout-list">
                  {t("rollout.seeList")}
                </a>
              </Show>
            </p>
            <p class="text-xs text-ink-muted">{t("rollout.hint")}</p>
            <ul id="permissions-rollout-list" class="flex flex-col gap-2">
              <For each={rollout().count.not_checking_stores}>
                {(store) => (
                  <li class="flex flex-col gap-2 rounded-token border border-line px-3 py-2">
                    <div class="flex flex-wrap items-center justify-between gap-2">
                      <span class="text-sm font-medium text-ink">
                        {rollout().names.get(store.store_id.toUpperCase()) ?? store.store_id}
                      </span>
                      <div class="flex items-center gap-2">
                        <StatusBadge
                          tone={store.ready ? "active" : "neutral"}
                          label={store.ready ? t("rollout.ready") : t("rollout.notReady")}
                        />
                        <Button variant="ghost" onClick={() => setOpen(open() === store.store_id ? "" : store.store_id)}>
                          {open() === store.store_id ? t("rollout.close") : t("rollout.open")}
                        </Button>
                      </div>
                    </div>
                    <Show when={open() === store.store_id}>
                      <PermissionsReadinessPanel tenant={props.tenant} store={store.store_id} />
                    </Show>
                  </li>
                )}
              </For>
            </ul>
          </div>
        )}
      </Show>
    </Card>
  );
}
