// The rules of a grid that is read again while somebody types in it (`lib/typed-grid.ts`).

import { describe, expect, it } from "vitest";

import { createTypedGrid, mergeGrid } from "../src/lib/typed-grid";

describe("a grid read again while it is typed in", () => {
  it("follows the read, keeps what was typed, and remembers what both changed", () => {
    const base = { a: { x: "1", y: "1", z: "1" }, gone: { x: "1" } };
    const typed = { a: { x: "1", y: "mine", z: "mine" }, gone: { x: "1" }, added: {} };
    const now = { a: { x: "theirs", y: "1", z: "theirs" }, b: { x: "new" } };
    expect(mergeGrid(typed, base, now)).toEqual({
      cells: { a: { x: "theirs", y: "mine", z: "mine" }, b: { x: "new" }, added: {} },
      theirs: { a: { z: "theirs" } },
    });
  });

  it("lays only what was typed since a save over the next read, and nothing over another tenant's", () => {
    const grid = createTypedGrid();
    grid.read({ a: { x: "1" } }, "one");
    grid.set("a", "x", "8.0");
    const sent = grid.cells();
    grid.set("a", "y", "later");
    grid.saved(sent);
    grid.read({ a: { x: "8" } }, "one");
    expect(grid.cells()).toEqual({ a: { x: "8", y: "later" } });
    expect(grid.theirs("a", "x")).toBeUndefined();
    grid.read({ a: { x: "5" } }, "two");
    expect(grid.cells()).toEqual({ a: { x: "5" } });
  });
});
