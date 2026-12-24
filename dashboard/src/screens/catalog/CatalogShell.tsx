// The Catalog shell (ADR-0082, Track F3): one `/catalog` route, one nav entry, one breadcrumb — a tab
// bar over the five kit-based sub-screens the 1,898-line monolith split into (Items, Taxonomy, Tax
// classes, Modifiers, Menus). The shell owns the page header and the `RequireContext` tenant gate;
// each tab renders only when selected, so its `onScopedContext` load fires on first view and the five
// screens never all fetch at once. This replaces `screens/Catalog.tsx`. UX Phase 5 adds the sixth
// tab, Màn hình bán (the till's layout), and keeps the open tab in the address.

import { useSearchParams } from "@solidjs/router";
import { Match, Switch } from "solid-js";
import { For } from "solid-js";

import { t, type MessageKey } from "../../i18n";
import { RequireContext } from "../../lib/scoped";
import { PageHeader } from "../../components/ui";
import { CatalogItems } from "./Items";
import { CatalogMenus } from "./Menus";
import { CatalogModifiers } from "./Modifiers";
import { PriceRules } from "./PriceRules";
import { CatalogTaxClasses } from "./TaxClasses";
import { CatalogTaxonomy } from "./Taxonomy";
import { Layout } from "../Layout";
import { CATALOG_TAB_PARAM } from "./LayoutRedirect";
import { screenHref } from "../../state/screens";
import { tenantId } from "../../state/session";

type TabKey = "items" | "taxonomy" | "taxClasses" | "modifiers" | "menus" | "priceRules" | "layout";

const TABS: readonly { key: TabKey; label: MessageKey }[] = [
  { key: "items", label: "catalog.items" },
  { key: "taxonomy", label: "catalog.tabTaxonomy" },
  { key: "taxClasses", label: "catalog.taxClasses" },
  { key: "modifiers", label: "catalog.tabModifiers" },
  { key: "menus", label: "catalog.menus" },
  // A channel's prices derived from a base channel's (ADR-0292).
  { key: "priceRules", label: "priceRules.tab" },
  // The sale screen's layout, applied with the menu (UX Phase 5, ux-hq #14).
  { key: "layout", label: "layout.title" },
];

const isTab = (value: unknown): value is TabKey => TABS.some((entry) => entry.key === value);

export function CatalogShell() {
  // The open tab lives in the address (`?tab=layout`), so the old `/layout` link and a shared
  // link both open the tab they name.
  const [search, setSearch] = useSearchParams();
  const tab = (): TabKey => {
    const asked = search[CATALOG_TAB_PARAM];
    const value = Array.isArray(asked) ? asked[0] : asked;
    return isTab(value) ? value : "items";
  };
  const setTab = (next: TabKey) =>
    setSearch({ [CATALOG_TAB_PARAM]: next === "items" ? undefined : next });

  return (
    <div>
      <PageHeader title={t("catalog.title")} description={t("catalog.description")} />
      <RequireContext need="tenant">
        <div class="flex flex-col gap-6">
          <div role="tablist" aria-label={t("catalog.title")} class="flex flex-wrap gap-1 border-b border-line">
            <For each={TABS}>
              {(entry) => (
                <button
                  type="button"
                  role="tab"
                  aria-selected={tab() === entry.key}
                  class={`min-h-touch rounded-t-token px-4 text-sm font-medium transition-colors ${
                    tab() === entry.key
                      ? "border-b-2 border-accent text-ink"
                      : "text-ink-muted hover:text-ink"
                  }`}
                  data-step="setTab"
                  // Which tab, for a declared step that names one: `setTab` sits on five buttons
                  // that go to five different places, so "the first match" is not a rule here the
                  // way it is for a row of equivalent keys.
                  data-step-value={entry.key}
                  onClick={() => setTab(entry.key)}
                >
                  {t(entry.label)}
                </button>
              )}
            </For>
          </div>

          <Switch>
            <Match when={tab() === "items"}>
              <CatalogItems />
            </Match>
            <Match when={tab() === "taxonomy"}>
              <CatalogTaxonomy />
            </Match>
            <Match when={tab() === "taxClasses"}>
              {/* The same list is on the Tax screen, with the rates and the price basis. */}
              <p class="mb-3 text-sm text-ink-muted">
                {t("taxScreen.fromCatalog")}{" "}
                <a href={screenHref("taxRates", tenantId(), "")} class="text-accent underline">
                  {t("taxScreen.open")}
                </a>
              </p>
              <CatalogTaxClasses />
            </Match>
            <Match when={tab() === "modifiers"}>
              <CatalogModifiers />
            </Match>
            <Match when={tab() === "menus"}>
              <CatalogMenus />
            </Match>
            <Match when={tab() === "priceRules"}>
              <PriceRules />
            </Match>
            <Match when={tab() === "layout"}>
              <p class="mb-3 text-sm text-ink-muted">{t("layout.description")}</p>
              <Layout embedded />
            </Match>
          </Switch>
        </div>
      </RequireContext>
    </div>
  );
}
