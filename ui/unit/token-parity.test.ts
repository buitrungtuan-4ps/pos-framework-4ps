// @vitest-environment node
//
// The dark-parity gate (ADR-0320 decision 9): every colour token has a light value and both dark
// values, the two dark blocks agree, and every variable a theme utility forwards to exists. Run
// here so it is part of `pnpm test`, and so of `pnpm build` and the `ui` CI job, which runs on any
// change under `packages/shared/`. In Node rather than jsdom, because it reads the stylesheets from disk:
// Vitest hands a `?raw` stylesheet import over as an empty string.

import { describe, expect, it } from "vitest";

import { parityProblems, readStyles, tokenSets } from "../../packages/shared/scripts/token-parity.mjs";

/** A small stylesheet with the real file's shape: a theme, a light block, the two dark blocks. */
const SYSTEM_DARK = "--surface: oklch(0.2 0 0); --elevation-raised: 0 1px 2px oklch(0 0 0 / 0.5);";

function sheet({
  theme = "--color-surface: var(--surface); --shadow-raised: var(--elevation-raised);",
  light = "--surface: oklch(1 0 0); --elevation-raised: 0 1px 2px oklch(0 0 0 / 0.1);",
  system = SYSTEM_DARK,
  chosen = system,
}: { theme?: string; light?: string; system?: string; chosen?: string } = {}): string {
  return `@theme { ${theme} }
/* A comment that says :root { --ghost: red; } is not a rule. */
:root { ${light} }
@media (prefers-color-scheme: dark) {
  :root:not([data-theme="light"]) { ${system} }
}
:root[data-theme="dark"] { ${chosen} }`;
}

describe("the shared tokens", () => {
  it("hold parity", () => {
    expect(parityProblems(readStyles())).toEqual([]);
  });

  it("are found, so this cannot pass by reading nothing", () => {
    const { light, darks, theme } = tokenSets(readStyles());
    expect(light.size).toBeGreaterThan(20);
    expect(darks.map(({ count, tokens }) => [count, tokens.size])).toEqual([
      [1, light.size],
      [1, light.size],
    ]);
    expect(theme.get("--color-surface")).toBe("var(--surface)");
  });
});

describe("the parity gate", () => {
  it("passes a sheet that holds parity", () => {
    expect(parityProblems(sheet())).toEqual([]);
  });

  it("fails a colour with a light value and no dark one", () => {
    const light = "--surface: oklch(1 0 0); --elevation-raised: 0 1px oklch(0 0 0); --warning: oklch(0.9 0.1 85);";
    expect(parityProblems(sheet({ light }))).toEqual([
      '`--warning` has a light value and none in `:root:not([data-theme="light"])`',
      '`--warning` has a light value and none in `:root[data-theme="dark"]`',
    ]);
  });

  it("fails a colour defined only for dark", () => {
    const system = "--surface: oklch(0.2 0 0); --elevation-raised: 0 1px oklch(0 0 0); --info: oklch(0.3 0.1 250);";
    expect(parityProblems(sheet({ system }))).toEqual([
      '`--info` is in `:root:not([data-theme="light"])` and has no light colour value',
      '`--info` is in `:root[data-theme="dark"]` and has no light colour value',
    ]);
  });

  it("fails dark blocks that have drifted apart", () => {
    const chosen = "--surface: oklch(0.25 0 0); --elevation-raised: 0 1px 2px oklch(0 0 0 / 0.5);";
    expect(parityProblems(sheet({ chosen }))).toEqual([
      "`--surface` differs between the dark blocks: `oklch(0.2 0 0)` and `oklch(0.25 0 0)`",
    ]);
  });

  it("fails a theme utility that forwards to nothing", () => {
    const theme = "--color-surface: var(--surface); --color-scrim: var(--scrim);";
    expect(parityProblems(sheet({ theme }))).toEqual([
      "`--color-scrim` reads `--scrim`, which no theme or `:root` rule declares",
    ]);
  });

  it("asks no dark value of a size, and accepts a forward to one", () => {
    const light = "--surface: oklch(1 0 0); --elevation-raised: 0 1px oklch(0 0 0); --size-page: 80rem;";
    const theme = "--color-surface: var(--surface); --container-page: var(--size-page);";
    const system = "--surface: oklch(0.2 0 0); --elevation-raised: 0 1px oklch(0 0 0);";
    expect(parityProblems(sheet({ light, theme, system }))).toEqual([]);
  });

  it("fails a missing or doubled dark block", () => {
    const css = sheet().replace(/:root\[data-theme="dark"\] \{[^}]*\}/, "");
    expect(parityProblems(css)).toEqual(['`:root[data-theme="dark"]` must be one rule, found 0']);
  });
});
