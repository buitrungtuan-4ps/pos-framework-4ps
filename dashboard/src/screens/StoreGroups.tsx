// Store groups ([ADR-0122](../../../docs/adr/0122-a-store-group-is-a-delivery-cohort.md)), on the
// authoring kit ([ADR-0121](../../../docs/adr/0121-one-way-to-author-an-entity.md)).
//
// # What this screen is for
//
// Which stores are in a group, and nothing else (UX Phase 5, ux-hq #9). A group is a cohort you
// push configuration to: the airport branches on a reduced menu, the shops on one tax registration,
// the pilots that take a change first. It is not the brand: a store belongs to exactly one brand and
// to any number of groups.
//
// Pushing to a group is done in one place, **Đợt phát hành** (`Releases.tsx`), whose target is a
// group or a picked list of stores; each group's row links there with the group chosen. The batch
// publishes this screen used to run are still readable here, as the history they are.
//
// Everything here is operational metadata: cohort names, store ids, and what a publish did. No
// customer or employee identifier passes through this screen.

import { createSignal, For, Show } from "solid-js";

import { api } from "../api/client";
import { type MessageKey, t } from "../i18n";
import { apiMessage, withStaleReload } from "../lib/errors";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { RELEASE_GROUP_PARAM } from "../lib/publish-copy";
import { screenHref } from "../state/screens";
import { tenantId } from "../state/session";
import {
  Banner,
  Button,
  Card,
  MultiComboboxField,
  PageHeader,
  StatusBadge,
  TextField,
} from "../components/ui";
import {
  type Column,
  DataTable,
  EmptyState,
  FormPanel,
  RowActions,
  TechnicalDetails,
} from "../components/kit";
import { createEditForm, formField } from "../lib/edit-form";
import { useEntityCrud } from "../lib/entity-crud";
import { toast } from "../components/Toast";
import type { ConfigBatchReport, StoreGroup, BatchOutcome } from "../api/schemas";
import { technicalColumn } from "../components/technical-column";
import { chainStores } from "../lib/registry";

/** How each outcome is drawn. `skipped` is neutral on purpose: it is not a failure. */
const OUTCOME_TONE: Record<BatchOutcome, "active" | "archived" | "danger"> = {
  applied: "active",
  skipped: "archived",
  failed: "danger",
};

const OUTCOME_LABEL: Record<BatchOutcome, MessageKey> = {
  applied: "storeGroups.outcome.applied",
  skipped: "storeGroups.outcome.skipped",
  failed: "storeGroups.outcome.failed",
};

