// Stores & brands management (ADR-0065, WS-C), on the authoring kit
// ([ADR-0121](../../../docs/adr/0121-one-way-to-author-an-entity.md)). The operator's place to give
// the backfilled placeholder stores (`Store 01J9…`) real names, create new stores and brands, and
// archive/restore — all by name, no ULID typed. Tenant-scoped to the picker's context.
//
// This is the screen the owner reported: it used to end in two permanently-visible cards, "Create
// store" and "Create brand", occupying the bottom half of the page whether or not anyone wanted to
// create anything. Both are now `FormPanel`s behind an Add button in the header of the list they add
// to, which is Stage 4 item 15 of `docs/cloud-admin-ux-plan.md`, four months after it was recorded
// as delivered.
//
// Three things changed beyond moving the forms, each because the kit made the better shape the
// easy one:
//
//   * **Renaming opens the panel** instead of swapping a raw `<input>` into the table cell. The cell
//     input had no `FormField`, so a refused rename had nowhere to appear.
//   * **A store's brand is part of the same save as its name.** It used to be a `<select>` in the
//     cell that fired a write on `change` — a single mis-click silently reassigned a shop, with no
//     confirmation and no undo.
//   * **Stores and brands hold separate lifecycles**, so saving a brand no longer disables the
//     stores table. That was one shared `busy()` across every button on the screen.

import { createSignal, For, Show } from "solid-js";
import { A } from "@solidjs/router";

import { api } from "../api/client";
import { t } from "../i18n";
import { createEditForm, formField } from "../lib/edit-form";
import { type EntityCrud, useEntityCrud } from "../lib/entity-crud";
import {
  RECOVERY,
  type Recovery,
} from "../lib/handoff";
import { failureOf } from "../lib/resource";
import { onScopedContext, RequireContext } from "../lib/scoped";
import { createServerTable } from "../lib/server-table";
import { tenantId } from "../state/session";
import { screenHref } from "../state/screens";
import {
  Banner,
  Button,
  Card,
  PageHeader,
  SelectField,
  Skeleton,
  StatusBadge,
  TextField,
} from "../components/ui";
import {
  type Column,
  ConfirmDialog,
  DataTable,
  Drawer,
  EmptyState,
  FormPanel,
  RowActions,
  TechnicalDetails,
} from "../components/kit";
import { HandoffFiles } from "../components/HandoffFiles";
import { toast } from "../components/Toast";
import { chainStores, forgetStores } from "../lib/registry";
import { apiMessage, withStaleReload } from "../lib/errors";
import type { Brand, CreateApiKeyResponse, Store, Tenant } from "../api/schemas";
import { technicalColumn } from "../components/technical-column";

/** The page of stores on screen, and every store for the one act that needs them. */
function createStorePages() {
  // No `rowKey`: an open form compares the row it opened with the row as it now is.
  const table = createServerTable<Store>((tenant, page, filter) => api.listStoresPage(tenant, page, filter));
  /** Reads the page again, and has the rest of the console read the chain's stores anew. */
  const reload = async () => {
    forgetStores();
    await table.resource.refetch();
  };
  // Another admin's new name can have moved the row an open form is about to another page.
  let every: readonly Store[] = [];
  const newest = async () => {
    await reload();
    every = await chainStores(api, tenantId());
  };
  return { table, reload, newest, every: () => every };
}

