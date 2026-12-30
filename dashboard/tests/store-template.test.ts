// A new store from a template (ADR-0262 decision 6): its country's starter and a copy of
// another store fill authoring only, add nothing that is already there, and touch no personal data
// or credential — the calls they may make are the whole list below.

import { describe, expect, it } from "vitest";

import type { Starter, TemplateApi } from "../src/lib/store-template";
import { applyStarter, copyFromStore } from "../src/lib/store-template";

type Row = Record<string, unknown>;

/** An in-memory cloud with exactly the calls a template may make. */
function fakeCloud(seed: { stations?: Row[]; areas?: Row[]; tables?: Row[]; classes?: Row[]; rates?: Row[]; codes?: Row[] } = {}) {
  const calls: string[] = [];
  const db = {
    classes: [...(seed.classes ?? [])],
    rates: [...(seed.rates ?? [])],
    codes: [...(seed.codes ?? [])],
    stations: [...(seed.stations ?? [])],
    areas: [...(seed.areas ?? [])],
    tables: [...(seed.tables ?? [])],
  };
  let next = 0;
  const id = () => `new-${++next}`;
  const api: TemplateApi = {
    listTaxClasses: async () => db.classes as never,
    createTaxClass: async (_t, name) => {
      calls.push(`taxClass:${name}`);
      const row = { tax_class_id: id(), name, status: "active" };
      db.classes.push(row);
      return row as never;
    },
    listTaxRates: async () => ({ value: db.rates as never, etag: "\"r1\"" as never }),
    setTaxRates: async (_t, rates, version) => {
      calls.push(`rates:${rates.length}@${version}`);
      db.rates = [...rates] as never;
    },
    listReasonCodes: async () => db.codes as never,
    createReasonCode: async (_t, input) => {
      calls.push(`code:${input.code}`);
      db.codes.push(input as never);
    },
    listStations: async (_t, store) => db.stations.filter((row) => row["store_id"] === store) as never,
    createStation: async (_t, store, fields) => {
      calls.push(`station:${store}:${fields.name}${fields.isDefault ? "*" : ""}`);
      db.stations.push({ store_id: store, name: fields.name, is_default: fields.isDefault, status: "active" });
    },
    listAreas: async (_t, store) => db.areas.filter((row) => row["store_id"] === store) as never,
    createArea: async (_t, store, name, parent) => {
      calls.push(`area:${store}:${name}<${parent ?? "-"}`);
      const row = { area_id: id(), store_id: store, name, parent_area_id: parent, status: "active" };
      db.areas.push(row);
      return { id: row.area_id };
    },
    listTables: async (_t, store) => db.tables.filter((row) => row["store_id"] === store) as never,
    createTable: async (_t, store, fields) => {
      calls.push(`table:${store}:${fields.name}/${fields.seats}@${fields.areaId}`);
    },
  };
  return { api, calls };
}

const STARTER: Starter = {
  tax_classes: [{ name: { en: "VAT 10%", translations: { vi: "Thuế GTGT 10%" } }, rate_bps: 1000 }],
  reason_codes: [
    { code: "WRONG_ORDER", name: { en: "Ordered by mistake", translations: { vi: "Gọi nhầm món" } }, applies_to: ["REASON_ACTION_VOID_LINE"] },
  ],
  stations: [
    { en: "Kitchen", translations: { vi: "Bếp" } },
    { en: "Bar", translations: { vi: "Quầy bar" } },
  ],
  has_dated_rate: true,
};

describe("a country's starter", () => {
  it("adds the pack's rate on every channel, its reason codes and its stations, in the person's language", async () => {
    const { api, calls } = fakeCloud();
    const report = await applyStarter(api, "t", "s", STARTER, "vi");
    expect(report).toEqual({ taxClasses: 1, taxRates: 5, reasonCodes: 1, stations: 2, areas: 0, tables: 0, staged: [] });
    expect(calls).toEqual(["taxClass:Thuế GTGT 10%", "rates:5@\"r1\"", "code:WRONG_ORDER", "station:s:Bếp*", "station:s:Quầy bar"]);
    expect((await api.listTaxRates("t")).value.map((rate) => rate.rate_bps)).toEqual([1000, 1000, 1000, 1000, 1000]);
    expect((await api.listReasonCodes("t")).map((row) => row.display_name)).toEqual(["Gọi nhầm món"]);
  });

  it("is written in English where the pack has no words in the person's language", async () => {
    const { api, calls } = fakeCloud();
    await applyStarter(api, "t", "s", STARTER, "ja");
    expect(calls).toContain("taxClass:VAT 10%");
    expect(calls).toContain("station:s:Kitchen*");
  });

  it("adds nothing a second time, nor when a second person applies it in another language", async () => {
    const { api, calls } = fakeCloud();
    await applyStarter(api, "t", "s", STARTER, "vi");
    calls.length = 0;
    const nothing = { taxClasses: 0, taxRates: 0, reasonCodes: 0, stations: 0, areas: 0, tables: 0, staged: [] };
    expect(await applyStarter(api, "t", "s", STARTER, "vi")).toEqual(nothing);
    expect(await applyStarter(api, "t", "s", STARTER, "en")).toEqual(nothing);
    expect(calls).toEqual([]);
  });
});

describe("a copy of another store", () => {
  const source = {
    stations: [
      { store_id: "a", name: "Bếp (demo)", is_default: true, status: "active", late_after_seconds: 600, ticket_language: "vi" },
      { store_id: "a", name: "Cũ (demo)", is_default: false, status: "archived" },
    ],
    areas: [
      { area_id: "a2", store_id: "a", name: "Phòng VIP (demo)", parent_area_id: "a1", status: "active" },
      { area_id: "a1", store_id: "a", name: "Tầng 1 (demo)", parent_area_id: null, status: "active" },
    ],
    tables: [
      { store_id: "a", area_id: "a1", label: "T1", seats: 4, status: "active", position: { column: 1, row: 2 } },
      { store_id: "a", area_id: "a2", label: "V1", seats: 8, status: "active", position: null },
    ],
  };

  it("copies the active stations and the floor, parents before children", async () => {
    const { api, calls } = fakeCloud(source);
    const report = await copyFromStore(api, "t", "a", "b");
    expect(report).toMatchObject({ stations: 1, areas: 2, tables: 2 });
    expect(calls).toEqual([
      "station:b:Bếp (demo)*",
      "area:b:Tầng 1 (demo)<-",
      "area:b:Phòng VIP (demo)<new-1",
      "table:b:T1/4@new-1",
      "table:b:V1/8@new-2",
    ]);
  });

  it("leaves a store's own floor alone", async () => {
    const { api, calls } = fakeCloud({ ...source, areas: [...source.areas, { area_id: "b1", store_id: "b", name: "Sân (demo)", parent_area_id: null, status: "active" }] });
    const report = await copyFromStore(api, "t", "a", "b");
    expect(report).toMatchObject({ stations: 1, areas: 0, tables: 0 });
    expect(calls.filter((call) => call.startsWith("area") || call.startsWith("table"))).toEqual([]);
  });
});
