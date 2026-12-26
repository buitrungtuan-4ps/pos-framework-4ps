// The register settings in «Xem & áp dụng» (ADR-0323 decisions 3–6, ADR-0326 decision 3): every
// setting saved and not applied at the bar's scope, grouped by the scope it is saved at, old → new,
// who saved it and when, and "Apply this change" on each row (`lib/pending-settings.ts`).
//
// "Apply this change" publishes the settings of the stores the row is pending at, one store at a
// time, with `POST /admin/settings/publish`. That publish compiles every value saved for a store, so
// the row names the other pending settings it makes live too: a publish of only some saved values
// does not exist (ADR-0323, consequences).
//
// Shown only while the review is open, so its reads cost nothing on a screen that never opens it.
// Personal data: the email of the admin who saved a value, as the audit trail already shows it.

import { createEffect, createMemo, createSignal, For, Show } from "solid-js";

import { api } from "../../api/client";
import type { AuditEntry, Brand, EffectiveSetting, SettingDefinition, StoreGroup } from "../../api/schemas";
import { t } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { formatInstant, formatRelativeAge } from "../../lib/format";
import { bounded, type PendingPair, PREVIEW_CONCURRENCY } from "../../lib/pending";
import {
  carriedWith,
  pendingSettingsAt,
  type PendingSetting,
  type ReviewGroup,
  type ReviewRow,
  reviewGroups,
  type SettingSlot,
} from "../../lib/pending-settings";
import { countryName } from "../../lib/setting-source";
import { settingLabel, valueText } from "../../lib/settings-area";
import { toast } from "../Toast";
import { Banner, Button, Skeleton } from "../ui";

/** The calls the review makes, handed in so it is tested without a cloud. */
export type ReviewApi = Pick<
  typeof api,
  "settingsCatalogue" | "previewNode" | "effectiveConfig" | "effectiveSettings" | "listAudit" | "publishSettings"
>;

/** How many audit entries the review reads to name who saved each value. */
const AUTHOR_WINDOW = 200;

/** Reads what each store's settings publish would change, and who saved each value. */
export async function readReview(calls: ReviewApi, tenant: string, stores: readonly string[]): Promise<ReviewGroup[]> {
  const catalogue: readonly SettingDefinition[] = await calls.settingsCatalogue();
  const perStore = await bounded(stores, PREVIEW_CONCURRENCY, async (store): Promise<PendingSetting[]> => {
    const [preview, running, effective] = await Promise.all([
      calls.previewNode(tenant, store, "settings"),
      calls.effectiveConfig(tenant, store),
      calls.effectiveSettings(tenant, store),
    ]);
    return preview.unchanged ? [] : pendingSettingsAt(catalogue, store, preview.diff, running, effective as EffectiveSetting[]);
  });
  // Who saved a value is a courtesy: a trail that cannot be read costs the names, not the review.
  const entries: AuditEntry[] = await calls
    .listAudit({ tenantId: tenant, entityType: "setting", limit: AUTHOR_WINDOW })
    .catch(() => []);
  return reviewGroups(perStore.flat(), entries);
}

/** The names the review says scopes and stores by. */
export type ReviewNames = {
  readonly store: (id: string) => string;
  readonly brand: (id: string) => string;
  readonly group: (id: string) => string;
};

/** Where a value is saved, in words. */
export function slotTitle(slot: SettingSlot, names: ReviewNames): string {
  if (slot === null) {
    return t("pending.settings.slot.default");
  }
  switch (slot.scope) {
    case "SETTING_SCOPE_TENANT":
      return t("pending.settings.slot.tenant");
    case "SETTING_SCOPE_BRAND":
      return t("pending.settings.slot.brand", { name: names.brand(slot.scopeId) });
    case "SETTING_SCOPE_COUNTRY":
      return t("pending.settings.slot.country", { name: countryName(slot.scopeId) });
    case "SETTING_SCOPE_STORE_GROUP":
      return t("pending.settings.slot.group", { name: names.group(slot.scopeId) });
    default:
      return t("pending.settings.slot.store", { name: names.store(slot.scopeId) });
  }
}

/**
 * The review's section in the bar's drawer: drawn when the bar's scope has a pending `settings`
 * pair, with the stores, brands and groups the bar already read to name them.
 */
export function PendingSettings(props: {
  tenant: string;
  pairs: readonly PendingPair[];
  registry: { readonly brands: readonly Brand[]; readonly groups: readonly StoreGroup[] } | undefined;
  storeName: (id: string) => string;
  onApplied: () => void;
}) {
  const stores = createMemo(
    () => props.pairs.filter((pair) => pair.node === "settings").map((pair) => pair.storeId),
    [],
    { equals: (a, b) => a.join() === b.join() },
  );
  // The last change applied here, said once every store took it: the step gate's outcome.
  const [applied, setApplied] = createSignal<string | null>(null);
  const names: ReviewNames = {
    store: (id) => props.storeName(id),
    brand: (id) => props.registry?.brands.find((row) => row.brand_id === id)?.name ?? id,
    group: (id) => props.registry?.groups.find((row) => row.group_id === id)?.name ?? id,
  };
  const onApplied = (setting: string | null) => {
    setApplied(setting);
    props.onApplied();
  };
  return (
    <>
      <Show when={applied()}>
        {(setting) => (
          <p role="status" class="mb-3 text-sm text-ink" data-outcome="setting-applied">
            {t("pending.settings.applied", { setting: setting() })}
          </p>
        )}
      </Show>
      <Show when={stores().length > 0}>
        <SettingsReview tenant={props.tenant} stores={stores()} names={names} onApplied={onApplied} />
      </Show>
    </>
  );
}

