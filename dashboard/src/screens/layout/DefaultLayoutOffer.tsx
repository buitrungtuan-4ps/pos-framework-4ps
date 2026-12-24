// "Tạo bố cục mặc định từ nhóm món" (UX Phase 5, ux-hq #14): offered on a channel with no buttons.
// It says what it would make — how many screen tabs and buttons — before making anything, then
// writes them as authoring (`lib/default-layout.ts`). Nothing reaches a store until the menu is
// applied through the Áp dụng bar, which the closing note says.

import { createSignal, Show } from "solid-js";

import { api } from "../../api/client";
import type { DisplayCategory } from "../../api/schemas";
import { t } from "../../i18n";
import { CHANNEL_LABEL, type KnownSalesChannel } from "../../lib/channels";
import { type DefaultLayoutPlan, planDefaultLayout, writeDefaultLayout } from "../../lib/default-layout";
import { apiMessage } from "../../lib/errors";
import { Banner, Button } from "../../components/ui";
import { ConfirmDialog } from "../../components/kit";
import { toast } from "../../components/Toast";

export function DefaultLayoutOffer(props: {
  tenant: string;
  channel: KnownSalesChannel;
  displayCategories: readonly DisplayCategory[];
  onWritten: () => void;
}) {
  const [plan, setPlan] = createSignal<DefaultLayoutPlan | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [failure, setFailure] = createSignal("");

  /** Reads the item groups and items, and asks before writing anything. */
  const offerDefault = async () => {
    setFailure("");
    setBusy(true);
    try {
      const [groups, items] = await Promise.all([
        api.listItemCategories(props.tenant),
        api.listItems(props.tenant),
      ]);
      const planned = planDefaultLayout(groups, items, t("layout.defaultOtherTab"));
      if (planned.buttons.length === 0) {
        setFailure(t("layout.defaultNothing"));
        return;
      }
      setPlan(planned);
    } catch (caught) {
      setFailure(apiMessage(caught));
    } finally {
      setBusy(false);
    }
  };

  const writeDefault = async () => {
    const planned = plan();
    if (!planned) {
      return;
    }
    setBusy(true);
    try {
      const written = await writeDefaultLayout(
        props.tenant,
        props.channel,
        planned,
        props.displayCategories,
      );
      // A toast, because the offer leaves the screen once the channel has buttons.
      toast.ok(
        t("layout.defaultDone", { tabs: String(written.tabs), buttons: String(written.buttons) }),
      );
    } catch (caught) {
      setFailure(apiMessage(caught));
    } finally {
      setPlan(null);
      setBusy(false);
      props.onWritten();
    }
  };

  return (
    <div class="flex flex-col gap-2 rounded-token border border-line bg-surface-raised p-3">
      <p class="text-sm text-ink">{t("layout.defaultBody", { channel: t(CHANNEL_LABEL[props.channel]) })}</p>
      <div>
        <Button disabled={busy()} onClick={() => void offerDefault()}>
          {t("layout.defaultAction")}
        </Button>
      </div>
      <Show when={failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      <ConfirmDialog
        open={plan() !== null}
        title={t("layout.defaultAction")}
        message={t("layout.defaultConfirm", {
          tabs: String(plan()?.tabs.length ?? 0),
          buttons: String(plan()?.buttons.length ?? 0),
          channel: t(CHANNEL_LABEL[props.channel]),
        })}
        confirmLabel={t("action.create")}
        cancelLabel={t("action.cancel")}
        closeLabel={t("action.close")}
        busy={busy()}
        onConfirm={() => void writeDefault()}
        onCancel={() => setPlan(null)}
      />
    </div>
  );
}
