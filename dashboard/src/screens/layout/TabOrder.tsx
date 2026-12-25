// The order of the screen tabs (ADR-0312 decision 1): the till shows a level of display categories in
// the order set here, dragged or moved with the arrow buttons, as the flowing buttons are. The top
// level is the till's row of tabs; a category that holds others orders its own children. Each move
// writes the new `sort` of every category it shifts, conditional on the version it was read at, and
// reaches the stores with the menu, through the Áp dụng bar, like the rest of this tab.

import { createMemo, createSignal, Show } from "solid-js";

import { api } from "../../api/client";
import type { DisplayCategory } from "../../api/schemas";
import { t } from "../../i18n";
import { errorMessage, isStale } from "../catalog/shared";
import { parentsWithChildren, reordered, siblings } from "../../lib/tab-order";
import { Card, SelectField } from "../../components/ui";
import { ReorderList } from "../../components/kit";
import { toast } from "../../components/Toast";

export function TabOrder(props: {
  tenant: string;
  categories: readonly DisplayCategory[];
  busy: boolean;
  onChanged: () => Promise<unknown>;
}) {
  const [parent, setParent] = createSignal("");
  const [writing, setWriting] = createSignal(false);
  const order = createMemo(() => siblings(props.categories, parent() === "" ? null : parent()));
  const levels = createMemo(() => [
    { value: "", label: t("layout.tabOrder.top") },
    ...parentsWithChildren(props.categories).map((row) => ({
      value: row.display_category_id,
      label: t("layout.tabOrder.under", { name: row.name }),
    })),
  ]);

  const move = async (from: number, to: number) => {
    const writes = reordered(order(), from, to);
    if (writes.length === 0) {
      return;
    }
    setWriting(true);
    try {
      for (const { row, sort } of writes) {
        await api.updateDisplayCategory(row.display_category_id, props.tenant, {
          name: row.name,
          status: row.status,
          parentId: row.parent_display_category_id ?? null,
          sort,
        }, row.etag);
      }
    } catch (caught) {
      // A stale copy is replaced by the reload below; say so rather than the cloud's refusal.
      toast.error(isStale(caught) ? t("layout.tabOrder.stale") : errorMessage(caught));
    } finally {
      await props.onChanged();
      setWriting(false);
    }
  };

  return (
    <Card title={t("layout.tabOrder.title")}>
      <p class="mb-3 text-sm text-ink-muted">{t("layout.tabOrder.hint")}</p>
      <Show when={levels().length > 1}>
        <div class="mb-3">
          <SelectField label={t("layout.tabOrder.level")} value={parent()} options={levels()} onChange={setParent} />
        </div>
      </Show>
      <Show when={order().length > 1} fallback={<p class="text-sm text-ink-muted">{t("layout.tabOrder.empty")}</p>}>
        <ReorderList
          items={order()}
          itemKey={(row) => row.display_category_id}
          upLabel={(row) => t("layout.moveUp", { name: row.name })}
          downLabel={(row) => t("layout.moveDown", { name: row.name })}
          onReorder={(from, to) => {
            if (!props.busy && !writing()) void move(from, to);
          }}
          renderItem={(row) => <span class="text-sm text-ink">{row.name}</span>}
        />
      </Show>
    </Card>
  );
}
