// A nav entry and the page it opens say the same name (UX Phase 2).
//
// The HQ review found five places where they did not: "Nhân sự" opened "Nhân sự & phân quyền",
// "Cửa hàng" opened "Cửa hàng & thương hiệu", "Phiên bản và ghim" opened "Gói", "Quản trị viên"
// opened "Quản trị viên bảng điều khiển" and "Nhật ký" opened "Nhật ký thay đổi". An operator who
// clicks one name and lands on another wonders whether they clicked the right thing. The table
// below is every screen's page title key; `Record<ScreenId, …>` makes a new screen a compile error
// here until its title is named.

import { describe, expect, it } from "vitest";

import en from "../src/i18n/en.json";
import vi from "../src/i18n/vi.json";
import { SCREENS, type ScreenId } from "../src/state/screens";

const TITLE: Record<ScreenId, string> = {
  storeHub: "hub.title",
  reports: "reports.title",
  fleet: "fleet.title",
  ota: "ota.title",
  reconcile: "reconcile.title",
  chainFindings: "chain.title",
  alerts: "alerts.title",
  audit: "audit.title",
  stores: "stores.title",
  newStore: "wizard.title",
  storeGroups: "storeGroups.title",
  releases: "releases.title",
  catalog: "catalog.title",
  campaigns: "campaigns.title",
  inventory: "inventory.title",
  reasonCodes: "reasonCodes.title",
  integrations: "integrations.title",
  channels: "channels.originsTitle",
  media: "media.title",
  layout: "layout.title",
  floor: "floor.title",
  stations: "stations.title",
  people: "people.title",
  config: "config.title",
  packages: "packages.title",
  packageDesigner: "nav.packageDesigner",
  settings: "settings.title",
  settingsArea: "settings.area.title",
  settingsHistory: "settingsHistory.title",
  storeSettings: "storeSettings.title",
  einvoices: "einvoices.title",
  taxRates: "taxRates.title",
  fees: "fees.title",
  translations: "translations.title",
  subjects: "subjects.title",
  apiKeys: "apiKeys.title",
  devices: "devices.title",
  activation: "activation.title",
  admins: "admins.title",
  keys: "keys.title",
  gatewayEndpoints: "gateway.title",
  webhooks: "webhooks.title",
  mySessions: "sessions.title",
  mySecurity: "security.title",
  customData: "nav.customData",
  activity: "nav.activity",
  openStore: "nav.openStore",
  storeTechnician: "nav.storeTechnician",
  wording: "nav.wording",
};

describe("a nav entry's name", () => {
  for (const [name, catalogue] of [
    ["vi", vi as Record<string, string>],
    ["en", en as Record<string, string>],
  ] as const) {
    it(`is the title of the page it opens, in ${name}`, () => {
      for (const id of Object.keys(SCREENS) as ScreenId[]) {
        expect(catalogue[TITLE[id]], id).toBe(catalogue[SCREENS[id].key]);
      }
    });
  }
});