const ageOf = (atMs: number) => formatRelativeAge(Math.max(0, (Date.now() - atMs) / 1000));

export function SettingsReview(props: {
  tenant: string;
  /** The stores whose `settings` pair is pending at the bar's scope. */
  stores: readonly string[];
  names: ReviewNames;
  /** Called after an apply, so the bar checks again; with the setting's name when every store took it. */
  onApplied: (applied: string | null) => void;
  calls?: ReviewApi;
}) {
  const calls = () => props.calls ?? api;
  const [groups, setGroups] = createSignal<ReviewGroup[] | null>(null);
  const [failure, setFailure] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  let generation = 0;
  const load = async () => {
    generation += 1;
    const mine = generation;
    try {
      const read = await readReview(calls(), props.tenant, props.stores);
      if (mine === generation) {
        setGroups(read);
        setFailure("");
      }
    } catch (caught) {
      if (mine === generation) {
        setFailure(apiMessage(caught));
      }
    }
  };
  createEffect(() => {
    if (props.tenant && props.stores.length > 0) {
      void load();
    } else {
      setGroups([]);
    }
  });

  /** Publishes the settings of every store `row` is pending at, one at a time. */
  const applyOne = async (row: ReviewRow) => {
    setBusy(true);
    let failed = 0;
    for (const store of row.stores) {
      try {
        const report = await calls().publishSettings(props.tenant, store);
        failed += report.stores.filter((answer) => answer.outcome === "SETTING_PUBLISH_FAILED").length;
      } catch {
        failed += 1;
      }
    }
    setBusy(false);
    if (failed > 0) {
      toast.error(t("pending.settings.notApplied", { count: failed }));
    }
    props.onApplied(failed === 0 ? settingLabel(row.setting) : null);
    await load();
  };

  return (
    <section class="mb-4 flex flex-col gap-3" data-testid="pending-settings" aria-labelledby="pending-settings-title">
      <h3 id="pending-settings-title" class="text-sm font-semibold text-ink">
        {t("pending.settings.title")}
      </h3>
      <p class="text-sm text-ink-muted">{t("pending.settings.carries")}</p>
      <Show when={failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      <Show when={groups()} fallback={<Show when={!failure()}><Skeleton label={t("common.loading")} rows={2} /></Show>}>
        {(read) => (
          <For each={read()} fallback={<p class="text-sm text-ink-muted">{t("pending.settings.none")}</p>}>
            {(group) => (
              <div class="flex flex-col gap-2" data-pending-slot={group.slot === null ? "default" : group.slot.scope}>
                <h4 class="text-sm font-medium text-ink">{slotTitle(group.slot, props.names)}</h4>
                <ul class="flex flex-col gap-2">
                  <For each={group.rows}>
                    {(row) => (
                      <ReviewItem row={row} carried={carriedWith(row, read())} names={props.names} busy={busy()} applyOneSetting={() => void applyOne(row)} />
                    )}
                  </For>
                </ul>
              </div>
            )}
          </For>
        )}
      </Show>
    </section>
  );
}

function ReviewItem(props: {
  row: ReviewRow;
  carried: readonly ReviewRow[];
  names: ReviewNames;
  busy: boolean;
  applyOneSetting: () => void;
}) {
  const row = () => props.row;
  return (
    <li class="flex flex-col gap-1 rounded-token border border-line p-2 text-sm" data-pending-setting={row().setting.setting_key}>
      <span class="font-medium text-ink">{settingLabel(row().setting)}</span>
      <span class="text-ink">
        {t("pending.settings.change", { before: valueText(row().before), after: valueText(row().after) })}
      </span>
      <span class="text-ink-muted">
        {t("pending.settings.at", { stores: row().stores.map((store) => props.names.store(store)).join(", ") })}
      </span>
      <Show when={row().author} fallback={<span class="text-ink-muted">{t("pending.settings.byUnknown")}</span>}>
        {(author) => (
          <>
            <span class="text-ink-muted" title={formatInstant(author().atMs)}>
              {t("pending.settings.by", { who: author().who, age: ageOf(author().atMs) })}
            </span>
            <Show when={author().noticeConfirmed}>
              <span class="text-ink">{t("pending.settings.noticeConfirmed", { who: author().who })}</span>
            </Show>
          </>
        )}
      </Show>
      <Show when={props.carried.length > 0}>
        <span class="text-ink-muted">
          {t("pending.settings.alsoApplies", { list: props.carried.map((other) => settingLabel(other.setting)).join(", ") })}
        </span>
      </Show>
      <div>
        <Button variant="secondary" disabled={props.busy} data-step="applyOneSetting" onClick={() => props.applyOneSetting()}>
          {t("pending.settings.applyOne")}
        </Button>
      </div>
    </li>
  );
}
