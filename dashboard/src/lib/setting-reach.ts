// Which stores a value written at a scope reaches, by the rule the cloud applies to the write
// ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
// decision 3, [ADR-0318](../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)),
// and which countries Shared settings offers as a place to write for.

import type { Country, Store, StoreCountry, StoreGroup } from "../api/schemas";
import type { SettingScope } from "../api/types";

const sameId = (a: string, b: string) => a.toUpperCase() === b.toUpperCase();

/** Where a value is written, and what the tenant has. */
export interface ReachInput {
    readonly kind: SettingScope;
    /** The brand, group, store or country code; unused for every store. */
    readonly target: string;
    readonly stores: readonly Store[];
    readonly groups: readonly StoreGroup[];
    /** Each store's published country; a store missing here, or with none, no country reaches. */
    readonly countries: readonly StoreCountry[];
}

/** The tenant's stores a value written at `kind` for `target` reaches. */
export function reachedStores(input: ReachInput): readonly Store[] {
    const { kind, target, stores } = input;
    switch (kind) {
        case "SETTING_SCOPE_TENANT":
            return stores;
        case "SETTING_SCOPE_BRAND":
            return target
                ? stores.filter(
                      (row) =>
                          row.brand_id !== null && sameId(row.brand_id, target),
                  )
                : [];
        case "SETTING_SCOPE_COUNTRY":
            return target
                ? stores.filter((row) =>
                      input.countries.some(
                          (entry) =>
                              sameId(entry.store_id, row.store_id) &&
                              sameId(entry.country_code ?? "", target),
                      ),
                  )
                : [];
        case "SETTING_SCOPE_STORE_GROUP": {
            const group = input.groups.find((row) =>
                sameId(row.group_id, target),
            );
            return group
                ? stores.filter((row) =>
                      group.store_ids.some((member) =>
                          sameId(member, row.store_id),
                      ),
                  )
                : [];
        }
        default:
            return target
                ? stores.filter((row) => sameId(row.store_id, target))
                : [];
    }
}

/**
 * The countries a value may be written for: those the tenant's stores have published, then those
 * this cloud has a pack for, each once, in capitals, sorted. A chain can prepare a country before
 * its first store there.
 */
export function offeredCountries(
    stores: readonly StoreCountry[],
    packs: readonly Country[],
): string[] {
    const codes = new Set<string>();
    for (const entry of stores)
        if (entry.country_code) codes.add(entry.country_code.toUpperCase());
    for (const pack of packs) codes.add(pack.code.toUpperCase());
    return [...codes].sort();
}
