// Types for `filled-catalogues.mjs`, which stays plain ESM so the Vite and Vitest configs load it
// without a compile step; this file lets those configs and the tests call it under `strict`.

import type { Plugin } from "vite";

/** `catalogue` with `floor`'s message for every key it lacks, in `floor`'s key order. */
export function fillCatalogue(floor: Record<string, string>, catalogue: Record<string, string>): Record<string, string>;

/** The Vite plugin that serves `virtual:catalogue/<code>`: that language's filled catalogue. */
export function filledCatalogues(): Plugin;
