// The item drawer's form: what is typed for an item, and how it is saved, the item first and then
// its price on a menu.
//
// Two writes, so the form must know which of them went through. The item's own version changes with
// the first, and a refused price used to leave the form on the version before it: pressing Save
// again was refused as somebody else's change, when it was one's own.

import { createSignal } from "solid-js";

import { api } from "../../api/client";
import type { CatalogItem } from "../../api/schemas";
import { t } from "../../i18n";
import { createEditForm, formField } from "../../lib/edit-form";
import { useEntityCrud } from "../../lib/entity-crud";
import { withStaleReload } from "../../lib/errors";
import { tenantId } from "../../state/session";
import { createCodesDraft } from "./ItemCodes";
import { createPriceDraft } from "./ItemPrice";
import { cleanTranslations } from "./shared";

/** The items on screen, how they are read again, and how a tax class is named. */
export interface ItemList {
  readonly rows: () => readonly CatalogItem[] | null;
  readonly reload: () => Promise<void>;
  readonly taxClassName: (id: string) => string;
}

const named = (translations: Record<string, string>) =>
  Object.entries(translations)
    .map(([locale, name]) => `${locale}: ${name}`)
    .join(", ");

export function createItemForm(list: ItemList) {
  const editor = useEntityCrud<CatalogItem>();
  const [name, setName] = createSignal("");
  const [translations, setTranslations] = createSignal<Record<string, string>>({});
  const [taxClass, setTaxClass] = createSignal("");
  const [image, setImage] = createSignal<string | null>(null);
  const codes = createCodesDraft(); // its barcodes, PLU and open price (ADR-0222)
  const price = createPriceDraft(editor.subject, tenantId); // its price on a menu (UX Phase 2)
  const form = createEditForm(editor, [
    formField<CatalogItem, string>("catalog.name", name, setName, (item) => item.name),
    formField<CatalogItem, Record<string, string>>("catalog.localizedNames", translations, setTranslations, (item) => ({ ...item.name_translations }), named),
    formField<CatalogItem, string>("catalog.taxClass", taxClass, setTaxClass, (item) => item.tax_class_id, list.taxClassName),
    formField<CatalogItem, string | null>("catalog.image", image, setImage, (item) => item.image_ref ?? null, () => ""),
    ...codes.fields,
  ]);

  /** Saves the item, then its price. Answers whether both were; the form stays open when not. */
  const save = async (): Promise<boolean> => {
    const item = editor.subject();
    if (item === null) {
      return false;
    }
    if (!name().trim()) {
      editor.refuse(t("catalog.nameRequired"));
      return false;
    }
    const write = () =>
      api.updateItem(
        item.menu_item_id,
        tenantId(),
        {
          name: name().trim(),
          nameTranslations: cleanTranslations(translations()),
          taxClassId: taxClass() || item.tax_class_id,
          itemCategoryId: item.item_category_id,
          itemSubcategoryId: item.item_subcategory_id,
          imageRef: image(),
          status: item.status,
          codes: codes.value(),
        },
        item.etag,
      );
    return editor.run(async () => {
      const reload = form.reload(list.reload, list.rows, (row) => row.menu_item_id);
      editor.follow(await withStaleReload(write, reload, t("catalog.stale")));
      await price.save();
    });
  };

  return { editor, open: form.open, dirty: () => form.dirty() || price.dirty(), save, name, setName, translations, setTranslations, taxClass, setTaxClass, image, setImage, codes, price };
}
