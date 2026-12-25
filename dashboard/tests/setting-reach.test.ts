// Which stores a value written for a country reaches, as the cloud decides it (ADR-0318), and which
// countries Shared settings offers.

import { describe, expect, it } from "vitest";

import { offeredCountries, reachedStores } from "../src/lib/setting-reach";

const store = (store_id: string, brand_id: string | null = null) =>
  ({ store_id, tenant_id: "T1", brand_id, name: store_id, status: "active", etag: "1" }) as never;
const STORES = [store("S1", "B1"), store("S2", "B1"), store("S3")];
const LOCATED = [
  { store_id: "s1", country_code: "VN" },
  { store_id: "S2", country_code: "JP" },
  { store_id: "S3" },
];

describe("a country's reach", () => {
  it("is the stores whose published locale names it, whatever the case", () => {
    const reached = reachedStores({
      kind: "SETTING_SCOPE_COUNTRY",
      target: "vn",
      stores: STORES,
      groups: [],
      countries: LOCATED,
    });
    expect(reached.map((row) => (row as { store_id: string }).store_id)).toEqual(["S1"]);
  });

  it("is no store before a country is chosen, and none for a country no store is in", () => {
    for (const target of ["", "IN"]) {
      expect(reachedStores({ kind: "SETTING_SCOPE_COUNTRY", target, stores: STORES, groups: [], countries: LOCATED })).toEqual([]);
    }
  });

  it("leaves the other scopes as they were", () => {
    expect(reachedStores({ kind: "SETTING_SCOPE_BRAND", target: "B1", stores: STORES, groups: [], countries: [] })).toHaveLength(2);
    expect(reachedStores({ kind: "SETTING_SCOPE_TENANT", target: "", stores: STORES, groups: [], countries: [] })).toHaveLength(3);
  });
});

describe("the countries offered", () => {
  it("are the stores' countries and the packs', once each, in capitals, sorted", () => {
    const packs = [{ code: "vn" }, { code: "IN" }] as never;
    expect(offeredCountries(LOCATED, packs)).toEqual(["IN", "JP", "VN"]);
  });
});
