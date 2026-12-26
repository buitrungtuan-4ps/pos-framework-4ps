// Types for `token-parity.mjs`. The module is plain ESM, like the other scripts here, so that it
// needs no toolchain; this file lets the till's unit tests call it with full strictness.

/** A palette: token name to its value, whitespace flattened. */
export type Tokens = ReadonlyMap<string, string>;

/** What the stylesheets declare, as the gate reads them. */
export interface TokenSets {
  /** Every property on a plain `:root` rule, colour or not. */
  readonly root: Tokens;
  /** The colour tokens among them: the light palette. */
  readonly light: Tokens;
  /** The system-dark and chosen-dark palettes, with how many rules each selector matched. */
  readonly darks: readonly { readonly selector: string; readonly count: number; readonly tokens: Tokens }[];
  /** Every theme variable declared in an `@theme` block. */
  readonly theme: Tokens;
}

/** Every stylesheet under `packages/shared/styles/`, in name order, as one text. */
export function readStyles(): string;

/** `guest/style.css`, which declares the shared tokens the guest page uses (step 5.2). */
export function readGuestStyle(): string;

/** What the given stylesheet text declares. */
export function tokenSets(css: string): TokenSets;

/** Every way the tokens break parity, one sentence each; empty when they hold. */
export function parityProblems(css: string): string[];
