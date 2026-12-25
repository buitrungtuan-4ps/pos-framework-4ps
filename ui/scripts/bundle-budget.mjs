// The till's entry and the guest page's files have a weight budget (ADR-0320 decision 9, step 1.7).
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
// - **Guest files**: every file under `guest/`, which the cloud serves as it is (`include_str!`),
//   each gzipped and summed. The ceiling is the approved one (D-8, `islands.md` §4): framework-free
//   until it would pass it.
//
// Each ceiling is stated beside the figure it came from. It only ratchets down: when the build gets
// smaller, lower it in the same pull request; raising one is a decision a reviewer signs, with the
// reason in the comment. Run by `pnpm budget` after `pnpm build`, in the `ui` CI job.

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

const UI = fileURLToPath(new URL("..", import.meta.url));
const DIST = join(UI, "dist");
const GUEST = join(UI, "..", "guest");

/**
 * The till's entry, gzipped. 202,828 bytes on 2026-12-25 (one chunk with all three catalogues, and
 * the CSS); the ceiling is that plus 4%. A day of ordinary feature work added 2 kB, which a tighter
 * margin would have refused; a new dependency, an eagerly imported screen or a fourth catalogue
 * (19 kB for `ja` alone) does not fit in it.
 */
const TILL_ENTRY_GZIP_MAX = 210_941;

/**
 * The guest page, gzipped. 14,234 bytes on 2026-12-25 (the shell, script, stylesheet and three
 * catalogues); the ceiling is the approved one.
 */
const GUEST_GZIP_MAX = 15_000;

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

/** Every file under `dir`, as paths. */
function walk(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) =>
    entry.isDirectory() ? walk(join(dir, entry.name)) : [join(dir, entry.name)],
  );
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
const guest = walk(GUEST).reduce((sum, file) => sum + gzipped(file), 0);

const results = [
  report(`till entry (${entry.join(", ")})`, till, TILL_ENTRY_GZIP_MAX),
  report("guest files (guest/)", guest, GUEST_GZIP_MAX),
];
if (results.includes(false)) {
  console.error("\nbundle-budget: over budget. Load the new code later (a lazy route or an idle import),");
  console.error("or raise the ceiling in ui/scripts/bundle-budget.mjs with the reason beside it.");
  process.exit(1);
}
console.log("bundle-budget: ok");
