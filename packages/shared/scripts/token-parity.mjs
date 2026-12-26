// The dark-parity gate for the design tokens (ADR-0320 decisions 3 and 9, DS-27).
//
// The dark palette is written twice — once under `prefers-color-scheme: dark`, once under an
// explicit `data-theme="dark"` — because the guest page still reaches browsers without
// `light-dark()`. What keeps three hand-written blocks honest is checking them, so this asks:
//
// 1. Every colour token the light palette declares has a value in both dark blocks, and every
//    token a dark block declares has a light value. A colour defined only in light would render
//    in its light value on a dark page; one defined only in dark would be unset in light.
// 2. The two dark blocks hold identical values, so a viewer who chose dark and one whose system
//    is dark see the same product.
// 3. Every variable a Tailwind theme variable reads (`--color-surface: var(--surface)`) is
//    declared somewhere. A forward to nothing builds without a warning and paints nothing.
//
// A "colour token" is a `:root` property whose value holds a colour, so a shadow counts (it is
// re-pointed per theme for the same reason) and a plain size in `scale.css` does not.
//
// It reads every stylesheet under `packages/shared/styles/` as one text, so it holds whichever file
// a block lives in. Run by `ui/unit/token-parity.test.ts`, inside `pnpm test` and so `pnpm build`.
// `wcag-contrast.mjs` checks the first two points over the same blocks for its own audit.

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const STYLES = fileURLToPath(new URL("../styles/", import.meta.url));

const LIGHT = ":root";
const DARK_SYSTEM = ':root:not([data-theme="light"])';
const DARK_CHOSEN = ':root[data-theme="dark"]';

/** A value that paints a colour: a colour function or a hex literal. */
const COLOUR = /\b(?:oklch|oklab|rgba?|hsla?|lab|lch|color-mix|color)\(|#[0-9a-f]{3,8}\b/i;

/** Every stylesheet under `packages/shared/styles/`, in name order, as one text. */
export function readStyles() {
  return readdirSync(STYLES)
    .filter((name) => name.endsWith(".css"))
    .sort()
    .map((name) => readFileSync(join(STYLES, name), "utf8"))
    .join("\n");
}

/** The guest page's stylesheet, which declares the shared tokens it uses under their shared names. */
export function readGuestStyle() {
  return readFileSync(fileURLToPath(new URL("../../../guest/style.css", import.meta.url)), "utf8");
}

/** The bodies of every rule whose selector is exactly `selector`, comments removed. */
function bodies(css, selector) {
  const found = [];
  const re = /([^{};]+)\{([^{}]*)\}/g;
  let match;
  while ((match = re.exec(css)) !== null) {
    if (match[1].trim() === selector) {
      found.push(match[2]);
    }
  }
  return found;
}

/** `--name: value` pairs a rule body declares, values with their whitespace flattened. */
function declarations(body) {
  const map = new Map();
  for (const match of body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) {
    map.set(match[1], match[2].replace(/\s+/g, " ").trim());
  }
  return map;
}

/** The light, system-dark and chosen-dark palettes, plus what the theme reads and declares. */
export function tokenSets(raw) {
  const css = raw.replace(/\/\*[\s\S]*?\*\//g, " ");
  const root = new Map(bodies(css, LIGHT).flatMap((body) => [...declarations(body)]));
  const light = new Map([...root].filter(([, value]) => COLOUR.test(value)));
  const darks = [DARK_SYSTEM, DARK_CHOSEN].map((selector) => {
    const found = bodies(css, selector);
    return { selector, count: found.length, tokens: declarations(found.join(";")) };
  });
  const theme = new Map(
    [...css.matchAll(/@theme\b[^{]*\{([^{}]*)\}/g)].flatMap((match) => [...declarations(match[1])]),
  );
  return { root, light, darks, theme };
}

/** Every way the tokens break parity, one sentence each; empty when they hold. */
export function parityProblems(raw) {
  const { root, light, darks, theme } = tokenSets(raw);
  const problems = [];
  if (light.size === 0) {
    problems.push(`no colour token is declared on \`${LIGHT}\``);
  }
  for (const { selector, count, tokens } of darks) {
    if (count !== 1) {
      problems.push(`\`${selector}\` must be one rule, found ${count}`);
      continue;
    }
    for (const name of light.keys()) {
      if (!tokens.has(name)) {
        problems.push(`\`${name}\` has a light value and none in \`${selector}\``);
      }
    }
    for (const name of tokens.keys()) {
      if (!light.has(name)) {
        problems.push(`\`${name}\` is in \`${selector}\` and has no light colour value`);
      }
    }
  }
  const [system, chosen] = darks.map(({ tokens }) => tokens);
  for (const [name, value] of system) {
    if (chosen.has(name) && chosen.get(name) !== value) {
      problems.push(`\`${name}\` differs between the dark blocks: \`${value}\` and \`${chosen.get(name)}\``);
    }
  }
  for (const [name, value] of theme) {
    for (const match of value.matchAll(/var\(\s*(--[\w-]+)/g)) {
      if (!theme.has(match[1]) && !root.has(match[1])) {
        problems.push(`\`${name}\` reads \`${match[1]}\`, which no theme or \`${LIGHT}\` rule declares`);
      }
    }
  }
  return problems;
}
