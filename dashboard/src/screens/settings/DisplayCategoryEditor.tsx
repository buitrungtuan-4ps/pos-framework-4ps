// The editor for a setting that names one display category (ADR-0312 decision 3), such as
// `menu_screen.default_category_id`: a picker of the tenant's active top-level screen tabs, or none.
// The names it reads are remembered, so the settings screen can say a value written at another scope
// by its tab's name rather than its id.

import { createResource, createSignal } from "solid-js";

import { api } from "../../api/client";
import type { Json } from "../../api/types";
import { t } from "../../i18n";
import { SelectField } from "../../components/ui";

/** The kind of a setting whose value is one display category (`SETTING_KIND_DISPLAY_CATEGORY`). */
export const DISPLAY_CATEGORY_KIND = "SETTING_KIND_DISPLAY_CATEGORY";

const ULID = /^[0-9A-HJKMNP-TV-Z]{26}$/i;

const [names, setNames] = createSignal<ReadonlyMap<string, string>>(new Map());

/** Whether a value is one the register takes: a display category's id, or `null` for none. */
export function categoryTakes(value: Json | undefined): boolean {
  return value === null || (typeof value === "string" && ULID.test(value));
}

/** A value's label: none, its tab's name once read, or its id until then. */
export function categoryLabel(value: Json): string {
  if (value === null) return t("settings.displayCategory.none");
  return typeof value === "string" ? (names().get(value.toUpperCase()) ?? value) : String(value);
}

export function DisplayCategoryEditor(props: {
  tenantId: string;
  value: Json | undefined;
  disabled: boolean;
  onChange: (value: Json) => void;
}) {
  const [tabs] = createResource(
    () => props.tenantId,
    async (tenant) => {
      const rows = await api.listDisplayCategories(tenant);
      setNames(new Map(rows.map((row) => [row.display_category_id.toUpperCase(), row.name])));
      return rows
        .filter((row) => row.status !== "archived" && (row.parent_display_category_id ?? null) === null)
        .sort((a, b) => a.sort - b.sort || a.name.localeCompare(b.name));
    },
  );
  const chosen = () => (typeof props.value === "string" ? props.value.toUpperCase() : "");
  const options = () => {
    const rows = (tabs() ?? []).map((row) => ({ value: row.display_category_id.toUpperCase(), label: row.name }));
    // A value naming a tab that is gone, archived or not at the top stays visible, so it can be cleared.
    const missing = chosen() !== "" && tabs() !== undefined && !rows.some((row) => row.value === chosen());
    return missing ? [...rows, { value: chosen(), label: t("settings.displayCategory.missing") }] : rows;
  };
  return (
    <SelectField
      label={t("settings.displayCategory.pick")}
      value={chosen()}
      options={options()}
      placeholder={t("settings.displayCategory.none")}
      disabled={props.disabled || tabs.loading}
      onChange={(value) => props.onChange(value === "" ? null : value)}
    />
  );
}
