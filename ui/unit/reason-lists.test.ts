// A list of the store's reasons is the kit's `ReasonList`, so a name for the group, the held state and
// the press are written once. The files left are being changed elsewhere, or draw a reason as a choice
// that a later tap sends; the count only goes down.

import { expect, it } from "vitest";

const BY_HAND_NOW = 4;

const SOURCES: Readonly<Record<string, string>> = import.meta.glob("../src/**/*.tsx", { query: "?raw", import: "default", eager: true });

it("does not add a reason list written by hand", () => {
  const byHand = Object.entries(SOURCES).filter(([, text]) => /\{reason\.display_name\}/.test(text)).map(([file]) => file);
  expect(byHand.length, `use kit/ReasonList.tsx: ${byHand.join(", ")}`).toBeLessThanOrEqual(BY_HAND_NOW);
});
