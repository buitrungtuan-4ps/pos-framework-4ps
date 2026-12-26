// The device's text size (step 3.9): kept on this device, reflected on the root for `scale.css`, and
// a value storage does not recognise is the standard size rather than a broken boot.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const KEY = "pos.text_scale";

async function fresh() {
  vi.resetModules();
  return import("../src/lib/text-scale");
}

describe("the device's text size", () => {
  beforeEach(() => {
    localStorage.clear();
    delete document.documentElement.dataset["textScale"];
  });
  afterEach(() => localStorage.clear());

  it("starts at the standard size, with no attribute on the root", async () => {
    const { textScale } = await fresh();
    expect(textScale()).toBe("standard");
    expect(document.documentElement.dataset["textScale"]).toBeUndefined();
  });

  it("goes standard, large, largest and back", async () => {
    const { nextTextScale } = await fresh();
    expect(nextTextScale("standard")).toBe("large");
    expect(nextTextScale("large")).toBe("largest");
    expect(nextTextScale("largest")).toBe("standard");
  });

  it("is reflected on the root and kept for the next load", async () => {
    const { setTextScale } = await fresh();
    setTextScale("largest");
    expect(document.documentElement.dataset["textScale"]).toBe("largest");
    expect(localStorage.getItem(KEY)).toBe("largest");

    delete document.documentElement.dataset["textScale"];
    const reloaded = await fresh();
    expect(reloaded.textScale()).toBe("largest");
    expect(document.documentElement.dataset["textScale"]).toBe("largest");
  });

  it("forgets the choice when set back to standard", async () => {
    const { setTextScale } = await fresh();
    setTextScale("large");
    setTextScale("standard");
    expect(localStorage.getItem(KEY)).toBeNull();
    expect(document.documentElement.dataset["textScale"]).toBeUndefined();
  });

  it("reads a value it does not know as the standard size", async () => {
    localStorage.setItem(KEY, "enormous");
    const { textScale } = await fresh();
    expect(textScale()).toBe("standard");
  });
});
