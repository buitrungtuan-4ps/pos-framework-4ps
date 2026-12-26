// @vitest-environment node
//
// The guest page draws with the shared palette and scale (DS-9, UI standard proposal v2 step 5.2).
// It is served unbuilt and loads one stylesheet, so `guest/style.css` declares the tokens it uses
// under their shared names; this holds each to the shared value, light and dark, so a brand change
// in `packages/shared/styles/` cannot miss the guest page. Every pair the page draws is one the
// contrast gate already holds (`wcag-contrast.mjs`).

import { describe, expect, it } from "vitest";

import { readGuestStyle, readStyles, tokenSets } from "../../packages/shared/scripts/token-parity.mjs";

const GUEST_CSS = readGuestStyle();
const DARK_SYSTEM = ':root:not([data-theme="light"])';

/** `--name: value` declarations whose value differs from `shared`'s, or that `shared` lacks. */
function drift(guest: ReadonlyMap<string, string>, shared: ReadonlyMap<string, string>): string[] {
  return [...guest].filter(([name, value]) => shared.get(name) !== value).map(([name, value]) => `${name}: ${value} (shared: ${shared.get(name) ?? "none"})`);
}

describe("the guest page's tokens", () => {
  const guest = tokenSets(GUEST_CSS);
  const shared = tokenSets(readStyles());
  const darkOf = (sets: ReturnType<typeof tokenSets>) => sets.darks.find(({ selector }) => selector === DARK_SYSTEM)?.tokens ?? new Map<string, string>();

  it("are the shared palette's and scale's names and values", () => {
    expect(guest.root.size).toBeGreaterThan(5);
    expect(drift(guest.root, shared.root)).toEqual([]);
    expect(drift(darkOf(guest), darkOf(shared))).toEqual([]);
  });

  it("re-point every colour for a dark system, and none that light does not set", () => {
    expect([...darkOf(guest).keys()].sort()).toEqual([...guest.light.keys()].sort());
  });

  it("are the only colours the page writes", () => {
    const rules = GUEST_CSS.replace(/\/\*[\s\S]*?\*\//g, "").replace(/:root[^{]*\{[^{}]*\}/g, "");
    expect(rules).not.toMatch(/#[0-9a-f]{3,8}\b|\b(?:oklch|rgba?|hsla?|color-mix)\(/i);
  });

  it("use only variables the page declares", () => {
    const used = new Set([...GUEST_CSS.matchAll(/var\((--[\w-]+)\)/g)].map((match) => match[1]));
    expect([...used].filter((name) => name !== undefined && !guest.root.has(name))).toEqual([]);
  });
});
