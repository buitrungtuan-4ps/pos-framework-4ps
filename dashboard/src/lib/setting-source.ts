// Where a value written at a scope came from, as Shared settings says it under the value: the
// country pack that gave it (ADR-0183), or when a person set it there; and, for a setting written
// only through its own route, where it is written instead.

import type { WrittenSetting } from "../api/schemas";
import { locale, type MessageKey, t } from "../i18n";
import { formatInstant } from "./format";

/** A country's name in the console's language, from its two-letter code; the code where none. */
export function countryName(code: string): string {
  try {
    return new Intl.DisplayNames([locale()], { type: "region" }).of(code) ?? code;
  } catch {
    return code;
  }
}

/**
 * "From the Vietnam pack." for a value a country pack gave, "Set here on …" for one a person
 * wrote, and nothing for none or an unreadable time.
 */
export function writtenNote(written: WrittenSetting | undefined): string | undefined {
  const pack = written?.pack_country_code;
  if (pack) {
    return t("settings.fromPack", { country: countryName(pack) });
  }
  const at = Date.parse(written?.update_time ?? "");
  return Number.isFinite(at) ? t("settings.setOn", { when: formatInstant(at) }) : undefined;
}

// Settings written in a place of their own, never in the Settings form, each with the sentence that says
// where: `permissions.enforced`, moved and paused per store in its readiness panel (ADR-0272 decision 2),
// which the cloud refuses on `PUT /admin/settings` too; and `people.archived_kept_days`, set on People
// beside the count of whom it would affect (ADR-0362 decision 3).

const OWN_ROUTE: Readonly<Record<string, MessageKey>> = {
  "permissions.enforced": "readiness.writtenThere",
  "people.archived_kept_days": "people.kept.writtenThere",
};

/** The sentence saying where `settingKey` is written, or `undefined` for a setting written here. */
export const ownRouteNote = (settingKey: string): MessageKey | undefined => OWN_ROUTE[settingKey];
