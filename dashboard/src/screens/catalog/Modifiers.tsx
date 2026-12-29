// The Modifiers sub-screen (ADR-0082, Track F3; ADR-0291): option groups. A group is a rule (how
// many a guest must and may pick), its options and the items it is attached to; since ADR-0291 each
// option carries its own price mode, preselection and quantity limit, and each attached item may set
// its own minimum, maximum and per-option overrides — so one "Size" group serves every pizza and no
// item or group is copied to vary a price.
//
// The list is a searchable `DataTable`; one drawer creates and edits a group (`OptionGroupEditor`),
// showing what each option comes to on a preview menu and channel. A second card puts the groups on
// one item in the order the till shows them, by dragging. Archive and restore keep the group's rows:
// they send none of its ADR-0291 fields, which the cloud reads as "keep". A price that takes money
// off needs `console.catalog.negative_option_price` (ADR-0301), which Owner and Admin hold: Save stops
// before sending one set without it, naming the permission, as the cloud's refusal would.

import { createEffect, createMemo, createSignal, on, Show } from "solid-js";

import { api } from "../../api/client";
import { modifierGroupBody } from "../../api/option-group-body";
import type { ModifierGroup } from "../../api/schemas";
import { t } from "../../i18n";
import { ArchiveButton } from "../../components/archive-button";
import { toggleArchived } from "../../lib/archive";
import { createAdminResource, failureOf } from "../../lib/resource";
import { useStartingCurrency } from "../../lib/starting-currency";
import { actingAdmin, storeId, tenantId } from "../../state/session";
import { Banner, Button, Card, SelectField } from "../../components/ui";
import { type Column, DataTable, Drawer, EmptyState } from "../../components/kit";
import { toast } from "../../components/Toast";
import { Waiting } from "../../components/Region";
import { SALES_CHANNELS, channelLabel } from "../../lib/channels";
import {
  draftFromGroup,
  draftGap,
  fieldsFromDraft,
  type GroupDraft,
  newGroupDraft,
  NEGATIVE_OPTION_PRICE_PERMISSION,
  setsNegativePrice,
} from "../../lib/option-groups";
import { youNeed } from "../../lib/api-words";
import { GroupOrder } from "./GroupOrder";
import { OptionGroupEditor } from "./OptionGroupEditor";
import { MOST_DRAFT_ITEMS, type QuoteDraftsRequest } from "../../api/quote";
import { createDraftQuote, type DraftQuote } from "../../lib/draft-quote";
import { errorMessage, isStale, StatusCell } from "./shared";

/** What the preview box says under its pickers: what is missing, that it is pricing, or a refusal. */
function noteFor(store: boolean, attached: boolean, quote: DraftQuote): string {
  if (!store) {
    return t("preview.chooseStore");
  }
  if (!attached) {
    return t("preview.attachFirst");
  }
  return quote.error() ?? (quote.pricing() ? t("preview.pricing") : t("optionGroups.previewHint"));
}

// console.catalog.negative_option_price → owner/admin (ADR-0301); the cloud re-checks.
const mayTakeMoneyOff = () => ["owner", "admin"].includes(actingAdmin()?.role ?? "");

/** The group being edited as stored, which a price that takes money off is kept from; `null` if new. */
const storedOf = (target: { group: ModifierGroup | null } | null): GroupDraft | null =>
  target?.group ? draftFromGroup(target.group) : null;

/** Why `draft` cannot be saved over `stored`, in words, or `null`; the cloud's answer is final. */
function saveRefusal(draft: GroupDraft, stored: GroupDraft | null): string | null {
  const gap = draftGap(draft);
  if (gap !== null) {
    return "index" in gap ? t(gap.key, { row: gap.index + 1 }) : t(gap.key);
  }
  return !mayTakeMoneyOff() && setsNegativePrice(draft, stored) ? youNeed(NEGATIVE_OPTION_PRICE_PERMISSION) : null;
}

