// The Inventory authoring screen (ADR-0079, Track M6), on the F2 CRUD kit. An operator authors the
// tenant's ingredients (name + unit), per-item recipes (a bill of materials — ingredient lines with a
// per-unit amount — plus an auto-86 threshold), and lightweight supplier references, then publishes
// the composed `inventory` node to a store's config so the edge builds its RecipeBook and thresholds.
// Recipes are keyed by the menu item they make (chosen from the tenant's catalog); ingredients and
// suppliers carry a server-minted id. Adding is a create that refuses a key already taken and
// editing is conditional on the version the row was read at (ADR-0095), so two operators cannot
// silently overwrite each other's work. Publishing needs a store chosen in
// the top bar. Recipe amounts are proprietary process (T2): they live here, never in the audit trail.

import { createMemo, createSignal, For, Show } from "solid-js";

import { api } from "../api/client";
import { UNITS, type KnownUnitOfMeasure } from "../lib/units";
import { type MessageKey, t } from "../i18n";
import { apiMessage, isStale, withStaleReload } from "../lib/errors";
import { describePublish, previewNode } from "../lib/publish-copy";
import { usePublishedNodes } from "../lib/published";
import { createEditForm, type EditForm, formField } from "../lib/edit-form";
import { type EntityCrud, useEntityCrud } from "../lib/entity-crud";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { storeId, storeName, tenantId } from "../state/session";
import {
  Banner,
  Button,
  Card,
  ComboboxField,
  PageHeader,
  SelectField,
  StatusBadge,
  TextField,
} from "../components/ui";
import {
  type Column,
  ConfirmDialog,
  DataTable,
  EmptyState,
  FormPanel,
  PublishBar,
} from "../components/kit";
import { toast } from "../components/Toast";
import { Waiting } from "../components/Region";
import type {
  Ingredient,
  Supplier,
  IngredientInput,
  Recipe,
  RecipeInput,
  RecipeLine,
} from "../api/schemas";
import { tokenLabel } from "../lib/tokens";
import { technicalColumn } from "../components/technical-column";

/** The unit tokens mapped to their labels. */
const UNIT_LABEL: Record<KnownUnitOfMeasure, MessageKey> = {
  UNIT_OF_MEASURE_GRAM: "inventory.unit.gram",
  UNIT_OF_MEASURE_KILOGRAM: "inventory.unit.kilogram",
  UNIT_OF_MEASURE_MILLILITER: "inventory.unit.milliliter",
  UNIT_OF_MEASURE_LITER: "inventory.unit.liter",
  UNIT_OF_MEASURE_PIECE: "inventory.unit.piece",
};

/** A `Quantity` (thousandths of a unit) as a plain amount string: `{ milli: 100000 }` → "100". */
function milliToAmount(milli: number): string {
  return String(milli / 1000);
}

/** A whole-or-decimal amount string as thousandths, or `null` when malformed or not positive. */
function amountToMilli(text: string): number | null {
  const value = Number(text.trim());
  if (!Number.isFinite(value) || value <= 0) {
    return null;
  }
  return Math.round(value * 1000);
}

/** One editable BOM line in the recipe drawer: an ingredient id and its per-unit amount as text. */
type LineDraft = { ingredient: string; amount: string };

