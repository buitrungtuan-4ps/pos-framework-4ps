// Event retention (ADR-0145): how many days the store's edge keeps a synced event before it may
// forget it, published on its own as the `retention` node. This was the Store settings screen; in
// step 4.9 its locale and profile forms moved to the Settings area's "Store profile and language"
// group (`settings-area/StoreProfileEditor.tsx`), where they are saved as drafts and applied. What
// is left is not a draft node, so it stays here, under the screen's old address, with a link to the
// group for whoever came for the rest.

import { createSignal, Show } from "solid-js";

import { api } from "../api/client";
import type { Json } from "../api/types";
import { PublishBar, StickyActions } from "../components/kit";
import { toast } from "../components/Toast";
import { Banner, Card, NumberField, PageHeader } from "../components/ui";
import { t } from "../i18n";
import { apiMessage } from "../lib/errors";
import { usePublishedNodes } from "../lib/published";
import { describePublish } from "../lib/publish-copy";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { createSeededForm } from "../lib/seeded-form";
import { storeId, storeName, tenantId } from "../state/session";
import { MovedToSettings } from "./settings-area/NodeGroup";

/** The edge's event retention bounds and default (ADR-0145), as the cloud enforces them. */
const MIN_EVENT_LOG_DAYS = 30;
const MAX_EVENT_LOG_DAYS = 3650;
const DEFAULT_EVENT_LOG_DAYS = 90;

/** Whether the edge and the cloud take `days` as it is typed. */
function takesDays(days: number | null): days is number {
  return days !== null && Number.isInteger(days) && days >= MIN_EVENT_LOG_DAYS && days <= MAX_EVENT_LOG_DAYS;
}

/** The published `retention.event_log_days`, or `null` when the tree holds no number there. */
function publishedDays(effective: Json | null): number | null {
  const retention = effective !== null && typeof effective === "object" && !Array.isArray(effective) ? effective["retention"] : null;
  const days = retention !== null && typeof retention === "object" && !Array.isArray(retention) ? retention?.["event_log_days"] : null;
  return typeof days === "number" && Number.isFinite(days) ? days : null;
}

export function StoreSettings() {
  // Wrapped, so a store that has published nothing is told from one that could not be read.
  const read = createAdminResource(async (tenant, store) => (store ? { effective: await api.effectiveConfig(tenant, store) } : null), {
    scope: "tenant",
  });
  const published = usePublishedNodes();
  const landed = () => read.value() !== null;
  // Kept as typed and checked before it is published: a number put right on every key turned 180
  // into 3080.
  const eventLogDays = createSeededForm<number | null>(() => publishedDays(read.value()?.effective ?? null) ?? DEFAULT_EVENT_LOG_DAYS, landed);
  const [busy, setBusy] = createSignal(false);
  const publishRetention = async () => {
    const days = eventLogDays.value();
    if (!takesDays(days)) {
      return;
    }
    setBusy(true);
    try {
      await api.publishRetention(tenantId(), storeId(), days);
      eventLogDays.saved();
      toast.ok(t("storeSettings.retentionPublished", { store: storeName() }));
      await published.refresh();
    } catch (caught) {
      toast.error(apiMessage(caught));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div>
      <PageHeader title={t("storeSettings.title")} description={t("storeSettings.description")} />
      <MovedToSettings group="store" />
      <RequireContext need="store">
        <Card title={t("storeSettings.retention")}>
          <Show when={failureOf(read)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <p class="mb-4 max-w-2xl text-sm text-ink-muted">{t("storeSettings.retentionHint")}</p>
          {/* Not drawn until the store's own number is known: the default over a failed read could be
              published over it. */}
          <Show when={landed()}>
            <div class="grid max-w-xl gap-4">
              <NumberField
                label={t("storeSettings.eventLogDays")}
                value={eventLogDays.value()}
                onChange={eventLogDays.set}
                min={MIN_EVENT_LOG_DAYS}
                max={MAX_EVENT_LOG_DAYS}
                hint={t("storeSettings.eventLogDaysHint")}
              />
              <StickyActions>
                <PublishBar
                  label={t("storeSettings.retention")}
                  publishedAtMs={published.publishedAtMs("retention")}
                  describe={describePublish}
                  publishLabel={t("storeSettings.publishRetention")}
                  busy={busy()}
                  disabled={!takesDays(eventLogDays.value())}
                  disabledReason={t("settings.range", { min: String(MIN_EVENT_LOG_DAYS), max: String(MAX_EVENT_LOG_DAYS) })}
                  onPublish={() => void publishRetention()}
                />
              </StickyActions>
            </div>
          </Show>
        </Card>
      </RequireContext>
    </div>
  );
}
