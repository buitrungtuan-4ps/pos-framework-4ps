// The words the console uses for a store capability (UX Phase 1, ux-hq #5, ux-global #10).
//
// The capability catalogue is served by the cloud from `pos-core`'s compiled table, in English and
// by key: `tables_enabled`, "Table service: a floor plan, …". The Configuration screen showed those
// as they came, so a Vietnamese owner read `kds_enabled` and an English sentence. The console now
// carries a title and a help line for each key, and a sentence for each inter-flag rule, in every
// language it ships. A key this console has no words for — a flag added by a newer cloud — shows
// the server's own key and description, so a new flag is never hidden, only untranslated.

import type { CapabilityFlag, CapabilityRule } from "../api/schemas";
import { tFromServer } from "../i18n";

/** A capability's name, as an owner would say it: "Table service", not `tables_enabled`. */
export function capabilityTitle(key: string): string {
  return tFromServer(`config.capabilities.flag.${key}.title`, key);
}

/** What turning the capability on does, in the console's language. */
export function capabilityHelp(flag: CapabilityFlag): string {
  return tFromServer(`config.capabilities.flag.${flag.key}.help`, flag.description);
}

/** An inter-flag rule a working set of switches breaks, in the console's language. */
export function capabilityRule(rule: CapabilityRule): string {
  return tFromServer(`config.capabilities.rule.${rule.id}`, rule.description);
}
