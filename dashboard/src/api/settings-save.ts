// A setting saved without publishing it (ADR-0323 decision 1): `PUT` and `DELETE /admin/settings`
// with `publish: false`. Every check a write runs still runs and the value is saved, but no store is
// published; each store it reaches answers SETTING_PUBLISH_HELD. The Settings area saves this way,
// and «Xem & áp dụng» publishes with `api.publishSettings`.

import { requestJson } from "./client";
import type { SettingPublishReport } from "./schemas";
import type { Json, SettingScope } from "./types";

/**
 * Saves `value` at `scope` for `scopeId`; `noticeConfirmed` and `packCountryCode` as `api.putSetting`
 * takes them (ADR-0169, ADR-0183).
 */
export const saveSetting = (
  tenantId: string,
  settingKey: string,
  scope: SettingScope,
  scopeId: string,
  value: Json,
  noticeConfirmed?: true,
  packCountryCode?: string,
): Promise<SettingPublishReport> =>
  requestJson<SettingPublishReport>("PUT", "/admin/settings", {
    tenant_id: tenantId,
    setting_key: settingKey,
    scope,
    scope_id: scopeId,
    value,
    notice_confirmed: noticeConfirmed,
    pack_country_code: packCountryCode,
    publish: false,
  });

/** Clears the value saved at `scope` for `scopeId`; a `404` means nothing is saved there. */
export const unsaveSetting = (
  tenantId: string,
  settingKey: string,
  scope: SettingScope,
  scopeId: string,
): Promise<SettingPublishReport> =>
  requestJson<SettingPublishReport>(
    "DELETE",
    `/admin/settings?${new URLSearchParams({
      tenant_id: tenantId,
      setting_key: settingKey,
      scope,
      scope_id: scopeId,
      publish: "false",
    }).toString()}`,
  );