export function CatalogModifiers() {
  // Groups, the item master and the menus as one state. A group's options are item ids, so a table
  // drawn from groups that arrived without items shows ULIDs where product names belong.
  const catalogue = createAdminResource(
    async (tenant) => {
      const [groups, items, menus] = await Promise.all([
        api.listModifierGroups(tenant),
        api.listItems(tenant),
        api.listMenus(tenant),
      ]);
      return { groups, items, menus: menus.filter((menu) => menu.status === "active") };
    },
    { scope: "tenant" },
  );
  const groups = () => catalogue.value()?.groups ?? null;
  const items = () => catalogue.value()?.items ?? [];
  const menus = () => catalogue.value()?.menus ?? [];

  const editorItems = createMemo(() =>
    items().map((item) => ({
      menuItemId: item.menu_item_id,
      name: item.name,
      keywords: Object.values(item.name_translations),
    })),
  );

  // The preview: what each option comes to on one menu and channel. The compiled menu is the record.
  const chainCurrency = useStartingCurrency();
  const [previewMenu, setPreviewMenu] = createSignal("");
  const [previewChannel, setPreviewChannel] = createSignal<string>("SALES_CHANNEL_DINE_IN");
  createEffect(on(menus, (loaded) => previewMenu() === "" && loaded[0] !== undefined && setPreviewMenu(loaded[0].menu_id)));

  // Write-in-flight only; the read's refusal is `failureOf` below.
  const [busy, setBusy] = createSignal(false);
  // The drawer: `null` closed, `{ group: null }` a new group, else the group being edited.
  const [open, setOpen] = createSignal<{ group: ModifierGroup | null } | null>(null);
  const [draft, setDraft] = createSignal<GroupDraft>(newGroupDraft());
  // What the draft comes to on each item it is on, priced by POS Cloud through `pos-core` as the
  // operator types (#1650): the store at the top of the console supplies the tax table.
  const quote = createDraftQuote(() => {
    const target = open();
    const items = draft().assignments.map((row) => row.menuItemId).slice(0, MOST_DRAFT_ITEMS);
    if (target === null || previewMenu() === "" || storeId() === "" || items.length === 0) {
      return null;
    }
    return {
      tenant_id: tenantId(),
      store_id: storeId(),
      menu_id: previewMenu(),
      sales_channel: previewChannel() as QuoteDraftsRequest["sales_channel"],
      menu_item_ids: items,
      draft_modifier_group: {
        ...(target.group === null ? {} : { modifier_group_id: target.group.modifier_group_id }),
        group: modifierGroupBody(tenantId(), fieldsFromDraft(draft())) as never,
      },
    };
  });
  const previewNote = () => noteFor(storeId() !== "", draft().assignments.length > 0, quote);
  // The last group saved, named above the table until the next save: a group changes nothing at a
  // store until its menu is applied, and the line says so.
  const [lastSaved, setLastSaved] = createSignal<string | null>(null);

  const openCreateGroup = () => {
    setDraft(newGroupDraft());
    setOpen({ group: null });
  };
  const openEditGroup = (group: ModifierGroup) => {
    setDraft(draftFromGroup(group));
    setOpen({ group });
  };

  const saveGroup = async () => {
    const current = draft();
    const refusal = saveRefusal(current, storedOf(open()));
    if (refusal !== null) {
      return toast.error(refusal);
    }
    const target = open();
    if (target === null) {
      return;
    }
    const fields = fieldsFromDraft(current);
    setBusy(true);
    try {
      if (target.group === null) {
        await api.createModifierGroup(tenantId(), fields);
        toast.ok(t("catalog.modifierGroupCreated"));
      } else {
        await api.updateModifierGroup(
          target.group.modifier_group_id,
          tenantId(),
          { ...fields, status: target.group.status },
          target.group.etag,
        );
        toast.ok(t("catalog.modifierGroupSaved"));
      }
      setLastSaved(fields.name);
      setOpen(null);
      await catalogue.refetch();
    } catch (caught) {
      toast.error(errorMessage(caught));
      // A stale copy is recovered by reloading, so the reader sees what actually changed.
      if (isStale(caught)) {
        await catalogue.refetch();
      }
    } finally {
      setBusy(false);
    }
  };

  const writeStatus = async (group: ModifierGroup, status: "active" | "archived"): Promise<ModifierGroup | null> => {
    setBusy(true);
    try {
      // The rule and lists re-ship as they are; the ADR-0291 fields are left out, so they are kept.
      const saved = await api.updateModifierGroup(
        group.modifier_group_id,
        tenantId(),
        {
          name: group.name,
          minSelect: group.min_select,
          maxSelect: group.max_select,
          memberItemIds: group.member_item_ids,
          attachedItemIds: group.attached_item_ids,
          status,
        },
        group.etag,
      );
      await catalogue.refetch();
      return saved;
    } catch (caught) {
      toast.error(errorMessage(caught));
      if (isStale(caught)) {
        await catalogue.refetch();
      }
      return null;
    } finally {
      setBusy(false);
    }
  };

  const toggleArchive = (group: ModifierGroup) =>
    toggleArchived(group, writeStatus, {
      archived: t("catalog.modifierGroupArchived"),
      restored: t("catalog.modifierGroupRestored"),
    });

  const columns = (): Column<ModifierGroup>[] => [
    {
      key: "name",
      header: t("catalog.name"),
      sortValue: (row) => row.name,
      cell: (row) => row.name,
    },
    {
      key: "rule",
      header: t("catalog.groupRule"),
      cell: (row) => `${row.min_select}–${row.max_select}`,
    },
    {
      key: "members",
      header: t("catalog.groupMembers"),
      sortValue: (row) => row.member_item_ids.length,
      cell: (row) => row.member_item_ids.length,
    },
    {
      key: "attached",
      header: t("catalog.groupAttached"),
      sortValue: (row) => row.attached_item_ids.length,
      cell: (row) => row.attached_item_ids.length,
    },
    {
      key: "status",
      header: t("catalog.status"),
      sortValue: (row) => row.status,
      cell: (row) => <StatusCell status={row.status} />,
    },
  ];

  return (
    <div class="flex flex-col gap-6">
      {/* A refusal is its own state, not an empty table (D5). */}
      <Show when={failureOf(catalogue)}>
        {(message) => <Banner tone="danger" message={message()} />}
      </Show>

      <Card
        title={t("catalog.modifierGroups")}
        actions={
          <div class="flex flex-wrap gap-2">
            <Button disabled={busy()} onClick={openCreateGroup}>
              {t("action.create")}
            </Button>
          </div>
        }
      >
        <p class="mb-3 text-sm text-ink-muted">{t("optionGroups.hint")}</p>
        <Show when={lastSaved()}>
          {(name) => (
            <p class="mb-3 text-sm text-ink" role="status" data-outcome="option-group-saved">
              {t("optionGroups.savedApplyHint", { name: name() })}
            </p>
          )}
        </Show>
        <Show
          when={groups()}
          fallback={<Waiting of={catalogue} />}
        >
          {(loaded) => (
            <DataTable
              columns={columns()}
              rows={loaded()}
              searchText={(row) => row.name}
              pageSize={12}
              empty={<EmptyState title={t("catalog.modifierGroupsEmpty")} />}
              actionsHeader={t("common.actions")}
              actions={(row) => (
                <div class="flex flex-wrap gap-2">
                  <Button
                    variant="secondary"
                    disabled={busy()}
                    data-step="openEditGroup"
                    onClick={() => openEditGroup(row)}
                  >
                    {t("action.edit")}
                  </Button>
                  <ArchiveButton row={row} busy={busy()} onToggle={() => void toggleArchive(row)} />
                </div>
              )}
            />
          )}
        </Show>
      </Card>

      <GroupOrder
        groups={groups() ?? []}
        items={editorItems()}
        busy={busy()}
        setBusy={setBusy}
        refetch={() => catalogue.refetch()}
      />

      <Drawer
        open={open() !== null}
        title={open()?.group?.name ?? t("catalog.createGroup")}
        closeLabel={t("action.close")}
        onClose={() => setOpen(null)}
        footer={
          <>
            <Button variant="secondary" onClick={() => setOpen(null)}>
              {t("action.cancel")}
            </Button>
            <Button disabled={busy()} data-step="saveGroup" onClick={() => void saveGroup()}>
              {open()?.group === null ? t("action.create") : t("action.save")}
            </Button>
          </>
        }
      >
        <div class="flex flex-col gap-4">
          <div class="grid grid-cols-2 gap-4 rounded-token border border-line p-2">
            <SelectField
              label={t("optionGroups.previewMenu")}
              value={previewMenu()}
              options={menus().map((menu) => ({ value: menu.menu_id, label: menu.name }))}
              onChange={setPreviewMenu}
              placeholder={menus().length === 0 ? t("optionGroups.previewNoMenu") : undefined}
            />
            <SelectField
              label={t("optionGroups.previewChannel")}
              value={previewChannel()}
              options={SALES_CHANNELS.map((channel) => ({ value: channel, label: channelLabel(channel) }))}
              onChange={setPreviewChannel}
            />
            <p class="col-span-2 whitespace-pre-line text-xs text-ink-muted" data-preview="note">
              {previewNote()}
            </p>
          </div>
          <OptionGroupEditor
            draft={draft()}
            onChange={setDraft}
            items={editorItems()}
            preview={quote.view()}
            moneyOff={{ may: mayTakeMoneyOff(), stored: storedOf(open()) }}
            currency={quote.view()?.items.find((item) => item.base_unit_price)?.base_unit_price?.currency_code ?? chainCurrency()}
          />
        </div>
      </Drawer>
    </div>
  );
}
