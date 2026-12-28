// The capability form's rules (§10; ADR-0071), as pure functions of the catalogue, the store's
// effective (composed) config and the form's switches. Config's raw editor and the Settings area's
// Features group (step 4.3) draw the same form from them.
//
// The form offers every flag in the catalogue but QR ordering's, which is one switch with
// `qr.enabled` and the QR channel following it (ADR-0160 decision 5) and is offered in the Settings
// area's QR ordering group, beside its guardrails. Left out of the form, it is also left out of what a preset sets:
// a preset names no QR flag, so applying one would have switched a store's QR ordering off.
//
// Nor does the form offer a flag no release reads, which the catalogue marks `offered: false`
// (ADR-0160 decision 5: every switch the console offers changes behaviour at the edge). Left out of
// the form, such a flag is left out of what a preset sets and of what a publish sends, so a store's
// stored value stays as it is. A store that has one on is told so in one muted line. One exception
// keeps table service reachable: table service excludes pay-first (§10), so a publish that leaves
// tables on for a store whose stored pay-first is on turns pay-first off too, and the line says so.
// A preset that turns on none of the offered switches is not offered either: it would only turn
// every switch off.

import type { CapabilityCatalogue, CapabilityFlag, CapabilityPreset, CapabilityRule } from "../api/schemas";
import { QR_ORDERING_SWITCH, type Json } from "../api/types";

/** The form's switches: flag key to on or off. */
export type Flags = Readonly<Record<string, boolean>>;

// The two flags of the one rule a hidden switch takes part in: table service excludes pay-first.
export const PAY_FIRST = "pay_first_enabled";
export const TABLES = "tables_enabled";

// A client-side mirror of the §10 inter-flag rules (`pos-core`'s `RULES`), keyed by rule id, so the
// editor can preview a conflict the instant a toggle creates it. This is a UX convenience only — the
// server re-runs the real `conflicts` on publish and returns a 422, so it stays authoritative. A rule
// the server serves but this map does not know is treated as satisfied here (never a false block) and
// is still enforced on publish.
const CONFLICT_CHECKS: Record<string, (on: (key: string) => boolean) => boolean> = {
  // `pay_first_enabled` is offered again since a settle reads it (ADR-0222), so the form holds it and
  // this previews the conflict; `clearsPayFirst` applies only to a catalogue that does not offer it.
  // The cloud still applies the rule on publish.
  "pay_first.excludes.tables": (on) => !(on("pay_first_enabled") && on("tables_enabled")),
  "seats.requires.tables": (on) => !on("seats_enabled") || on("tables_enabled"),
};

/** The flags the form offers: every one a release reads, but QR ordering's switch. */
export function formFlagsOf(catalogue: CapabilityCatalogue): readonly CapabilityFlag[] {
  return catalogue.flags.filter((flag) => flag.key !== QR_ORDERING_SWITCH && flag.offered !== false);
}

/**
 * A top-level boolean flag of the effective config, falling to the flag's declared default when the
 * document does not name it — the same "unnamed falls to default" contract the edge's `from_flags`
 * reader keeps (ADR-0071).
 */
export function flagIn(effective: Json | null, key: string, defaultOn: boolean): boolean {
  if (effective !== null && typeof effective === "object" && !Array.isArray(effective)) {
    const value = (effective as { [key: string]: Json })[key];
    if (typeof value === "boolean") {
      return value;
    }
  }
  return defaultOn;
}

/** The switches the form opens on: a saved draft's where it names one, else the effective ones. */
export function seedFlags(catalogue: CapabilityCatalogue, effective: Json | null, seed?: Flags | null): Flags {
  const seeded: Record<string, boolean> = {};
  for (const flag of formFlagsOf(catalogue)) {
    seeded[flag.key] = seed?.[flag.key] ?? flagIn(effective, flag.key, flag.default_on);
  }
  return seeded;
}

/** Whether the form offers `preset`: it turns on at least one switch the form offers. */
export function presetOffered(catalogue: CapabilityCatalogue, preset: CapabilityPreset): boolean {
  const offered = new Set(formFlagsOf(catalogue).map((flag) => flag.key));
  return preset.keys.some((key) => offered.has(key));
}

/** A preset sets every switch: on for the keys it names, off for the rest. */
export function presetFlags(catalogue: CapabilityCatalogue, preset: CapabilityPreset): Flags {
  const on = new Set(preset.keys);
  return Object.fromEntries(formFlagsOf(catalogue).map((flag) => [flag.key, on.has(flag.key)]));
}

/**
 * Whether a publish also turns the store's stored pay-first off.
 *
 * Table service excludes pay-first (§10's `pay_first.excludes.tables`). Where the catalogue does not
 * offer pay-first, a store that has it on, from a Counter preset, could not otherwise turn table
 * service back on: the cloud would refuse the publish and nothing would clear the flag. Nothing reads
 * the flag, so turning it off changes nothing else. Only in this case: an unread flag stays unwritten
 * otherwise.
 */
export function clearsPayFirst(catalogue: CapabilityCatalogue, effective: Json | null, flags: Flags): boolean {
  const payFirst = catalogue.flags.find((flag) => flag.key === PAY_FIRST);
  return (
    payFirst !== undefined &&
    payFirst.offered === false &&
    flagIn(effective, PAY_FIRST, payFirst.default_on) &&
    flags[TABLES] === true
  );
}

/** What a write sends: the form's switches, and pay-first off where `clearsPayFirst` says so. */
export function sentFlags(catalogue: CapabilityCatalogue, effective: Json | null, flags: Flags): Record<string, boolean> {
  return clearsPayFirst(catalogue, effective, flags) ? { ...flags, [PAY_FIRST]: false } : { ...flags };
}

/**
 * The flags no release reads that this store has on: set before the console stopped offering them,
 * usually by a preset that named them. Pay-first is said differently while a write would turn it off.
 */
export function unusedFlagsOn(catalogue: CapabilityCatalogue, effective: Json | null, flags: Flags): string[] {
  const clears = clearsPayFirst(catalogue, effective, flags);
  return catalogue.flags
    .filter((flag) => flag.offered === false && flagIn(effective, flag.key, flag.default_on))
    .filter((flag) => !(flag.key === PAY_FIRST && clears))
    .map((flag) => flag.key);
}

/** The §10 rules the switches break: server-served descriptions, client-mirrored checks. */
export function violatedRules(catalogue: CapabilityCatalogue, flags: Flags): CapabilityRule[] {
  const isOn = (key: string) => flags[key] ?? false;
  return catalogue.rules.filter((rule) => {
    const check = CONFLICT_CHECKS[rule.id];
    return check ? !check(isOn) : false;
  });
}

/** One switch a write changes. */
export type FlagChange = { readonly key: string; readonly before: boolean; readonly after: boolean };

/** The switches whose value differs from the effective config: what a write changes. */
export function flagChanges(catalogue: CapabilityCatalogue, effective: Json | null, flags: Flags): FlagChange[] {
  return [
    ...formFlagsOf(catalogue)
      .map((flag) => ({
        key: flag.key,
        before: flagIn(effective, flag.key, flag.default_on),
        after: flags[flag.key] ?? flag.default_on,
      }))
      .filter((row) => row.before !== row.after),
    ...(clearsPayFirst(catalogue, effective, flags) ? [{ key: PAY_FIRST, before: true, after: false }] : []),
  ];
}
