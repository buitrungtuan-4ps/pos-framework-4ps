// The order of the option groups on one item (ADR-0291 decision 9): pick an item, drag its groups
// into the order the till asks them in. The order is each group's assignment `sort` for that item, so
// a reorder writes only the groups whose place changed, each with its own `If-Match`.

import { createMemo, createSignal, Show } from "solid-js";

import { api } from "../../api/client";
import type { ModifierGroup } from "../../api/schemas";
import { Card, ComboboxField } from "../../components/ui";
import { ReorderList } from "../../components/kit";
import { toast } from "../../components/Toast";
import { t } from "../../i18n";
import { draftFromGroup, fieldsFromDraft, groupsOnItem, moveRow } from "../../lib/option-groups";
import { tenantId } from "../../state/session";
import type { EditorItem } from "./OptionGroupEditor";
import { errorMessage, isStale } from "./shared";

export function GroupOrder(props: {
  groups: readonly ModifierGroup[];
  items: readonly EditorItem[];
  busy: boolean;
  setBusy: (busy: boolean) => void;
  refetch: () => Promise<unknown>;
}) {
  const [orderItem, setOrderItem] = createSignal("");
  const onItem = createMemo(() => (orderItem() === "" ? [] : groupsOnItem(props.groups, orderItem())));

  const reorderGroupsOnItem = async (from: number, to: number) => {
    const itemId = orderItem();
    const changed = moveRow(onItem(), from, to)
      .map((group, sort) => ({ group, sort }))
      .filter(({ group, sort }) => {
        const current = draftFromGroup(group).assignments.find((row) => row.menuItemId === itemId);
        return current !== undefined && current.sort !== sort;
      });
    props.setBusy(true);
    try {
      for (const { group, sort } of changed) {
        const stored = draftFromGroup(group);
        const fields = fieldsFromDraft({
          ...stored,
          assignments: stored.assignments.map((row) => (row.menuItemId === itemId ? { ...row, sort } : row)),
        });
        await api.updateModifierGroup(
          group.modifier_group_id,
          tenantId(),
          { ...fields, status: group.status },
          group.etag,
        );
      }
      toast.ok(t("optionGroups.orderSaved"));
    } catch (caught) {
      // A stale copy (someone saved a group first) is shown as such; the reload below shows theirs.
      toast.error(isStale(caught) ? t("optionGroups.orderStale") : errorMessage(caught));
    } finally {
      props.setBusy(false);
      await props.refetch();
    }
  };

  return (
    <Card title={t("optionGroups.orderTitle")}>
      <p class="mb-3 text-sm text-ink-muted">{t("optionGroups.orderHint")}</p>
      <ComboboxField
        label={t("optionGroups.orderItem")}
        value={orderItem()}
        options={props.items.map((item) => ({ value: item.menuItemId, label: item.name }))}
        onChange={setOrderItem}
        placeholder={t("optionGroups.orderItemPlaceholder")}
        searchLabel={t("catalog.searchItems")}
        emptyLabel={t("picker.noMatch")}
        disabled={props.busy}
      />
      <Show when={orderItem() !== ""}>
        <div class="mt-3">
          <Show
            when={onItem().length > 0}
            fallback={<p class="text-sm text-ink-muted">{t("optionGroups.orderEmpty")}</p>}
          >
            <ReorderList
              items={onItem()}
              itemKey={(group) => group.modifier_group_id}
              onReorder={(from, to) => void reorderGroupsOnItem(from, to)}
              upLabel={(group) => t("optionGroups.moveUp", { name: group.name })}
              downLabel={(group) => t("optionGroups.moveDown", { name: group.name })}
              renderItem={(group) => <span class="text-ink">{group.name}</span>}
            />
          </Show>
        </div>
      </Show>
    </Card>
  );
}
