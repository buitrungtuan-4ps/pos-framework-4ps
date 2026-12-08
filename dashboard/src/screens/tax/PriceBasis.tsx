// "Giá đã gồm thuế" on the Tax screen (UX Phase 2): whether the store's menu prices include tax, as
// its published `locale` node says, beside the tax classes and the rates it is the third half of.
//
// Read-only here, with a link to Store settings, which writes it. The flag is one field of the
// store's `locale` node, and that node is published whole (country, currency, timezone, cutoff,
// rounding): a second form for one of its fields would be a second way to publish the whole node,
// and could publish the other fields as this screen last read them.

import { type ParentProps, Show } from "solid-js";

import { api } from "../../api/client";
import type { Json } from "../../api/types";
import { Card } from "../../components/ui";
import { CatalogTaxClasses } from "../catalog/TaxClasses";
import { t } from "../../i18n";
import { createAdminResource, failureOf } from "../../lib/resource";
import { RequireContext } from "../../lib/scoped";
import { screenHref } from "../../state/screens";
import { storeId, storeName, tenantId } from "../../state/session";

/** `locale.prices_include_tax` in a store's effective config, or `null` when it is not set. */
export function pricesIncludeTax(effective: Json | null): boolean | null {
  if (effective === null || typeof effective !== "object" || Array.isArray(effective)) {
    return null;
  }
  const locale = (effective as Record<string, Json>)["locale"];
  if (locale === null || typeof locale !== "object" || Array.isArray(locale)) {
    return null;
  }
  const value = (locale as Record<string, Json>)["prices_include_tax"];
  return typeof value === "boolean" ? value : null;
}

export function PriceBasisCard() {
  const read = createAdminResource((tenant, store) => api.effectiveConfig(tenant, store), {
    scope: "store",
  });
  // `null` before the read lands and for a store nobody published to; both read as "not set".
  const state = () => pricesIncludeTax(read.value());
  return (
    <Card title={t("taxScreen.priceBasis")}>
      <div class="flex flex-col gap-2 text-sm" data-testid="price-basis">
        <Show
          when={storeId()}
          fallback={<p class="text-ink-muted">{t("taxScreen.priceBasisNeedsStore")}</p>}
        >
          <Show when={failureOf(read)}>{(message) => <p class="text-danger">{message()}</p>}</Show>
          <Show when={!read.loading() && failureOf(read) === ""}>
            <p class="text-ink">
              {state() === true
                ? t("taxScreen.priceBasisIncluded", { store: storeName() })
                : state() === false
                  ? t("taxScreen.priceBasisExcluded", { store: storeName() })
                  : t("taxScreen.priceBasisUnset", { store: storeName() })}
            </p>
          </Show>
        </Show>
        <a href={screenHref("storeSettings", tenantId(), storeId())} class="text-accent underline">
          {t("taxScreen.priceBasisChange")}
        </a>
      </div>
    </Card>
  );
}

/**
 * The Tax screen's frame (UX Phase 2): the classes an item belongs to above the rate grid, and
 * whether the store's prices include tax below it, once a chain is chosen. The catalogue's own Tax
 * classes tab and the screen's route both still work.
 */
export function TaxSections(props: ParentProps) {
  return (
    <RequireContext need="tenant">
      <div class="mb-6">
        <CatalogTaxClasses />
      </div>
      {props.children}
      <div class="mt-6">
        <PriceBasisCard />
      </div>
    </RequireContext>
  );
}
