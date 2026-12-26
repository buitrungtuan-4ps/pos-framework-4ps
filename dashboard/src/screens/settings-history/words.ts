// A setting and its value in the console's words, shared by the settings history's two views.

import type { Json } from "../../api/types";
import { t, tFromServer } from "../../i18n";
import { formatCount } from "../../lib/format";

/** A value in words: a token in the console's words, a switch as On or Off, "not set" for none. */
export function valueWords(value: Json | undefined): string {
  if (value === undefined || value === null) {
    return t("settingsHistory.notSet");
  }
  if (typeof value === "string") {
    return tFromServer(`settings.value.${value}`, value);
  }
  if (typeof value === "boolean") {
    return value ? t("settings.on") : t("settings.off");
  }
  return typeof value === "number" ? formatCount(value) : JSON.stringify(value);
}

/** A setting's title, or its key where the console has no words for it yet. */
export function titleOf(key: string): string {
  return tFromServer(`settings.item.${key}.title`, key);
}
