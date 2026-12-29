// The languages paper may print in, as the cloud serves them (ADR-0371 decision 3): a till's receipts
// and a station's tickets offer the choices the receipt language settings declare, so a language the
// framework gains needs its name in the console's words and nothing here.

import { api } from "../api/client";
import type { SettingDefinition } from "../api/schemas";
import { type AdminResource, createAdminResource } from "./resource";

/** The setting whose choices a receipt's first language, and a station's tickets, share. */
export const RECEIPT_LANGUAGE = "printing.receipt_language";
/** The setting whose choices a receipt's second language shares. */
export const RECEIPT_SECOND_LANGUAGE = "printing.receipt_second_language";

/** The settings the cloud declares, read once for a screen. */
export const createPaperLanguages = (): AdminResource<readonly SettingDefinition[]> =>
  createAdminResource(async () => api.settingsCatalogue(), { scope: "tenant" });

/** `key`'s choices, with `current` among them even where the cloud did not name it, so a form never drops it. */
export function languageTokens(settings: readonly SettingDefinition[] | null, key: string, current: string): string[] {
  const declared = settings?.find((setting) => setting.setting_key === key)?.values ?? [];
  return current === "" || declared.includes(current) ? [...declared] : [...declared, current];
}