export function StoreGroups() {
  // The cohorts and the store registry as one state: a group is a list of store ids, and a table
  // that got the groups but not the registry names its members in ULIDs.
  const cohorts = createAdminResource(
    async (tenant) => {
      const [groups, stores] = await Promise.all([
        api.listStoreGroups(tenant),
        chainStores(api, tenant),
      ]);
      return { groups, stores };
    },
    { scope: "tenant" },
  );
  const rows = () => cohorts.value()?.groups ?? null;
  const stores = () => cohorts.value()?.stores ?? [];
  const [error, setError] = createSignal("");

  // Three independent lifecycles (ADR-0121 §3), so editing a cohort's name does not grey out the
  // membership editor.
  const editor = useEntityCrud<StoreGroup>();
  const membership = useEntityCrud<StoreGroup>();
  const history = useEntityCrud<StoreGroup>();

  const [name, setName] = createSignal("");
  const [members, setMembers] = createSignal<string[]>([]);
  const [batches, setBatches] = createSignal<ConfigBatchReport[]>([]);


  const nameForm = createEditForm(editor, [formField<StoreGroup, string>("storeGroups.name", name, setName, (row) => row.name)]);
  const memberForm = createEditForm(membership, [formField<StoreGroup, string[]>("storeGroups.members", members, setMembers, (row) => [...row.store_ids], (ids) => ids.map(storeName).join(", "))]);
  const conditional = <T,>(form: typeof nameForm, write: () => Promise<T>) =>
    withStaleReload(write, form.reload(cohorts.refetch, rows, (row) => row.group_id), t("storeGroups.stale"));

  const storeName = (id: string) => stores().find((row) => row.store_id === id)?.name ?? id;

  const storeOptions = () =>
    stores()
      .filter((row) => row.status === "active")
      .map((row) => ({ value: row.store_id, label: row.name, keywords: [row.store_id] }));

  const openCreate = () => {
    setName("");
    editor.create();
  };

  const save = () => {
    const label = name().trim();
    if (!label) {
      editor.refuse(t("storeGroups.nameRequired"));
      return;
    }
    const subject = editor.subject();
    void editor
      .run(() =>
        conditional(nameForm, () =>
          subject
            ? api.updateStoreGroup(
                tenantId(),
                subject.group_id,
                { name: label, status: subject.status },
                subject.etag,
              )
            : api.createStoreGroup(tenantId(), label),
        ),
      )
      .then((saved) => {
        if (saved) {
          toast.ok(t("storeGroups.saved"));
          void cohorts.refetch();
        }
      });
  };

  const saveMembers = () => {
    const subject = membership.subject();
    if (!subject) {
      return;
    }
    // A store that joins or leaves a group some assignment names is published its staff at once
    // (ADR-0158); one whose publish failed keeps its old roster until it is published again.
    let failed = 0;
    void membership
      .run(async () => {
        const saved = await conditional(memberForm, () =>
          api.setStoreGroupMembers(tenantId(), subject.group_id, members(), subject.etag),
        );
        failed = (saved.stores ?? []).filter(
          (row) => row.outcome === "PERMISSIONS_PUBLISH_FAILED",
        ).length;
      })
      .then((saved) => {
        if (saved) {
          toast.ok(t("storeGroups.membersSaved", { count: String(members().length) }));
          if (failed > 0) {
            toast.error(t("people.publishFailedStores", { count: failed }));
          }
          void cohorts.refetch();
        }
      });
  };

  /** Archive or restore in place — a field, so it goes through the same version check. */
  const setStanding = (row: StoreGroup, active: boolean) => {
    void editor
      .run(() =>
        conditional(nameForm, () =>
          api.updateStoreGroup(
            tenantId(),
            row.group_id,
            { name: row.name, status: active ? "active" : "archived" },
            row.etag,
          ),
        ),
      )
      .then((saved) => {
        if (saved) {
          toast.ok(active ? t("storeGroups.restored") : t("storeGroups.archived"));
          void cohorts.refetch();
        } else {
          setError(editor.error());
          toast.error(editor.error());
        }
      });
  };

  const openHistory = (row: StoreGroup) => {
    setBatches([]);
    history.edit(row);
    void api
      .listStoreGroupBatches(tenantId(), row.group_id)
      .then(setBatches)
      .catch((caught: unknown) => {
        const message = apiMessage(caught);
        setError(message);
        toast.error(message);
      });
  };

  const columns = (): Column<StoreGroup>[] => [
    {
      key: "name",
      header: t("storeGroups.name"),
      cell: (row) => row.name,
      sortValue: (row) => row.name,
    },
    {
      key: "members",
      header: t("storeGroups.members"),
      cell: (row) => (
        <div>
          <div>{t("storeGroups.memberCount", { count: String(row.store_ids.length) })}</div>
          <Show when={row.store_ids.length > 0}>
            <div class="text-sm text-ink-muted">
              {row.store_ids
                .slice(0, 3)
                .map((id) => storeName(id))
                .join(", ")}
              {row.store_ids.length > 3 ? "…" : ""}
            </div>
          </Show>
        </div>
      ),
      sortValue: (row) => row.store_ids.length,
    },
    {
      key: "standing",
      header: t("storeGroups.standing"),
      cell: (row) => (
        <StatusBadge
          tone={row.status === "active" ? "active" : "archived"}
          label={row.status === "active" ? t("storeGroups.active") : t("storeGroups.archived")}
        />
      ),
    },
    technicalColumn((row) => row.group_id, t("storeGroups.id")),
  ];

  const reportRows = (shown: ConfigBatchReport) => (
    <div class="flex flex-col gap-2">
      <p class="text-sm text-ink">
        {t("storeGroups.reportSummary", {
          node: shown.node,
          applied: String(shown.applied),
          skipped: String(shown.skipped),
          failed: String(shown.failed),
        })}
      </p>
      <ul class="flex flex-col gap-1">
        <For each={shown.results}>
          {(row) => (
            <li class="flex flex-wrap items-center gap-2 rounded-token border border-line bg-surface-raised px-3 py-2">
              <StatusBadge
                tone={OUTCOME_TONE[row.outcome]}
                label={t(OUTCOME_LABEL[row.outcome])}
              />
              <span class="text-sm text-ink">{storeName(row.store_id)}</span>
              <Show when={row.detail}>
                {(detail) => <span class="text-sm text-ink-muted">{detail()}</span>}
              </Show>
              <Show when={row.config_version_id}>
                {(version) => (
                  <TechnicalDetails label={t("common.technicalDetails")}>
                    {version()}
                  </TechnicalDetails>
                )}
              </Show>
            </li>
          )}
        </For>
      </ul>
    </div>
  );

  return (
    <div>
      <PageHeader title={t("storeGroups.title")} description={t("storeGroups.description")} />
      <RequireContext need="tenant">
        <Card
          title={t("storeGroups.list")}
          actions={
            <div class="flex gap-2">
              <Button onClick={openCreate}>{t("storeGroups.new")}</Button>
            </div>
          }
        >
          <p class="mb-3 text-sm text-ink-muted">{t("storeGroups.listHint")}</p>
          {/* Two failures, two banners: the read's refusal is not the operator's to correct. */}
          <Show when={failureOf(cohorts)}>
            {(message) => <Banner tone="danger" message={message()} />}
          </Show>
          <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Show when={rows()}>
            {(loaded) => (
              <DataTable
                columns={columns()}
                rows={loaded()}
                searchText={(row) => row.name}
                pageSize={12}
                empty={
                  <EmptyState
                    title={t("storeGroups.empty")}
                    description={t("storeGroups.emptyHint")}
                  />
                }
                actionsHeader={t("common.actions")}
                actions={(row) => (
                  <RowActions label={t("common.actions")}>
                    <Button
                      size="sm"
                      class="justify-start"
                      variant="ghost" onClick={() => nameForm.open(row)}
                    >
                      {t("action.edit")}
                    </Button>
                    <Button
                      size="sm"
                      class="justify-start"
                      variant="ghost" onClick={() => memberForm.open(row)}
                    >
                      {t("storeGroups.editMembers")}
                    </Button>
                    <a
                      class="min-h-touch inline-flex items-center rounded-token px-3 text-sm text-ink transition-colors hover:bg-surface-sunken"
                      href={`${screenHref("releases", tenantId(), "")}?${RELEASE_GROUP_PARAM}=${encodeURIComponent(row.group_id)}`}
                    >
                      {t("storeGroups.pushInRelease")}
                    </a>
                    <Button
                      size="sm"
                      class="justify-start"
                      variant="ghost" onClick={() => openHistory(row)}
                    >
                      {t("storeGroups.history")}
                    </Button>
                    <Button
                      size="sm"
                      class="justify-start"
                      variant="ghost"
                      onClick={() => setStanding(row, row.status !== "active")}
                    >
                      {row.status === "active"
                        ? t("storeGroups.archive")
                        : t("storeGroups.restore")}
                    </Button>
                  </RowActions>
                )}
              />
            )}
          </Show>
        </Card>

        <FormPanel
          crud={editor}
          createTitle={t("storeGroups.new")}
          editTitle={t("storeGroups.edit")}
          submitLabel={t("action.save")}
          onSubmit={save}
          dirty={() => name() !== ""}
        >
          <div class="flex flex-col gap-4">
            <TextField
              label={t("storeGroups.name")}
              value={name()}
              onInput={setName}
              placeholder={t("storeGroups.namePlaceholder")}
            />
            <p class="text-sm text-ink-muted">{t("storeGroups.nameHint")}</p>
          </div>
        </FormPanel>

        <FormPanel
          crud={membership}
          createTitle={t("storeGroups.editMembers")}
          editTitle={t("storeGroups.editMembers")}
          submitLabel={t("action.save")}
          onSubmit={saveMembers}
          dirty={() => members().length > 0}
        >
          <div class="flex flex-col gap-4">
            <MultiComboboxField
              label={t("storeGroups.members")}
              values={members()}
              options={storeOptions()}
              onChange={setMembers}
              searchLabel={t("storeGroups.searchStores")}
              emptyLabel={t("picker.noMatch")}
              removeLabel={t("picker.remove")}
              hint={t("storeGroups.membersHint")}
            />
          </div>
        </FormPanel>

        <FormPanel
          crud={history}
          createTitle={t("storeGroups.history")}
          editTitle={t("storeGroups.history")}
          submitLabel={t("action.close")}
          onSubmit={() => history.close()}
          dirty={() => false}
        >
          <div class="flex flex-col gap-4">
            <p class="text-sm text-ink-muted">{t("storeGroups.historyHint")}</p>
            <Show
              when={batches().length > 0}
              fallback={<p class="text-sm text-ink-muted">{t("storeGroups.noBatches")}</p>}
            >
              <For each={batches()}>
                {(batch) => (
                  <div class="border-t border-line pt-3">{reportRows(batch)}</div>
                )}
              </For>
            </Show>
          </div>
        </FormPanel>
      </RequireContext>
    </div>
  );
}
