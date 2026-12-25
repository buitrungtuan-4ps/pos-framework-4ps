// The reads and the write Shared settings' Country scope needs
// ([ADR-0318](../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)):
// each store's published country, and a country's pack written at that country. A value at a
// country is written with `api.putSetting` like any other.

import { offeredCountries } from "../lib/setting-reach";
import { api, requestJson } from "./client";
import type { CountryDefaultsReport, StoreCountry } from "./schemas";

/** `GET /admin/settings/store-countries`: each store and the country a country value reaches it by. */
export const storeCountries = (tenantId: string): Promise<StoreCountry[]> =>
  requestJson<{ stores: StoreCountry[] }>(
    "GET",
    `/admin/settings/store-countries?tenant_id=${encodeURIComponent(tenantId)}`,
  ).then((body) => body.stores);

/**
 * `POST /admin/settings/country-defaults`: the country's pack written at that country for the
 * tenant, or with `dryRun` what it would write and which stores it would reach (decision 8).
 */
export const applyCountryDefaults = (
  tenantId: string,
  countryCode: string,
  dryRun: boolean,
): Promise<CountryDefaultsReport> =>
  requestJson<CountryDefaultsReport>("POST", "/admin/settings/country-defaults", {
    tenant_id: tenantId,
    country_code: countryCode,
    dry_run: dryRun,
  });

/** Each store's published country, and the countries Shared settings offers as a place to write. */
export interface CountryPlaces {
  readonly located: readonly StoreCountry[];
  readonly countries: readonly string[];
}

/** No country known: what a screen shows when the countries cannot be read. */
export const NO_COUNTRY_PLACES: CountryPlaces = { located: [], countries: [] };

/** Reads {@link CountryPlaces}: the stores' countries, and those and the compiled packs offered. */
export async function countryPlaces(tenantId: string): Promise<CountryPlaces> {
  const [located, packs] = await Promise.all([storeCountries(tenantId), api.listCountries()]);
  return { located, countries: offeredCountries(located, packs) };
}
