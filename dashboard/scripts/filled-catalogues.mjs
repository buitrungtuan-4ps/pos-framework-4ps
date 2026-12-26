// One filled catalogue per language, built at build time (ADR-0320, step 4.6).
//
// `en` is the floor every key falls back to (ADR-0020). The console used to carry it in the entry
// chunk so `t()` could fall back at run time, which made a Vietnamese manager download English and
// Vietnamese before the first screen. Here the fallback happens once, in the build: each language's
// module is its own catalogue with English written in for every key it lacks, so the page loads only
// the active language's chunk and never needs English beside it.
//
// `import("virtual:catalogue/vi")` resolves to that module; `src/i18n/catalogues.d.ts` types it.
// Vite and Vitest both use this plugin, so a test reads exactly what the build ships.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const PREFIX = "virtual:catalogue/";
const RESOLVED = "\0catalogue:";
/** The languages the console ships, as `src/i18n/index.ts` lists them. */
const LANGUAGES = new Set(["en", "vi", "ja"]);

/**
 * `catalogue` with `floor`'s message for every key it lacks, in `floor`'s key order. A key only
 * `catalogue` has is dropped: the parity gate refuses one, and the page could never ask for it.
 *
 * @param {Record<string, string>} floor
 * @param {Record<string, string>} catalogue
 * @returns {Record<string, string>}
 */
export function fillCatalogue(floor, catalogue) {
  return Object.fromEntries(Object.keys(floor).map((key) => [key, catalogue[key] ?? floor[key]]));
}

/**
 * The path of `code`'s catalogue. Worked out when asked, not on load: a test that imports
 * `fillCatalogue` runs in a browser-like environment, where this module's URL is not a file.
 *
 * @param {string} code
 */
function pathOf(code) {
  return fileURLToPath(new URL(`../src/i18n/${code}.json`, import.meta.url));
}

/** @param {string} code */
function read(code) {
  return JSON.parse(readFileSync(pathOf(code), "utf8"));
}

/** The Vite plugin that serves `virtual:catalogue/<code>`. */
export function filledCatalogues() {
  return {
    name: "pos-filled-catalogues",
    /** @param {string} id */
    resolveId(id) {
      return id.startsWith(PREFIX) && LANGUAGES.has(id.slice(PREFIX.length)) ? RESOLVED + id.slice(PREFIX.length) : null;
    },
    /** @param {string} id */
    load(id) {
      if (!id.startsWith(RESOLVED)) {
        return null;
      }
      const code = id.slice(RESOLVED.length);
      for (const file of new Set(["en", code])) {
        this.addWatchFile(pathOf(file));
      }
      const filled = fillCatalogue(read("en"), read(code));
      // A string parsed once is cheaper for the browser than an object literal of 4,000 keys.
      return `export default JSON.parse(${JSON.stringify(JSON.stringify(filled))});`;
    },
  };
}
