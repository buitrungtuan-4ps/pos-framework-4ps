// The second half of Shared settings' scope picker: which brand, country, store group or store a
// value is written for ([ADR-0318](../../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)
// adds the country). Every store needs no choice, so it draws nothing.

import { Match, Switch } from "solid-js";

import type { Brand, Store, StoreGroup } from "../../api/schemas";
import type { SettingScope } from "../../api/types";
import { t } from "../../i18n";
import { countryName } from "../../lib/setting-source";
import { ComboboxField } from "../../components/ui";

/** What the picker offers, and where its choice goes. */
export interface ScopeTargetProps {
    readonly kind: SettingScope;
    readonly target: string;
    readonly brands: readonly Brand[];
    readonly groups: readonly StoreGroup[];
    readonly stores: readonly Store[];
    /** The country codes offered, from the tenant's stores and the compiled packs. */
    readonly countries: readonly string[];
    readonly disabled: boolean;
    readonly onChange: (target: string) => void;
}

/** One combobox for the place the scope names, active entries only (and the one already chosen). */
export function ScopeTarget(props: ScopeTargetProps) {
    const field = (
        label: string,
        options: { value: string; label: string; keywords?: string[] }[],
        placeholder: string,
        searchLabel: string,
    ) => (
        <ComboboxField
            label={label}
            value={props.target}
            options={options}
            onChange={props.onChange}
            placeholder={placeholder}
            disabled={props.disabled}
            searchLabel={searchLabel}
            emptyLabel={t("picker.noMatch")}
        />
    );
    return (
        <Switch>
            <Match when={props.kind === "SETTING_SCOPE_BRAND"}>
                {field(
                    t("settings.brand"),
                    props.brands
                        .filter(
                            (row) =>
                                row.status === "active" ||
                                row.brand_id === props.target,
                        )
                        .map((row) => ({
                            value: row.brand_id,
                            label: row.name,
                        })),
                    t("settings.pickBrand"),
                    t("settings.searchBrands"),
                )}
            </Match>
            <Match when={props.kind === "SETTING_SCOPE_COUNTRY"}>
                {field(
                    t("settings.country"),
                    props.countries.map((code) => ({
                        value: code,
                        label: countryName(code),
                        keywords: [code],
                    })),
                    t("settings.pickCountry"),
                    t("settings.searchCountries"),
                )}
                <p class="text-sm text-ink-muted">
                    {t("settings.countryHint")}
                </p>
            </Match>
            <Match when={props.kind === "SETTING_SCOPE_STORE_GROUP"}>
                {field(
                    t("settings.group"),
                    props.groups
                        .filter(
                            (row) =>
                                row.status === "active" ||
                                row.group_id === props.target,
                        )
                        .map((row) => ({
                            value: row.group_id,
                            label: row.name,
                        })),
                    t("settings.pickGroup"),
                    t("settings.searchGroups"),
                )}
            </Match>
            <Match when={props.kind === "SETTING_SCOPE_STORE"}>
                {field(
                    t("settings.store"),
                    props.stores
                        .filter(
                            (row) =>
                                row.status === "active" ||
                                row.store_id === props.target,
                        )
                        .map((row) => ({
                            value: row.store_id,
                            label: row.name,
                            keywords: [row.store_id],
                        })),
                    t("settings.pickStore"),
                    t("settings.searchStores"),
                )}
            </Match>
        </Switch>
    );
}
