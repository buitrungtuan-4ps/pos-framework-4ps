// The capability form's rules (§10; lib/capability-form.ts), and the switches a `capabilities` draft
// holds (step 4.3): one form for Config's raw editor and the Settings area's Features group.

import { describe, expect, it } from "vitest";

import type { CapabilityCatalogue } from "../src/api/schemas";
import { QR_ORDERING_SWITCH } from "../src/api/types";
import { flagChanges, formFlagsOf, presetFlags, presetOffered, seedFlags, sentFlags, violatedRules } from "../src/lib/capability-form";
import { draftFlags } from "../src/screens/settings-area/CapabilitiesEditor";

const flag = (key: string, default_on = false, offered = true) => ({ key, default_on, offered, description: key });
const catalogue = {
  flags: [
    flag("tables_enabled", true),
    flag("seats_enabled"),
    flag("tips_enabled"),
    flag("pay_first_enabled", false, false),
    flag(QR_ORDERING_SWITCH),
  ],
  presets: [
    { id: "counter", keys: ["tips_enabled"] },
    { id: "qr_only", keys: [QR_ORDERING_SWITCH] },
  ],
  rules: [{ id: "seats.requires.tables", description: "seats need tables" }],
} as unknown as CapabilityCatalogue;

describe("the capability form", () => {
  it("offers every flag a release reads but QR ordering's, and a preset only if it turns one on", () => {
    expect(formFlagsOf(catalogue).map((entry) => entry.key)).toEqual(["tables_enabled", "seats_enabled", "tips_enabled"]);
    expect(presetOffered(catalogue, catalogue.presets[0]!)).toBe(true);
    expect(presetOffered(catalogue, catalogue.presets[1]!)).toBe(false);
    expect(presetFlags(catalogue, catalogue.presets[0]!)).toEqual({ tables_enabled: false, seats_enabled: false, tips_enabled: true });
  });

  it("opens on a draft's switches over the effective ones, and lists what a write changes", () => {
    const effective = { tips_enabled: false };
    const seeded = seedFlags(catalogue, effective, { tips_enabled: true });
    expect(seeded).toEqual({ tables_enabled: true, seats_enabled: false, tips_enabled: true });
    expect(flagChanges(catalogue, effective, seeded)).toEqual([{ key: "tips_enabled", before: false, after: true }]);
  });

  it("previews a broken rule, and turns a stored pay-first off when tables stay on", () => {
    expect(violatedRules(catalogue, { seats_enabled: true, tables_enabled: false }).map((rule) => rule.id)).toEqual(["seats.requires.tables"]);
    expect(sentFlags(catalogue, { pay_first_enabled: true }, { tables_enabled: true })).toEqual({ tables_enabled: true, pay_first_enabled: false });
  });

  it("reads a draft's switches, ignoring anything that is not a boolean", () => {
    const draft = { node: "capabilities", body: { flags: { tips_enabled: true, odd: "x" } } } as never;
    expect(draftFlags(draft)).toEqual({ tips_enabled: true });
    expect(draftFlags(undefined)).toBeNull();
  });
});
