// A setting that names one display category (ADR-0312 decision 3): it takes a ULID or none, and is
// said by its tab's name once the names are read, by "None" when empty.

import { describe, expect, it } from "vitest";

import { categoryLabel, categoryTakes } from "../src/screens/settings/DisplayCategoryEditor";

describe("a display-category setting", () => {
  it("takes a display category's id or none, and nothing else", () => {
    expect(categoryTakes(null)).toBe(true);
    expect(categoryTakes("01J0000000000000000000000A")).toBe(true);
    for (const wrong of ["Pizza", 7, [], undefined]) {
      expect(categoryTakes(wrong as never)).toBe(false);
    }
  });

  it("says none in words, and an id it has not read a name for as the id", () => {
    expect(categoryLabel(null)).not.toBe("");
    expect(categoryLabel("01J0000000000000000000000A")).toBe("01J0000000000000000000000A");
  });
});
