// How long the name and the staff code of somebody who has left are kept (ADR-0362 decision 3), on
// People: the setting `people.archived_kept_days`, which only an owner may write. The card says it is
// off until a period is set, and counts whom a typed period would mask before it can be saved, because
// masking cannot be undone. It recommends no number: the period is the tenant's and their Data
// Protection contact's to choose.

import { createEffect, createMemo, createSignal, on, Show } from "solid-js";

import { api } from "../../api/client";
import { countLeavers } from "../../api/leavers";
import { ConfirmDialog } from "../../components/kit";
import { toast } from "../../components/Toast";
import { Banner, Button, Card, NumberField, Skeleton } from "../../components/ui";
import { t } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { LOADING, type Panel, panelOf } from "../../lib/panel";
import { useUnsaved } from "../../lib/unsaved";

const KEY = "people.archived_kept_days";
const TENANT_SCOPE = "SETTING_SCOPE_TENANT";
/** The register's bounds; `0` is off. */
const MOST_DAYS = 36_500;

/** The period the tenant has set, in days; `0` for none. */
async function readPeriod(tenant: string): Promise<number> {
  const written = (await api.listSettingValues(tenant)).find(
    (row) => row.setting_key === KEY && row.scope === TENANT_SCOPE,
  )?.value;
  return typeof written === "number" ? written : 0;
}

/** The period that runs, the one typed, and how many people the typed one would mask. */
function createPeriod(tenantOf: () => string) {
  const [period, setPeriod] = createSignal<Panel<number> | null>(null);
  const [draft, setDraft] = createSignal<number | null>(null);
  const [count, setCount] = createSignal<Panel<number> | null>(null);

  createEffect(
    on(
      tenantOf,
      (tenant) => {
        setDraft(null);
        setPeriod(LOADING);
        void panelOf(readPeriod(tenant), (read) => tenant === tenantOf() && setPeriod(read));
      },
    ),
  );

  const running = () => {
    const read = period();
    return read?.state === "ready" ? read.value : null;
  };
  const takes = (days: number) => Number.isInteger(days) && days >= 0 && days <= MOST_DAYS;
  /** The typed period, when it is one the setting takes and not the one that runs. */
  const typed = createMemo(() => {
    const days = draft();
    return days !== null && takes(days) && days !== running() ? days : null;
  });
  useUnsaved(() => typed() !== null);

  // Counted for the number as it stands once typing pauses; an answer for an earlier one is dropped.
  createEffect(
    on(typed, (days) => {
      setCount(null);
      if (days === null || days === 0) return;
      setCount(LOADING);
      const tenant = tenantOf();
      setTimeout(() => {
        if (typed() !== days || tenant !== tenantOf()) return;
        const answer = countLeavers(tenant, days).then((read) => read.would_mask);
        void panelOf(answer, (read) => typed() === days && setCount(read));
      }, 300);
    }),
  );
  const counted = () => {
    const read = count();
    return read?.state === "ready" ? read.value : null;
  };

  const saved = (days: number) => {
    setPeriod({ state: "ready", value: days });
    setDraft(null);
  };
  return { period, running, draft, setDraft, typed, count, counted, saved };
}

const failure = (read: Panel<number> | null) => (read?.state === "failed" ? read.message : "");

export function KeptNames(props: { readonly tenant: string }) {
  const { period, running, draft, setDraft, typed, count, counted, saved } = createPeriod(() => props.tenant);
  const [asking, setAsking] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal("");
  const save = async () => {
    const days = typed();
    if (days === null) return;
    setBusy(true);
    setError("");
    try {
      await api.putSetting(props.tenant, KEY, TENANT_SCOPE, props.tenant, days);
      saved(days);
      toast.ok(t("people.kept.saved"));
    } catch (caught) {
      setError(apiMessage(caught));
    } finally {
      setAsking(false);
      setBusy(false);
    }
  };

  return (
    <Card title={t("people.kept.title")}>
      <Show when={failure(period())}>{(reason) => <Banner tone="danger" message={reason()} />}</Show>
      <Show when={period()?.state === "loading"}>
        <Skeleton label={t("common.loading")} rows={2} />
      </Show>
      <Show when={running() !== null}>
        <div class="flex max-w-measure flex-col gap-3" data-testid="kept-names">
          <p class="text-sm font-medium text-ink" data-kept-state>
            {running() ? t("people.kept.on", { days: running() ?? 0 }) : t("people.kept.off")}
          </p>
          <p class="text-sm text-ink-muted">{t("people.kept.about")}</p>
          <div class="max-w-xs">
            <NumberField
              label={t("people.kept.days")}
              hint={t("people.kept.hint")}
              value={draft() ?? running()}
              onChange={setDraft}
              min={0}
              max={MOST_DAYS}
              step={1}
              disabled={busy()}
            />
          </div>
          <p role="status" class="text-sm text-ink">
            <Show when={count()?.state === "loading"}>{t("people.kept.counting")}</Show>
            <Show when={counted() !== null}>{t("people.kept.would", { count: counted() ?? 0 })}</Show>
          </p>
          <Show when={failure(count()) || error()}>{(reason) => <Banner tone="danger" message={reason()} />}</Show>
          <Show when={typed() !== null}>
            <div>
              {/* Turning it off masks nobody, so it is saved at once; a period waits for its count. */}
              <Button
                disabled={busy() || (typed() !== 0 && counted() === null)}
                onClick={() => (typed() === 0 ? void save() : setAsking(true))}
              >
                {t("action.save")}
              </Button>
            </div>
          </Show>
        </div>
      </Show>
      <ConfirmDialog
        open={asking()}
        title={t("people.kept.confirmTitle", { days: typed() ?? 0 })}
        message={t("people.kept.confirmMessage", { count: counted() ?? 0 })}
        confirmLabel={t("action.save")}
        cancelLabel={t("action.cancel")}
        closeLabel={t("action.close")}
        danger
        busy={busy()}
        onConfirm={() => void save()}
        onCancel={() => setAsking(false)}
      />
    </Card>
  );
}
