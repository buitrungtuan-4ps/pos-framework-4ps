// The console's focus-ring gate: `--focus` clears 3:1 on every ground and stays clear of danger.
//
// `packages/shared/scripts/wcag-contrast.mjs` gates the shared tokens, and runs first in
// `pnpm contrast`. The console declares its own `--focus` in `src/app.css` until the shared
// `tokens.css` carries one, so that gate cannot see it; this one reads the ring's colour from
// `app.css` and the grounds and `danger` from `tokens.css`, in all three palettes, and holds two
// rules:
//
// - **3:1 against each ground the ring is drawn over** (WCAG 2.2 SC 1.4.11, the non-text minimum).
//   The ring sits 2 px outside the control (`outline-offset`), so what touches it is the page, a
//   card, or a selected row's tint, never the control's own fill.
// - **At least 90° of hue from `danger`.** The ring used to be the accent, at `danger`'s own hue, so
//   a focused field read as a field in error. A contrast ratio cannot see that: two reds of one
//   lightness pass against the page equally well.
//
// It also checks that the console's `:focus-visible` rule draws in `--color-focus`, so the token
// cannot pass here while the ring is painted in something else.
//
// The colour maths is the shared gate's (the Oklab matrix and WCAG 2.1 luminance). It is the second
// copy; the shared gate takes over this check once the token is shared, and this file goes.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const read = (path) => readFileSync(fileURLToPath(new URL(path, import.meta.url)), "utf8");
const APP = read("../src/app.css");
const TOKENS = read("../../packages/shared/styles/tokens.css");

function oklchToSrgb(L, C, H) {
  const h = (H * Math.PI) / 180;
  const a = C * Math.cos(h);
  const b = C * Math.sin(h);
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const enc = (c) => {
    const x = Math.min(1, Math.max(0, c));
    return x <= 0.0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - 0.055;
  };
  return [
    enc(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
    enc(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
    enc(-0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s),
  ];
}

function luminance([r, g, b]) {
  const lin = (c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
}

function ratio(fg, bg) {
  const a = luminance(oklchToSrgb(...fg)) + 0.05;
  const b = luminance(oklchToSrgb(...bg)) + 0.05;
  return Math.max(a, b) / Math.min(a, b);
}

function hueDistance(a, b) {
  const d = Math.abs(a - b) % 360;
  return d > 180 ? 360 - d : d;
}

// The oklch tokens every rule whose selector is `selector` declares (`app.css` has two `:root`
// rules: the colour scheme, and the ring).
function palette(css, selector, file) {
  const tokens = {};
  let start = css.indexOf(selector);
  if (start < 0) {
    throw new Error(`${file} has no \`${selector}\` rule`);
  }
  while (start >= 0) {
    const body = css.slice(css.indexOf("{", start) + 1, css.indexOf("}", start));
    for (const m of body.matchAll(/--([\w-]+):\s*oklch\(\s*([\d.]+)\s+([\d.]+)\s+([\d.]+)/g)) {
      tokens[m[1]] = [Number(m[2]), Number(m[3]), Number(m[4])];
    }
    start = css.indexOf(selector, start + selector.length);
  }
  return tokens;
}

// Named rather than discovered, so a deleted block fails here instead of shrinking the check.
const BLOCKS = {
  Light: ":root {",
  "Dark (system)": ':root:not([data-theme="light"]) {',
  "Dark (chosen)": ':root[data-theme="dark"] {',
};
const GROUNDS = ["canvas", "surface", "surface-raised", "selected"];
const NON_TEXT = 3;
const FOCUS_HUE_DISTANCE = 90;
let failures = 0;

function check(ok, line) {
  if (!ok) {
    failures += 1;
  }
  console.log(`  ${ok ? "ok " : "FAIL"}  ${line}`);
}

for (const [theme, selector] of Object.entries(BLOCKS)) {
  console.log(`\n${theme}`);
  const focus = palette(APP, selector, "app.css").focus;
  const shared = palette(TOKENS, selector, "tokens.css");
  if (focus === undefined) {
    throw new Error(`${theme}: \`--focus\` missing from app.css`);
  }
  for (const ground of [...GROUNDS, "danger"]) {
    if (shared[ground] === undefined) {
      throw new Error(`${theme}: \`--${ground}\` missing from tokens.css`);
    }
  }
  for (const ground of GROUNDS) {
    const r = ratio(focus, shared[ground]);
    check(r >= NON_TEXT, `focus on ${ground}: ${r.toFixed(2)}:1 (need ${NON_TEXT})`);
  }
  const apart = hueDistance(focus[2], shared.danger[2]);
  check(
    apart >= FOCUS_HUE_DISTANCE,
    `focus hue from danger: ${apart.toFixed(0)}° (need ${FOCUS_HUE_DISTANCE}°)`,
  );
}

const ring = /:focus-visible\s*\{[^}]*outline:[^;}]*var\(--color-focus\)/.test(APP);
console.log("");
check(ring, "app.css `:focus-visible` draws its outline in `--color-focus`");

if (failures > 0) {
  console.error(
    `\nfocus-contrast: ${failures} check(s) failed — the focus ring below 3:1, its hue too near danger, or not drawn in \`--focus\``,
  );
  process.exit(1);
}
console.log(
  "\nfocus-contrast: ok — the focus ring clears 3:1 and stays clear of danger in all three palettes.",
);