export function Inventory() {
  // The four reads as one state. A recipe names an ingredient and an item, and a stock receipt
  // names a supplier, so a screen holding half of them renders ULIDs where names belong.
  const inventory = createAdminResource(
    async (tenant) => {
      const [ingredients, recipes, suppliers, items] = await Promise.all([
        api.listIngredients(tenant),
        api.listRecipes(tenant),
        api.listSuppliers(tenant),
        api.listItems(tenant),
      ]);
      return { ingredients, recipes, suppliers, items };
    },
    { scope: "tenant" },
  );
  const ingredients = () => inventory.value()?.ingredients ?? null;
  const recipes = () => inventory.value()?.recipes ?? [];
  const suppliers = () => inventory.value()?.suppliers ?? [];
  const items = () => inventory.value()?.items ?? [];
  const published = usePublishedNodes();
  // The form's own complaints, and the stale-write notice — what the operator can act on. The
  // read's refusal is `failureOf(inventory)`; they are different failures with different fixes.
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  // One lifecycle per kind of row (ADR-0121 §3). Its subject is the whole row, so the version an
  // update is conditional on (ADR-0095) travels with it.
  const ingCrud = useEntityCrud<Ingredient>();
  const [ingName, setIngName] = createSignal("");
  const [ingUnit, setIngUnit] = createSignal<string>("UNIT_OF_MEASURE_GRAM");
  const [pendingIngDelete, setPendingIngDelete] = createSignal<Ingredient | null>(null);

  // Recipe drawer (keyed by item; the item is chosen on create, fixed on edit).
  const recCrud = useEntityCrud<Recipe>();
  const [recItem, setRecItem] = createSignal("");
  const [recThreshold, setRecThreshold] = createSignal("0");
  const [recLines, setRecLines] = createSignal<LineDraft[]>([]);
  const [pendingRecDelete, setPendingRecDelete] = createSignal<Recipe | null>(null);

  // Supplier drawer.
  const supCrud = useEntityCrud<Supplier>();
  const [supName, setSupName] = createSignal("");
  const [pendingSupDelete, setPendingSupDelete] = createSignal<Supplier | null>(null);

  // A conditional write can be refused because somebody else saved first (ADR-0094's `412`). This
  // screen sends an `etag` on every edit, so it invites that refusal and owes the reader both a
  // sentence naming what changed and a reload — retrying without reloading would re-apply the
  // overwrite the refusal exists to prevent, and the operator needs to see the change before
  // deciding again. `isStale` is what tells the two failures apart.
  const fail = async (caught: unknown) => {
    const stale = isStale(caught);
    const message = stale ? t("inventory.stale") : apiMessage(caught);
    setError(message);
    toast.error(message);
    if (stale) {
      await inventory.refetch();
    }
  };


  // Load on open and whenever the tenant or store changes — never with an empty context (F0).

  // Optimization: Index menu items into a Map using createMemo for O(1) lookups instead of O(N) linear scans per recipe row.
  // Placed below `items()` accessor definition to prevent TDZ runtime failures.
  const itemMap = createMemo(() => {
    const map = new Map<string, string>();
    for (const item of items()) {
      map.set(item.menu_item_id, item.name);
    }
    return map;
  });

  /** The name of a menu item by id, falling back to the id when the catalog has no such item. */
  const itemName = (id: string): string => itemMap().get(id) ?? id;

  /** Saves one form: closes it, says so and reads again, or keeps it open over the row as it is now. */
  const saveOver = async <T,>(row: EntityCrud<T>, form: EditForm<T>, id: (row: T) => string, rows: () => readonly T[] | null, write: () => Promise<unknown>, done: string) => {
    if (await row.run(() => withStaleReload(write, form.reload(inventory.refetch, rows, id), t("inventory.stale")))) {
      toast.ok(done);
      await inventory.refetch();
    }
  };

  // --- Ingredients ---

  const ingForm = createEditForm(ingCrud, [
    formField<Ingredient, string>("inventory.name", ingName, setIngName, (row) => row.name),
    formField<Ingredient, string>("inventory.unit", ingUnit, setIngUnit, (row) => row.unit, (unit) => tokenLabel(UNIT_LABEL, unit)),
  ]);
  const openIngCreate = () =>
    ingForm.create(() => {
      setIngName("");
      setIngUnit("UNIT_OF_MEASURE_GRAM");
    });

  const saveIngredient = async () => {
    const name = ingName().trim();
    if (!name) {
      ingCrud.refuse(t("inventory.nameRequired"));
      return;
    }
    const input: IngredientInput = { name, unit: ingUnit() };
    const row = ingCrud.subject();
    const write = () => (row ? api.updateIngredient(tenantId(), row.id, row.etag, input) : api.createIngredient(tenantId(), input));
    await saveOver(ingCrud, ingForm, (entry) => entry.id, ingredients, write, t("inventory.ingredientSaved"));
  };

  const removeIngredient = async () => {
    const row = pendingIngDelete();
    if (!row) {
      return;
    }
    setBusy(true);
    try {
      await api.deleteIngredient(tenantId(), row.id);
      setPendingIngDelete(null);
      toast.ok(t("inventory.ingredientDeleted"));
      await inventory.refetch();
    } catch (caught) {
      await fail(caught);
    } finally {
      setBusy(false);
    }
  };

  // --- Recipes ---

  const recForm = createEditForm(recCrud, [
    formField<Recipe, string>("inventory.item", recItem, setRecItem, (row) => row.item, itemName),
    formField<Recipe, string>("inventory.threshold", recThreshold, setRecThreshold, (row) => String(row.auto_86_threshold ?? 0)),
    formField<Recipe, LineDraft[]>("inventory.bom", recLines, setRecLines, (row) =>
      (row.lines ?? []).map((line) => ({ ingredient: line.ingredient, amount: milliToAmount(line.per_unit.milli) })),
      (lines) => lines.map((line) => `${ingredients()?.find((row) => row.id === line.ingredient)?.name ?? line.ingredient} ${line.amount}`).join(", "),
    ),
  ]);
  const openRecCreate = () =>
    recForm.create(() => {
      setRecItem(items()[0]?.menu_item_id ?? "");
      setRecThreshold("0");
      setRecLines([]);
    });

  const saveRecipe = async () => {
    const item = recItem().trim();
    if (!item) {
      recCrud.refuse(t("inventory.itemRequired"));
      return;
    }
    const threshold = Number(recThreshold().trim());
    if (!Number.isInteger(threshold) || threshold < 0) {
      recCrud.refuse(t("inventory.thresholdInvalid"));
      return;
    }
    const lines: RecipeLine[] = [];
    for (const draft of recLines()) {
      if (!draft.ingredient) {
        recCrud.refuse(t("inventory.lineIngredientRequired"));
        return;
      }
      const milli = amountToMilli(draft.amount);
      if (milli === null) {
        recCrud.refuse(t("inventory.lineAmountInvalid"));
        return;
      }
      lines.push({ ingredient: draft.ingredient, per_unit: { milli } });
    }
    const input: RecipeInput = { lines, auto_86_threshold: threshold };
    const row = recCrud.subject();
    // A recipe is keyed by the item it makes, and that id comes from this form, so a create for an
    // item that already has one is refused rather than replacing its bill of materials (ADR-0095).
    const write = () => (row ? api.updateRecipe(tenantId(), row.item, row.etag, input) : api.createRecipe(tenantId(), item, input));
    await saveOver(recCrud, recForm, (entry) => entry.item, recipes, write, t("inventory.recipeSaved"));
  };

  const removeRecipe = async () => {
    const row = pendingRecDelete();
    if (!row) {
      return;
    }
    setBusy(true);
    try {
      await api.deleteRecipe(tenantId(), row.item);
      setPendingRecDelete(null);
      toast.ok(t("inventory.recipeDeleted"));
      await inventory.refetch();
    } catch (caught) {
      await fail(caught);
    } finally {
      setBusy(false);
    }
  };

  // --- Suppliers ---

  const supForm = createEditForm(supCrud, [formField<Supplier, string>("inventory.name", supName, setSupName, (row) => row.name)]);
  const openSupCreate = () => supForm.create(() => setSupName(""));

  const saveSupplier = async () => {
    const name = supName().trim();
    if (!name) {
      supCrud.refuse(t("inventory.nameRequired"));
      return;
    }
    const row = supCrud.subject();
    const write = () => (row ? api.updateSupplier(tenantId(), row.id, row.etag, { name }) : api.createSupplier(tenantId(), { name }));
    await saveOver(supCrud, supForm, (entry) => entry.id, suppliers, write, t("inventory.supplierSaved"));
  };

  const removeSupplier = async () => {
    const row = pendingSupDelete();
    if (!row) {
      return;
    }
    setBusy(true);
    try {
      await api.deleteSupplier(tenantId(), row.id);
      setPendingSupDelete(null);
      toast.ok(t("inventory.supplierDeleted"));
      await inventory.refetch();
    } catch (caught) {
      await fail(caught);
    } finally {
      setBusy(false);
    }
  };

  // --- Publish ---

  const publish = async () => {
    setBusy(true);
    try {
      const result = await api.publishInventory(tenantId(), storeId());
      toast.ok(t("inventory.published", { store: storeName(), version: result.config_version_id }));
      // The bar reads the store's node dates, so it only stops saying "stale" once re-read.
      await published.refresh();
    } catch (caught) {
      await fail(caught);
    } finally {
      setBusy(false);
    }
  };

  const ingredientColumns = (): Column<Ingredient>[] => [
    {
      key: "name",
      header: t("inventory.name"),
      sortValue: (row) => row.name,
      cell: (row) => <span class="font-medium text-ink">{row.name}</span>,
    },
    {
      key: "unit",
      header: t("inventory.unit"),
      cell: (row) => <StatusBadge tone="neutral" label={tokenLabel(UNIT_LABEL, row.unit)} />,
    },
    technicalColumn((row) => row.id),
  ];

  const recipeColumns = (): Column<Recipe>[] => [
    {
      key: "item",
      header: t("inventory.item"),
      sortValue: (row) => itemName(row.item),
      cell: (row) => <span class="font-medium text-ink">{itemName(row.item)}</span>,
    },
    {
      key: "lines",
      header: t("inventory.lineCount"),
      sortValue: (row) => row.lines?.length ?? 0,
      cell: (row) => <span class="tabular-nums text-ink">{String(row.lines?.length ?? 0)}</span>,
    },
    {
      key: "threshold",
      header: t("inventory.threshold"),
      sortValue: (row) => row.auto_86_threshold ?? 0,
      cell: (row) => (
        <span class="tabular-nums text-ink">{String(row.auto_86_threshold ?? 0)}</span>
      ),
    },
    technicalColumn((row) => row.item),
  ];

  const supplierColumns = (): Column<Supplier>[] => [
    {
      key: "name",
      header: t("inventory.name"),
      sortValue: (row) => row.name,
      cell: (row) => <span class="font-medium text-ink">{row.name}</span>,
    },
    technicalColumn((row) => row.id),
  ];

  return (
    <div>
      <PageHeader title={t("inventory.title")} description={t("inventory.description")} />
      <RequireContext need="tenant">
        <div class="flex flex-col gap-6">
          {/* Two failures, two banners. The read's refusal is the resource's — "we could not look"
              is not the operator's to correct. `error` keeps what is: the form's own complaints
              ("a name is required", "that threshold is not a number") and the stale-write notice,
              which are theirs to act on (the split PR-6b made on Stations and Floor). */}
          <Show when={failureOf(inventory)}>
            {(message) => <Banner tone="danger" message={message()} />}
          </Show>
          <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>

          {/* Ingredients */}
          <Card
            title={t("inventory.ingredients")}
            actions={
              <div class="flex gap-2">
                <Button disabled={busy()} onClick={openIngCreate}>
                  {t("inventory.newIngredient")}
                </Button>
              </div>
            }
          >
            <Show
              when={ingredients()}
              fallback={<Waiting of={inventory} />}
            >
              {(loaded) => (
                <DataTable
                  columns={ingredientColumns()}
                  rows={loaded()}
                  searchText={(row) => row.name}
                  pageSize={10}
                  empty={
                    <EmptyState
                      title={t("inventory.ingredientsEmpty")}
                      description={t("inventory.ingredientsEmptyHint")}
                    />
                  }
                  actionsHeader={t("common.actions")}
                  actions={(row) => (
                    <div class="flex flex-wrap gap-2">
                      <Button variant="secondary" disabled={busy()} onClick={() => ingForm.open(row)}>
                        {t("action.edit")}
                      </Button>
                      <Button
                        variant="danger-ghost"
                        disabled={busy()}
                        onClick={() => setPendingIngDelete(row)}
                      >
                        {t("action.delete")}
                      </Button>
                    </div>
                  )}
                />
              )}
            </Show>
          </Card>

          {/* Recipes */}
          <Card
            title={t("inventory.recipes")}
            actions={
              <Button
                disabled={busy() || items().length === 0}
                onClick={openRecCreate}
              >
                {t("inventory.newRecipe")}
              </Button>
            }
          >
            <p class="mb-3 text-sm text-ink-muted">{t("inventory.recipesHint")}</p>
            <Show
              when={items().length > 0}
              fallback={<p class="text-sm text-ink-muted">{t("inventory.recipesNeedItems")}</p>}
            >
              <DataTable
                columns={recipeColumns()}
                rows={recipes()}
                searchText={(row) => itemName(row.item)}
                pageSize={10}
                empty={
                  <EmptyState
                    title={t("inventory.recipesEmpty")}
                    description={t("inventory.recipesEmptyHint")}
                  />
                }
                actionsHeader={t("common.actions")}
                actions={(row) => (
                  <div class="flex flex-wrap gap-2">
                    <Button variant="secondary" disabled={busy()} onClick={() => recForm.open(row)}>
                      {t("action.edit")}
                    </Button>
                    <Button
                      variant="danger-ghost"
                      disabled={busy()}
                      onClick={() => setPendingRecDelete(row)}
                    >
                      {t("action.delete")}
                    </Button>
                  </div>
                )}
              />
            </Show>
          </Card>

          {/* Suppliers */}
          <Card
            title={t("inventory.suppliers")}
            actions={
              <Button disabled={busy()} onClick={openSupCreate}>
                {t("inventory.newSupplier")}
              </Button>
            }
          >
            <DataTable
              columns={supplierColumns()}
              rows={suppliers()}
              searchText={(row) => row.name}
              pageSize={10}
              empty={
                <EmptyState
                  title={t("inventory.suppliersEmpty")}
                  description={t("inventory.suppliersEmptyHint")}
                />
              }
              actionsHeader={t("common.actions")}
              actions={(row) => (
                <div class="flex flex-wrap gap-2">
                  <Button variant="secondary" disabled={busy()} onClick={() => supForm.open(row)}>
                    {t("action.edit")}
                  </Button>
                  <Button
                    variant="danger-ghost"
                    disabled={busy()}
                    onClick={() => setPendingSupDelete(row)}
                  >
                    {t("action.delete")}
                  </Button>
                </div>
              )}
            />
          </Card>

          {/* Publish */}
          <Card title={t("inventory.publishTitle")}>
            <p class="mb-3 text-sm text-ink-muted">{t("inventory.publishHint")}</p>
            <PublishBar
              label={t("inventory.publishTo", { store: storeName() })}
              publishedAtMs={published.publishedAtMs("inventory")}
              preview={previewNode("inventory", tenantId(), storeId())}
              describe={describePublish}
              publishLabel={t("inventory.publish")}
              busy={busy()}
              disabled={!storeId()}
              disabledReason={t("inventory.publishNeedsStore")}
              onPublish={() => void publish()}
            />
          </Card>
        </div>

        {/* Ingredient drawer */}
        <FormPanel
          crud={ingCrud}
          createTitle={t("inventory.newIngredient")}
          editTitle={t("inventory.editIngredient")}
          submitLabel={t("action.save")}
          onSubmit={() => void saveIngredient()}
          dirty={ingForm.dirty}
        >
          <div class="flex flex-col gap-4">
            <TextField
              label={t("inventory.name")}
              value={ingName()}
              onInput={setIngName}
              placeholder={t("inventory.ingredientNamePlaceholder")}
            />
            <SelectField
              label={t("inventory.unit")}
              value={ingUnit()}
              options={UNITS.map((unit) => ({ value: unit, label: t(UNIT_LABEL[unit]) }))}
              onChange={setIngUnit}
            />
          </div>
        </FormPanel>

        {/* Recipe drawer */}
        <FormPanel
          crud={recCrud}
          createTitle={t("inventory.newRecipe")}
          editTitle={t("inventory.editRecipe")}
          submitLabel={t("action.save")}
          onSubmit={() => void saveRecipe()}
          dirty={recForm.dirty}
        >
          <div class="flex flex-col gap-4">
            <ComboboxField
              label={t("inventory.item")}
              value={recItem()}
              options={items().map((item) => ({
                value: item.menu_item_id,
                label: item.name,
                keywords: Object.values(item.name_translations),
              }))}
              onChange={setRecItem}
              placeholder={t("catalog.chooseItem")}
              searchLabel={t("catalog.searchItems")}
              emptyLabel={t("picker.noMatch")}
              // Which item a recipe is for is fixed once it exists; the hint says so rather than
              // leaving a disabled control with no explanation.
              disabled={recCrud.mode() === "editing"}
              hint={recCrud.mode() === "editing" ? t("inventory.itemFixed") : undefined}
            />

            <TextField
              label={t("inventory.threshold")}
              type="number"
              value={recThreshold()}
              onInput={setRecThreshold}
            />
            <p class="text-sm text-ink-muted">{t("inventory.thresholdHint")}</p>

            <fieldset class="border-t border-line pt-4">
              <legend class="mb-1 text-sm font-medium text-ink">{t("inventory.bom")}</legend>
              <p class="mb-2 text-sm text-ink-muted">{t("inventory.bomHint")}</p>
              <Show
                when={(ingredients() ?? []).length > 0}
                fallback={<p class="text-sm text-ink-muted">{t("inventory.bomNeedsIngredients")}</p>}
              >
                <div class="flex flex-col gap-2">
                  <For each={recLines()}>
                    {(line, index) => (
                      <div class="flex flex-wrap items-end gap-2">
                        <div class="grow">
                          <ComboboxField
                            label={t("inventory.lineIngredient")}
                            searchLabel={t("inventory.searchIngredients")}
                            emptyLabel={t("picker.noMatch")}
                            value={line.ingredient}
                            options={(ingredients() ?? []).map((ing) => ({
                              value: ing.id,
                              label: `${ing.name} (${tokenLabel(UNIT_LABEL, ing.unit)})`,
                            }))}
                            onChange={(value) =>
                              setRecLines((prev) =>
                                prev.map((l, i) => (i === index() ? { ...l, ingredient: value } : l)),
                              )
                            }
                            placeholder={t("inventory.lineIngredientPick")}
                          />
                        </div>
                        <div class="w-28">
                          <TextField
                            label={t("inventory.linePerUnit")}
                            type="number"
                            value={line.amount}
                            onInput={(value) =>
                              setRecLines((prev) =>
                                prev.map((l, i) => (i === index() ? { ...l, amount: value } : l)),
                              )
                            }
                          />
                        </div>
                        <Button
                          variant="secondary"
                          disabled={busy()}
                          onClick={() =>
                            setRecLines((prev) => prev.filter((_, i) => i !== index()))
                          }
                        >
                          {t("inventory.lineRemove")}
                        </Button>
                      </div>
                    )}
                  </For>
                  <div>
                    <Button
                      variant="secondary"
                      disabled={busy()}
                      onClick={() => setRecLines((prev) => [...prev, { ingredient: "", amount: "" }])}
                    >
                      {t("inventory.lineAdd")}
                    </Button>
                  </div>
                </div>
              </Show>
            </fieldset>
          </div>
        </FormPanel>

        {/* Supplier drawer */}
        <FormPanel
          crud={supCrud}
          createTitle={t("inventory.newSupplier")}
          editTitle={t("inventory.editSupplier")}
          submitLabel={t("action.save")}
          onSubmit={() => void saveSupplier()}
          dirty={supForm.dirty}
        >
          <div class="flex flex-col gap-4">
            <TextField
              label={t("inventory.name")}
              value={supName()}
              onInput={setSupName}
              placeholder={t("inventory.supplierNamePlaceholder")}
            />
            <p class="text-sm text-ink-muted">{t("inventory.supplierHint")}</p>
          </div>
        </FormPanel>

        <ConfirmDialog
          open={pendingIngDelete() !== null}
          title={t("inventory.deleteIngredientTitle")}
          message={t("inventory.deleteIngredientMessage")}
          confirmLabel={t("action.delete")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          danger
          busy={busy()}
          onConfirm={() => void removeIngredient()}
          onCancel={() => setPendingIngDelete(null)}
        />

        <ConfirmDialog
          open={pendingRecDelete() !== null}
          title={t("inventory.deleteRecipeTitle")}
          message={t("inventory.deleteRecipeMessage")}
          confirmLabel={t("action.delete")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          danger
          busy={busy()}
          onConfirm={() => void removeRecipe()}
          onCancel={() => setPendingRecDelete(null)}
        />

        <ConfirmDialog
          open={pendingSupDelete() !== null}
          title={t("inventory.deleteSupplierTitle")}
          message={t("inventory.deleteSupplierMessage")}
          confirmLabel={t("action.delete")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          danger
          busy={busy()}
          onConfirm={() => void removeSupplier()}
          onCancel={() => setPendingSupDelete(null)}
        />
      </RequireContext>
    </div>
  );
}
