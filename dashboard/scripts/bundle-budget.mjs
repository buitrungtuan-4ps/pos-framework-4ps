// The console's entry has a weight budget (ADR-0320 decision 9, step 1.7).
//
// The entry is what a manager's browser downloads before the first screen: the script and
// stylesheets `dist/index.html` loads (its `src`, `modulepreload` and stylesheet links), gzipped
// at level 9 as the till's `bundle-budget.mjs` measures. A lazy route and a language catalogue
// loaded on demand are not entry. No catalogue is: each language is a filled chunk of its own,
// fetched when wanted (step 4.6, `scripts/filled-catalogues.mjs`), which met `system-architecture.md`
// §8's target of 90 kB.
//
// The ceiling is stated beside the figure it came from and only ratchets down: when the build gets
// smaller, lower it in the same pull request; raising it is a decision a reviewer signs, with the
// reason in the comment. Run by `pnpm budget` after `pnpm build`, in the `dashboard` CI job.
// It reads only `dashboard/`, so it holds in the image condition too.

import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

const DIST = fileURLToPath(new URL("../dist", import.meta.url));

/**
 * The console's entry, gzipped. 74,521 bytes on 2026-12-25 once the catalogues left it (157,459
 * before, 110 kB of it the chunk carrying the English catalogue); the ceiling is that plus 4%, room
 * for ordinary feature work and not for a new dependency, a catalogue or a route pulled out of its
 * lazy chunk.
 */
const CONSOLE_ENTRY_GZIP_MAX = 77_501;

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
const bytes = entry.reduce((sum, file) => sum + gzipSync(readFileSync(join(DIST, file)), { level: 9 }).length, 0);
const kb = (n) => `${(n / 1000).toFixed(1)} kB`;
const holds = bytes <= CONSOLE_ENTRY_GZIP_MAX;
console.log(
  `  ${holds ? "ok  " : "FAIL"}  console entry (${entry.length} files): ${kb(bytes)} gzip of ${kb(CONSOLE_ENTRY_GZIP_MAX)} allowed (${CONSOLE_ENTRY_GZIP_MAX - bytes} bytes left)`,
);
if (!holds) {
  console.error("\nbundle-budget: over budget. Load the new code later (a lazy route), or raise the");
  console.error("ceiling in dashboard/scripts/bundle-budget.mjs with the reason beside it.");
  process.exit(1);
}
console.log("bundle-budget: ok");
