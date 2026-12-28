// The till's entry has a weight budget (ADR-0320 decision 9, step 1.7).
//
// Boot weight is not on the 10 ms tap path, so the tap gate never sees it grow: a dependency, a
// catalogue or an eagerly imported screen adds a few kilobytes at a time until a till on a slow
// store network takes seconds to start. So the weight is measured where it is decided, after
// `vite build`, and a pull request that adds to it fails here, where the reviewer can weigh it.
//
// - **Till entry**: the script and stylesheets `dist/index.html` loads before the first screen
//   (its `src`, `modulepreload` and stylesheet links), gzipped at level 9 as `till-rules.mjs`
//   measures. A chunk loaded later (the QR code) is not entry. The rules module's WebAssembly is
//   left out: it has its own ceiling in `till-rules.mjs` (ADR-0202) and loads after first paint.
//
// - **Fonts** (ADR-0341 decision 5): the till's Noto Sans subsets as built into `dist/assets/`, in
//   bytes on disk (a `woff2` is already compressed, so it is not gzipped again), with a ceiling per
//   script and one on their sum. A font file that belongs to no script below fails, so a CJK face
//   dropped in "to be safe" cannot add megabytes to every store's binary unnoticed. Fonts are not
//   entry: a browser fetches a face only when its `unicode-range` is painted, after first paint.
//
// The guest page's own files and each of its catalogues are held in
// `crates/pos-cloud/src/qr_http/page.rs`, beside the `include_str!` that serves them (ADR-0324
// decision 2), so they are not measured here.
//
// Each ceiling is stated beside the figure it came from. It only ratchets down: when the build gets
// smaller, lower it in the same pull request; raising one is a decision a reviewer signs, with the
// reason in the comment. Run by `pnpm budget` after `pnpm build`, in the `ui` CI job.

import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

const UI = fileURLToPath(new URL("..", import.meta.url));
const DIST = join(UI, "dist");

/**
 * The till's entry, gzipped. 202,828 bytes on 2026-12-25 (one chunk with all three catalogues, and
 * the CSS), held to that plus 4% by step 1.7, then raised once to 212 × 1024 by ADR-0333 for the kit's
 * adoption in phases 2 and 3. Phase 3 has ended and phase 6 moved every catalogue but `en` into its
 * own lazy chunk (step 6.1) and the rare screens into theirs (step 6.2): 157,804 bytes on 2026-12-28.
 * As ADR-0333 says, the ceiling now falls to that plus 2,048 and only falls again. A new dependency or
 * an eagerly imported screen still has to fit; a new language does not count here, since it is its
 * own chunk.
 */
const TILL_ENTRY_GZIP_MAX = 159_852;

/**
 * The till's fonts, per script, in bytes on disk: Noto Sans v42's variable subsets as served by
 * Google Fonts on 2026-12-28 (the console's files byte for byte, `ui/src/fonts/README.md`). Each
 * ceiling is the measurement rounded up to the next KiB; it only ratchets down, and a new script is
 * a new entry here with its own record (Thai, Devanagari and Arabic come with the country module
 * that needs them; Japanese is the owner's to decide, ADR-0341 decision 6).
 */
const FONT_SCRIPTS = [
  // latin 35,820 + latin-ext 167,960. An English till fetches only the first.
  { script: "Latin", subsets: ["latin", "latin-ext"], max: 200 * 1024 },
  // 14,456: with Latin, 50,276 bytes is what a Vietnamese till fetches, once per release.
  { script: "Vietnamese", subsets: ["vietnamese"], max: 15 * 1024 },
  // cyrillic 20,080 + cyrillic-ext 70,680.
  { script: "Cyrillic", subsets: ["cyrillic", "cyrillic-ext"], max: 89 * 1024 },
  // 21,776.
  { script: "Greek", subsets: ["greek"], max: 22 * 1024 },
];

/** All of the till's fonts together: 330,772 bytes, the sum above. */
const FONTS_TOTAL_MAX = 324 * 1024;

/** A built font: Vite's `<name>-<8-character hash>.<ext>`. */
const FONT_FILE = /^(.+)-[\w-]{8}\.(?:woff2?|ttf|otf)$/;

const gzipped = (path) => gzipSync(readFileSync(path), { level: 9 }).length;

/** The files `index.html` loads before anything else: module scripts, preloads and stylesheets. */
function entryFiles(html) {
  const files = new Set();
  for (const tag of html.match(/<(?:script|link)\b[^>]*>/g) ?? []) {
    const loads = /\btype="module"/.test(tag) || /\brel="(?:modulepreload|stylesheet)"/.test(tag);
    const path = /\b(?:src|href)="\/?([^"]+\.(?:js|css))"/.exec(tag)?.[1];
    if (loads && path !== undefined) files.add(path);
  }
  return [...files];
}

const kb = (bytes) => `${(bytes / 1000).toFixed(1)} kB`;

/** One budget's line, and whether it holds. */
function report(name, bytes, max) {
  const holds = bytes <= max;
  console.log(`  ${holds ? "ok  " : "FAIL"}  ${name}: ${kb(bytes)} gzip of ${kb(max)} allowed (${max - bytes} bytes left)`);
  return holds;
}

let html;
try {
  html = readFileSync(join(DIST, "index.html"), "utf8");
} catch {
  console.error("bundle-budget: no dist/index.html — run `pnpm build` first");
  process.exit(1);
}
const entry = entryFiles(html);
if (entry.length === 0) {
  console.error("bundle-budget: dist/index.html loads no script or stylesheet, so this measured nothing");
  process.exit(1);
}
const till = entry.reduce((sum, file) => sum + gzipped(join(DIST, file)), 0);

const results = [
  report(`till entry (${entry.join(", ")})`, till, TILL_ENTRY_GZIP_MAX),
];

/** Bytes on disk, for a file that is already compressed. */
function reportBytes(name, bytes, max) {
  const holds = bytes <= max;
  console.log(`  ${holds ? "ok  " : "FAIL"}  ${name}: ${kb(bytes)} of ${kb(max)} allowed (${max - bytes} bytes left)`);
  return holds;
}

const assets = join(DIST, "assets");
const fonts = readdirSync(assets)
  .map((file) => [file, FONT_FILE.exec(file)?.[1]])
  .filter(([, name]) => name !== undefined);
let fontsTotal = 0;
for (const { script, subsets, max } of FONT_SCRIPTS) {
  const names = new Set(subsets.map((subset) => `noto-sans-${subset}`));
  const files = fonts.filter(([, name]) => names.has(name));
  const bytes = files.reduce((sum, [file]) => sum + statSync(join(assets, file)).size, 0);
  fontsTotal += bytes;
  results.push(reportBytes(`fonts, ${script} (${files.length} file${files.length === 1 ? "" : "s"})`, bytes, max));
}
const known = new Set(FONT_SCRIPTS.flatMap(({ subsets }) => subsets.map((subset) => `noto-sans-${subset}`)));
for (const [file, name] of fonts) {
  if (!known.has(name)) {
    console.log(`  FAIL  fonts: ${file} belongs to no script in FONT_SCRIPTS (ADR-0341 decision 5)`);
    results.push(false);
  }
}
results.push(reportBytes("fonts, all scripts", fontsTotal, FONTS_TOTAL_MAX));
if (results.includes(false)) {
  console.error("\nbundle-budget: over budget. Load the new code later (a lazy route or an idle import),");
  console.error("or raise the ceiling in ui/scripts/bundle-budget.mjs with the reason beside it.");
  console.error("A font over its script's ceiling, or of a script not listed, needs its own record first.");
  process.exit(1);
}
console.log("bundle-budget: ok");
