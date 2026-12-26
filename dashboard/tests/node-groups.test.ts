// The Settings area's node groups (step 4.3, ADR-0331): which drafts a group holds, when Apply may
// accept a stale draft, how a preview's merge patch reads, and who saved a draft, by name.

import { describe, expect, it } from "vitest";

import type { AdminIdentity, ConfigDraft } from "../src/api/schemas";
import { toggled } from "../src/lib/channels";
import { applyChoice, diffLines, draftList, draftCount, draftOf, nodeGroupOf, NODE_GROUPS, savedByName } from "../src/lib/node-groups";
import { MOVED, SCREENS } from "../src/state/screens";

function draft(node: string, stale = false): ConfigDraft {
  return {
    node,
    body: {},
    node_keys: [node],
    base_version_id: null,
    saved_by: "01ADMINAAAAAAAAAAAAAAAAAAA",
    save_time: "2026-12-26T01:00:00Z",
    stale,
  };
}

describe("node groups", () => {
  it("are named by the URL, and each counts the drafts of its own nodes", () => {
    const store = nodeGroupOf("store");
    expect(store?.nodes).toEqual(["store_profile", "locale"]);
    expect(nodeGroupOf("nope")).toBeNull();
    expect(nodeGroupOf(undefined)).toBeNull();
    const drafts = [draft("locale"), draft("channels")];
    expect(draftCount(NODE_GROUPS[0]!, drafts)).toBe(1);
    expect(draftOf(drafts, "locale")?.node).toBe("locale");
    expect(draftOf(null, "locale")).toBeUndefined();
  });

  it("apply a current draft as it is, and a stale one only after review, accepting it", () => {
    expect(applyChoice(draft("locale"), false)).toEqual({ allowed: true, acceptStale: false });
    expect(applyChoice(draft("locale"), true)).toEqual({ allowed: true, acceptStale: false });
    expect(applyChoice(draft("locale", true), false)).toEqual({ allowed: false, acceptStale: false });
    expect(applyChoice(draft("locale", true), true)).toEqual({ allowed: true, acceptStale: true });
  });

  it("read a preview's merge patch as dotted leaves, removals included", () => {
    expect(diffLines({ locale: { timezone: "Asia/Tokyo", currency_code: "JPY" }, store_profile: null })).toEqual([
      { path: "locale.currency_code", value: '"JPY"' },
      { path: "locale.timezone", value: '"Asia/Tokyo"' },
      { path: "store_profile", value: null },
    ]);
    expect(diffLines({})).toEqual([]);
    expect(diffLines(null)).toEqual([]);
  });

  it("say who saved a draft by name, else email, else the id", () => {
    const admins = [
      { id: "a1", name: "Lan", email: "lan@example.test" },
      { id: "a2", name: "", email: "minh@example.test" },
    ] as unknown as AdminIdentity[];
    expect(savedByName("a1", admins)).toBe("Lan");
    expect(savedByName("a2", admins)).toBe("minh@example.test");
    expect(savedByName("a3", admins)).toBe("a3");
    expect(savedByName("a1", null)).toBe("a1");
  });

  it("read a list from a draft's body, strings only, and toggle an entry in a list", () => {
    const held = { ...draft("channels"), body: { enabled: ["SALES_CHANNEL_DINE_IN", 7] } };
    expect(draftList(held, "enabled")).toEqual(["SALES_CHANNEL_DINE_IN"]);
    expect(draftList(held, "accepted")).toBeNull();
    expect(draftList(undefined, "enabled")).toBeNull();
    expect(toggled(["a", "b"], "a")).toEqual(["b"]);
    expect(toggled(["a"], "b")).toEqual(["a", "b"]);
    expect(nodeGroupOf("channels")?.nodes).toEqual(["channels", "tender"]);
  });
});

describe("the raw configuration editor (step 4.5)", () => {
  it("is the Settings area's Advanced, and its old address still lands", () => {
    expect(SCREENS.config.path).toBe("/settings/advanced");
    expect(MOVED["/config"]).toBe("config");
  });
});
