// The wording editor's reads (ADR-0273): the till's shipped catalogues, which this console does not
// ship. The texts themselves are the `wording` settings, read and written with `api.listSettingValues`,
// `api.putSetting` and `api.clearSetting`.

import { requestJson } from "./client";

/** `GET /admin/settings/wording/till-catalogue`: the till's messages by language, then key. */
export const tillCatalogue = (): Promise<Record<string, Record<string, string>>> =>
  requestJson<{ languages: Record<string, Record<string, string>> }>(
    "GET",
    "/admin/settings/wording/till-catalogue",
  ).then((body) => body.languages);