export function Stores() {
  const { table, reload: loadStores, newest, every } = createStorePages();
  const [brands, setBrands] = createSignal<Brand[]>([]);
  // The tenant in context, read back from the registry so this screen holds its current name,
  // status, and the version any rename must present (production-readiness O2).
  const [tenant, setTenant] = createSignal<Tenant | null>(null);
  const [error, setError] = createSignal("");

  // One lifecycle per entity type, not one per screen (ADR-0121 §3). The tenant block gets one too:
  // it never opens a `FormPanel` — a single-record settings row is not a list, and a panel over one
  // field would be ceremony — but it uses `confirming` for the archive and `run` for the rename, so
  // its busy state is its own.
  const storeCrud = useEntityCrud<Store>();
  const brandCrud = useEntityCrud<Brand>();
  const tenantCrud = useEntityCrud<Tenant>();

  // The panel's draft fields. Seeded when a panel opens, read when it submits.
  const [storeName, setStoreName] = createSignal("");
  const [storeBrand, setStoreBrand] = createSignal("");
  const [brandName, setBrandName] = createSignal("");
  const [tenantName, setTenantName] = createSignal("");

  const load = async () => {
    setError("");
    try {
      const [loadedBrands, loadedTenants] = await Promise.all([api.listBrands(tenantId()), api.listTenants()]);
      setBrands(loadedBrands);
      // The list is every tenant the super-admin can see; this screen is scoped to one, so it keeps
      // the row for the context and ignores the rest.
      const inContext = loadedTenants.find((row) => row.tenant_id === tenantId()) ?? null;
      // A name typed here outlives a reload of its own organisation, so a refused rename is not lost.
      if (inContext?.tenant_id !== tenant()?.tenant_id || tenantName() === (tenant()?.name ?? "")) {
        setTenantName(inContext?.name ?? "");
      }
      setTenant(inContext);
    } catch (caught) {
      const message = apiMessage(caught);
      setError(message);
      toast.error(message);
    }
  };

  /** Reads everything on the screen again, which a write may have changed. */
  const reloadAll = () => Promise.all([load(), loadStores()]).then(() => undefined);

  // Load on open and whenever the tenant changes — never with an empty context (F0).
  onScopedContext("tenant", () => void load());

  /**
   * Wraps a write so a stale refusal reloads the table and comes back saying so.
   *
   * A `412` means somebody else saved this row while the form was open (ADR-0094). The refusal is
   * re-thrown (reworded) so `crud.run` still keeps the form open with the message beside the
   * refreshed table — which is the whole reason `run` does not close on failure.
   */
  const conditional = <T,>(write: () => Promise<T>, reload: () => Promise<string | void> = reloadAll) =>
    withStaleReload(write, reload, t("stores.stale"));
  const storeForm = createEditForm(storeCrud, [
    formField<Store, string>("stores.name", storeName, setStoreName, (row) => row.name),
    formField<Store, string>("stores.brand", storeBrand, setStoreBrand, (row) => row.brand_id ?? "", (id) => brands().find((brand) => brand.brand_id === id)?.name ?? t("stores.noBrand")),
  ]);
  const brandForm = createEditForm(brandCrud, [formField<Brand, string>("stores.brandName", brandName, setBrandName, (row) => row.name)]);
  const reloadStore = storeForm.reload(newest, every, (row) => row.store_id);
  const reloadBrand = brandForm.reload(reloadAll, brands, (row) => row.brand_id);

  /** Reloads and says so, after a write that changed something. */
  const settled = async (message: string) => {
    toast.ok(message);
    await reloadAll();
  };

  /** Archives or restores a row. A dialog left open says why it was refused; a restore has none. */
  const setStanding = async (
    crud: Pick<EntityCrud<never>, "run" | "mode" | "error">,
    write: () => Promise<unknown>,
    reload: () => Promise<string | void>,
    done: string,
  ) => {
    if (await crud.run(() => conditional(write, reload))) {
      await settled(done);
    } else if (crud.mode() === "idle") {
      toast.error(crud.error());
    }
  };

  // --- stores -----------------------------------------------------------------------------------

  // Rename and re-brand only; the wizard creates (D4). `subject()` is therefore always the row
  // being edited, and a missing one is a bug rather than the create case it used to mean.
  const submitStore = () => {
    const name = storeName().trim();
    if (!name) {
      storeCrud.refuse(t("stores.nameRequired"));
      return;
    }
    const editingRow = storeCrud.subject();
    if (!editingRow) {
      return;
    }
    void storeCrud
      .run(() =>
        conditional(() =>
          api.updateStore(editingRow.store_id, tenantId(), { name, status: editingRow.status, brandId: storeBrand() || null }, editingRow.etag),
          reloadStore,
        ),
      )
      .then((saved) => {
        if (saved) {
          void settled(t("stores.renamed"));
        }
      });
  };

  const setStoreStatus = (row: Store, status: "active" | "archived") =>
    setStanding(
      storeCrud,
      () => api.updateStore(row.store_id, tenantId(), { name: row.name, status, brandId: row.brand_id }, row.etag),
      reloadStore,
      status === "archived" ? t("stores.archived") : t("stores.restored"),
    );

  // --- the replacement handoff ------------------------------------------------------------------
  // The wizard's last step emitted four files for a store it had just created, and nothing else in
  // the console emitted them ever again. That made the handoff a one-shot: the only way to get an
  // installer for an existing store was to create a second store. Which is survivable right up to
  // the day a shop's machine dies — the day it matters most, and the day nobody wants to be reading
  // the source of a generator to reconstruct a config file by hand.
  //
  // Deliberately not a new cloud route and deliberately not on the wizard. Every value the files
  // need is already on this screen (the registry row) or is a property of the browser's own origin,
  // and the one write it makes — a fresh scoped key — is a route that has existed since WS-C. The
  // whole feature is a `Drawer` over `src/lib/handoff.ts`.

  const [handoffStore, setHandoffStore] = createSignal<Store | null>(null);
  const [handoffKey, setHandoffKey] = createSignal<CreateApiKeyResponse | null>(null);
  // "I know this box already holds its key" — the deliberate way past the key step, so that the
  // files can be downloaded without a write. Distinct from "no key yet", which is the initial state
  // and is the one that must not silently produce a credential-less env file.
  const [handoffKeyless, setHandoffKeyless] = createSignal(false);
  const [handoffBusy, setHandoffBusy] = createSignal(false);
  const [handoffError, setHandoffError] = createSignal("");

  const openHandoff = (row: Store) => {
    setHandoffStore(row);
    setHandoffKey(null);
    setHandoffKeyless(false);
    setHandoffError("");
  };

  const closeHandoff = () => setHandoffStore(null);

  /**
   * Issues the key the replacement box will present on `/sync`.
   *
   * Two scopes, and both are load-bearing: `read_config` is how the box collects its published
   * configuration, `relay_orders` is how it drains the cloud's order relay. Store-scoped rather than
   * tenant-wide because the store sync routes refuse a key that names another store or none (S1) —
   * a tenant-wide key here would hand the operator a credential the box cannot use.
   *
   * It does **not** revoke the dead machine's key. That is a separate, per-key decision on the API
   * keys screen, and doing it from here would mean guessing which of a store's keys belonged to the
   * machine that died — a guess that, wrong, takes a working store offline.
   */
  const issueHandoffKey = async () => {
    const row = handoffStore();
    if (!row) {
      return;
    }
    setHandoffError("");
    setHandoffBusy(true);
    try {
      setHandoffKey(await api.createApiKey(tenantId(), ["read_config", "relay_orders"], row.store_id));
      toast.ok(t("handoff.keyIssued"));
    } catch (caught) {
      setHandoffError(apiMessage(caught));
    } finally {
      setHandoffBusy(false);
    }
  };

  /** Whether the operator has settled the key question, which is what unlocks the downloads. */
  const handoffReady = () => handoffKey() !== null || handoffKeyless();

  const recoveryTone = (recovery: Recovery) =>
    recovery === "regenerated" ? "active" : recovery === "reissued" ? "neutral" : "danger";

  const recoveryLabel = (recovery: Recovery) =>
    recovery === "regenerated"
      ? t("handoff.recoveryRegenerated")
      : recovery === "reissued"
        ? t("handoff.recoveryReissued")
        : t("handoff.recoveryLost");

  // --- brands (production-readiness O2) ---------------------------------------------------------
  // The same three verbs the stores table has had since WS-C, over the `PATCH /admin/brands/{id}`
  // route that shipped with it and had no caller: a brand could be created and never corrected.

  const openCreateBrand = () => brandForm.create(() => setBrandName(""));

  const submitBrand = () => {
    const name = brandName().trim();
    if (!name) {
      brandCrud.refuse(t("stores.nameRequired"));
      return;
    }
    const editingRow = brandCrud.subject();
    void brandCrud
      .run(() =>
        conditional(() =>
          editingRow
            ? api.updateBrand(
                editingRow.brand_id,
                tenantId(),
                { name, status: editingRow.status },
                editingRow.etag,
              )
            : api.createBrand(tenantId(), name),
          reloadBrand,
        ),
      )
      .then((saved) => {
        if (saved) {
          void settled(editingRow ? t("stores.brandRenamed") : t("stores.brandCreated"));
        }
      });
  };

  const setBrandStatus = (row: Brand, status: "active" | "archived") =>
    setStanding(
      brandCrud,
      () => api.updateBrand(row.brand_id, tenantId(), { name: row.name, status }, row.etag),
      reloadBrand,
      status === "archived" ? t("stores.brandArchived") : t("stores.brandRestored"),
    );

  // --- the tenant itself ------------------------------------------------------------------------
  // Renaming the organisation in context. Archiving it is offered too, because the route exists and
  // an org that closed should not linger as active — but it is the one action on this screen that
  // changes the context the operator is standing in, so it is behind a confirm that says so.

  const saveTenantRename = () => {
    const current = tenant();
    const name = tenantName().trim();
    if (!current) {
      return;
    }
    if (!name) {
      tenantCrud.refuse(t("stores.nameRequired"));
      return;
    }
    void tenantCrud
      .run(() =>
        conditional(() =>
          api.updateTenant(current.tenant_id, { name, status: current.status }, current.etag),
        ),
      )
      .then((saved) => {
        if (saved) {
          void settled(t("stores.tenantRenamed"));
        }
      });
  };

  const setTenantStatus = (status: "active" | "archived") => {
    const current = tenant();
    if (!current) {
      return;
    }
    void tenantCrud
      .run(() =>
        conditional(() =>
          api.updateTenant(current.tenant_id, { name: current.name, status }, current.etag),
        ),
      )
      .then((saved) => {
        if (saved) {
          void settled(status === "archived" ? t("stores.tenantArchived") : t("stores.tenantRestored"));
        }
      });
  };

  /** The brands a store can be assigned to. An archived brand is not offered for a new link. */
  const brandOptions = () =>
    brands()
      .filter((brand) => brand.status !== "archived")
      .map((brand) => ({ value: brand.brand_id, label: brand.name }));

  const brandColumns = (): Column<Brand>[] => [
    {
      key: "name",
      header: t("stores.brandName"),
      sortValue: (row) => row.name,
      cell: (row) => <span>{row.name}</span>,
    },
    {
      key: "status",
      header: t("stores.status"),
      cell: (row) => (
        <StatusBadge
          tone={row.status === "archived" ? "archived" : "active"}
          label={row.status === "archived" ? t("status.archived") : t("status.active")}
        />
      ),
    },
    technicalColumn((row) => row.brand_id),
  ];

  const columns = (): Column<Store>[] => [
    {
      key: "name",
      header: t("stores.name"),
      sortField: "name",
      cell: (row) => <span>{row.name}</span>,
    },
    {
      key: "brand",
      header: t("stores.brand"),
      sortField: "brand",
      // Read-only now. Reassigning happens in the edit panel, with the name, in one save — the cell
      // used to be a `<select>` that wrote on `change`, so a mis-click moved a shop to another brand
      // with no confirmation.
      cell: (row) => (
        <span class={row.brand_id ? "" : "text-ink-muted"}>
          {brands().find((brand) => brand.brand_id === row.brand_id)?.name ?? t("stores.noBrand")}
        </span>
      ),
    },
    {
      key: "status",
      header: t("stores.status"),
      sortField: "status",
      cell: (row) => (
        <StatusBadge
          tone={row.status === "archived" ? "archived" : "active"}
          label={row.status === "archived" ? t("status.archived") : t("status.active")}
        />
      ),
    },
    technicalColumn((row) => row.store_id),
  ];

  return (
    <div>
      <PageHeader title={t("stores.title")} description={t("stores.description")} />
      <RequireContext need="tenant">
        <div class="flex flex-col gap-6">
          {/* The organisation row, narrowed (V4). It carried four controls of equal weight above the
              store list — a name field, Save, Archive and Restore — so the first thing on the screen
              an operator opens to look at their shops was an offer to archive the whole tenant.
              Renaming stays in the open, because that is what the row is for; archiving and
              restoring go behind the same kebab a store row uses, where a destructive verb reads as
              a deliberate choice rather than a button to lean on. */}
          <Show when={tenant()}>
            {(current) => (
              <Card title={t("stores.organisation")}>
                <div class="flex flex-wrap items-end gap-3">
                  <div class="grow">
                    <TextField
                      label={t("stores.organisationName")}
                      value={tenantName()}
                      onInput={setTenantName}
                    />
                  </div>
                  <StatusBadge
                    tone={current().status === "archived" ? "archived" : "active"}
                    label={
                      current().status === "archived" ? t("status.archived") : t("status.active")
                    }
                  />
                  <Button
                    disabled={tenantCrud.saving() || tenantName().trim() === current().name}
                    onClick={saveTenantRename}
                  >
                    {tenantCrud.saving() ? t("common.saving") : t("action.save")}
                  </Button>
                  <RowActions label={t("stores.organisationActions")}>
                    <Show
                      when={current().status === "archived"}
                      fallback={
                        <Button
                          variant="danger-ghost"
                          size="sm"
                          class="justify-start"
                          disabled={tenantCrud.saving()}
                          onClick={() => tenantCrud.confirm(current())}
                        >
                          {t("stores.archive")}
                        </Button>
                      }
                    >
                      <Button
                        variant="ghost"
                        size="sm"
                        class="justify-start"
                        disabled={tenantCrud.saving()}
                        onClick={() => void setTenantStatus("active")}
                      >
                        {t("stores.restore")}
                      </Button>
                    </Show>
                  </RowActions>
                </div>
                <Show when={tenantCrud.error()}>
                  {(message) => (
                    <div class="mt-3">
                      <Banner tone="danger" message={message()} />
                    </div>
                  )}
                </Show>
                <div class="mt-3">
                  <TechnicalDetails label={t("common.technicalDetails")}>
                    {current().tenant_id}
                  </TechnicalDetails>
                </div>
              </Card>
            )}
          </Show>

          <Card
            title={t("stores.list")}
            actions={
              <div class="flex gap-2">
                {/* One way to create a store, and it is the wizard (decision D4). This header used
                    to offer two: a panel that wrote the registry row and stopped, and the wizard
                    beside it. The panel's store could not trade — no key, no installer — and
                    nothing on the screen said which button to press. The wizard's own second step
                    already offers "skip the key", so the short path survives; it just is not a
                    second button that looks like the first. Add still sits in the header of the
                    list it adds to (ADR-0121 §6). */}
                <A
                  // The declared link step's handle, the same vocabulary the sidebar uses: a step
                  // that says `{ link: { from: "stores", to: "newStore" } }` is a click on this.
                  data-nav="newStore"
                  href={screenHref("newStore", tenantId(), "")}
                  class="inline-flex h-10 items-center justify-center rounded-token bg-primary px-3.5 text-base font-medium text-primary-ink transition hover:brightness-95"
                >
                  {t("stores.create")}
                </A>
              </div>
            }
          >
            <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
            <Show when={failureOf(table.resource)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
            <Show when={table.resource.value()} fallback={<Skeleton label={t("common.loading")} rows={5} />}>
              {(loaded) => (
                <DataTable
                  columns={columns()}
                  rows={loaded().items}
                  searchText={(row) => row.name}
                  serverTotal={loaded().total} onPage={table.onPage}
                  {...table.asks}
                  empty={<EmptyState title={t("stores.empty")} />}
                  actionsHeader={t("common.actions")}
                  actions={(row) => (
                    <RowActions label={t("common.actions")}>
                      <Button
                        variant="ghost"
                        size="sm"
                        class="justify-start"
                        disabled={storeCrud.saving()}
                        onClick={() => storeForm.open(row)}
                      >
                        {t("action.edit")}
                      </Button>
                      <Button
                        data-step="openHandoff"
                        variant="ghost"
                        size="sm"
                        class="justify-start"
                        onClick={() => openHandoff(row)}
                      >
                        {t("handoff.open")}
                      </Button>
                      <Show
                        when={row.status === "archived"}
                        fallback={
                          <Button
                            variant="danger-ghost"
                            size="sm"
                            class="justify-start"
                            disabled={storeCrud.saving()}
                            onClick={() => storeCrud.confirm(row)}
                          >
                            {t("stores.archive")}
                          </Button>
                        }
                      >
                        <Button
                          variant="ghost"
                          size="sm"
                          class="justify-start"
                          disabled={storeCrud.saving()}
                          onClick={() => void setStoreStatus(row, "active")}
                        >
                          {t("stores.restore")}
                        </Button>
                      </Show>
                    </RowActions>
                  )}
                />
              )}
            </Show>
          </Card>

          <Card
            title={t("stores.brands")}
            actions={<Button onClick={openCreateBrand}>{t("stores.createBrand")}</Button>}
          >
            <Show
              when={brands().length > 0}
              fallback={<EmptyState title={t("stores.noBrands")} />}
            >
              <DataTable
                columns={brandColumns()}
                rows={brands()}
                searchText={(row) => row.name}
                pageSize={12}
                empty={<EmptyState title={t("stores.noBrands")} />}
                actionsHeader={t("common.actions")}
                actions={(row) => (
                  <div class="flex flex-wrap gap-2">
                    <Button
                      variant="secondary"
                      disabled={brandCrud.saving()}
                      onClick={() => brandForm.open(row)}
                    >
                      {t("action.edit")}
                    </Button>
                    <Show
                      when={row.status === "archived"}
                      fallback={
                        <Button
                          variant="danger-ghost"
                          disabled={brandCrud.saving()}
                          onClick={() => brandCrud.confirm(row)}
                        >
                          {t("stores.archive")}
                        </Button>
                      }
                    >
                      <Button
                        variant="secondary"
                        disabled={brandCrud.saving()}
                        onClick={() => void setBrandStatus(row, "active")}
                      >
                        {t("stores.restore")}
                      </Button>
                    </Show>
                  </div>
                )}
              />
            </Show>
          </Card>
        </div>

        {/* Edit only — creating a store is the wizard's (D4), so `createTitle` names the same
            thing rather than a second create path this panel no longer opens for. */}
        <FormPanel
          crud={storeCrud}
          as="modal"
          createTitle={t("stores.edit")}
          editTitle={t("stores.edit")}
          submitLabel={t("action.save")}
          onSubmit={submitStore}
          dirty={storeForm.dirty}
        >
          <TextField
            label={t("stores.name")}
            value={storeName()}
            onInput={setStoreName}
            placeholder={t("stores.namePlaceholder")}
          />
          <SelectField
            label={t("stores.brand")}
            value={storeBrand()}
            options={brandOptions()}
            onChange={setStoreBrand}
            placeholder={t("stores.noBrand")}
          />
        </FormPanel>

        <FormPanel
          crud={brandCrud}
          as="modal"
          createTitle={t("stores.createBrand")}
          editTitle={t("stores.editBrand")}
          submitLabel={brandCrud.mode() === "editing" ? t("action.save") : t("action.create")}
          onSubmit={submitBrand}
          dirty={brandForm.dirty}
        >
          <TextField
            label={t("stores.brandName")}
            value={brandName()}
            onInput={setBrandName}
            placeholder={t("stores.brandNamePlaceholder")}
          />
        </FormPanel>

        {/* The replacement handoff. A `Drawer` rather than a `Modal` because it is a reading task
            first — four facts about what a dead machine takes with it — and only then four buttons;
            a modal that tall is a page pretending to be a dialog. */}
        <Drawer
          open={handoffStore() !== null}
          title={t("handoff.title")}
          closeLabel={t("action.close")}
          onClose={closeHandoff}
          footer={
            <Button variant="secondary" onClick={closeHandoff}>
              {t("action.close")}
            </Button>
          }
        >
          <Show when={handoffStore()}>
            {(row) => (
              <div class="flex flex-col gap-5">
                <p class="text-sm text-ink-muted">
                  {t("handoff.intro", { store: row().name })}
                </p>
                <Show when={handoffError()}>
                  {(message) => <Banner tone="danger" message={message()} />}
                </Show>

                {/* What survives the machine. First, because the two rows that need an action are
                    the ones an operator does not know to look for — the device credential above
                    all: a replacement box installs and boots and then will not sell, and nothing
                    else on this screen would ever have said why. */}
                <section class="flex flex-col gap-3">
                  <h3 class="text-sm font-semibold text-ink">{t("handoff.factsTitle")}</h3>
                  <ul class="flex flex-col gap-3">
                    <For each={RECOVERY}>
                      {(fact) => (
                        <li class="flex flex-col gap-1 border-s-2 border-line ps-3">
                          <div class="flex flex-wrap items-center gap-2">
                            <span class="text-sm font-medium text-ink">{t(fact.labelKey)}</span>
                            <StatusBadge
                              tone={recoveryTone(fact.recovery)}
                              label={recoveryLabel(fact.recovery)}
                            />
                          </div>
                          <p class="text-sm text-ink-muted">{t(fact.actionKey)}</p>
                        </li>
                      )}
                    </For>
                  </ul>
                </section>

                {/* The key. A write, so it is a button the operator presses rather than something
                    that happens on open — opening this drawer to read the facts must not mint a
                    credential. */}
                <section class="flex flex-col gap-2">
                  <h3 class="text-sm font-semibold text-ink">{t("handoff.keyTitle")}</h3>
                  <p class="text-sm text-ink-muted">{t("handoff.keyHint")}</p>
                  <Show
                    when={handoffKey()}
                    fallback={
                      <div class="flex flex-col gap-2">
                        <div class="flex flex-wrap gap-2">
                          <Button
                            data-step="issueHandoffKey"
                            disabled={handoffBusy()}
                            onClick={() => void issueHandoffKey()}
                          >
                            {handoffBusy() ? t("common.saving") : t("handoff.issueKey")}
                          </Button>
                          <Button
                            variant="secondary"
                            disabled={handoffBusy() || handoffKeyless()}
                            onClick={() => setHandoffKeyless(true)}
                          >
                            {t("wizard.skipKey")}
                          </Button>
                        </div>
                        {/* A note, not a warning: since ADR-0143 a box activated with a code
                            syncs with its device credential, so files without a key are the
                            ordinary case rather than a risky one. */}
                        <Show when={handoffKeyless()}>
                          <p class="text-sm text-ink-muted">{t("handoff.withoutKey")}</p>
                        </Show>
                      </div>
                    }
                  >
                    {(key) => (
                      <>
                        <Banner tone="ok" message={t("handoff.keyIssued")} />
                        <div class="break-all rounded-token border border-line bg-surface-raised p-3 font-mono text-xs text-ink">
                          {key().token}
                        </div>
                        <TechnicalDetails label={t("common.technicalDetails")}>
                          {key().id}
                        </TechnicalDetails>
                      </>
                    )}
                  </Show>
                </section>

                {/* The files, behind the key decision. Not because a credential-less handoff is
                    invalid — a box that already holds its key is a real case — but because the
                    silent version of it is an `env` file with no credential in it, which produces a
                    store that trades and never syncs. Choosing is cheap; discovering is not. */}
                <Show
                  when={handoffReady()}
                  fallback={<p class="text-sm text-ink-muted">{t("handoff.keyHint")}</p>}
                >
                  {/* The flow's outcome: this section exists only once the key decision is
                      made, so a browser waiting on it is waiting for a handoff that can actually
                      produce files rather than for the drawer having opened. */}
                  <section data-outcome="handoff-ready" class="flex flex-col gap-3">
                    <h3 class="text-sm font-semibold text-ink">{t("handoff.filesTitle")}</h3>
                    <HandoffFiles
                      store={row()}
                      tenantLabel={tenant()?.name ?? tenantId()}
                      keyToken={handoffKey()?.token ?? null}
                    />
                  </section>

                  <section class="flex flex-col gap-2">
                    <h3 class="text-sm font-semibold text-ink">{t("handoff.stepsTitle")}</h3>
                    <ol class="flex list-decimal flex-col gap-2 ps-5 text-sm text-ink-muted">
                      <li>{t("handoff.step1")}</li>
                      <li>{t("handoff.step2")}</li>
                      <li>{t("handoff.step3")}</li>
                      <li>{t("handoff.step4")}</li>
                      <li>{t("handoff.step5")}</li>
                    </ol>
                    <div class="flex flex-wrap gap-2">
                      <A
                        href={screenHref("activation", tenantId(), row().store_id)}
                        class="inline-flex min-h-touch items-center justify-center rounded-token border border-line bg-surface-raised px-4 text-base font-medium text-ink"
                      >
                        {t("handoff.goActivation")}
                      </A>
                      <A
                        href={screenHref("apiKeys", tenantId(), row().store_id)}
                        class="inline-flex min-h-touch items-center justify-center rounded-token border border-line bg-surface-raised px-4 text-base font-medium text-ink"
                      >
                        {t("handoff.goApiKeys")}
                      </A>
                    </div>
                  </section>
                </Show>
              </div>
            )}
          </Show>
        </Drawer>

        <ConfirmDialog
          open={storeCrud.mode() === "confirming"}
          title={t("stores.archiveTitle")}
          message={t("stores.archiveMessage")}
          confirmLabel={t("stores.archive")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          danger
          busy={storeCrud.saving()}
          error={storeCrud.error()}
          onConfirm={() => {
            const row = storeCrud.subject();
            if (row) {
              void setStoreStatus(row, "archived");
            }
          }}
          onCancel={storeCrud.close}
        />

        <ConfirmDialog
          open={brandCrud.mode() === "confirming"}
          title={t("stores.brandArchiveTitle")}
          message={t("stores.brandArchiveMessage")}
          confirmLabel={t("stores.archive")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          danger
          busy={brandCrud.saving()}
          error={brandCrud.error()}
          onConfirm={() => {
            const row = brandCrud.subject();
            if (row) {
              void setBrandStatus(row, "archived");
            }
          }}
          onCancel={brandCrud.close}
        />

        <ConfirmDialog
          open={tenantCrud.mode() === "confirming"}
          title={t("stores.tenantArchiveTitle")}
          message={t("stores.tenantArchiveMessage")}
          confirmLabel={t("stores.archive")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          danger
          busy={tenantCrud.saving()}
          onConfirm={() => void setTenantStatus("archived")}
          onCancel={tenantCrud.close}
        />
      </RequireContext>
    </div>
  );
}
