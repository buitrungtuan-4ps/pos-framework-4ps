// Every catalogue, `en` included, is fetched when first wanted (`src/i18n/index.ts`): a switch to one
// not yet held keeps the current language on screen until it arrives, a late arrival for a language
// the operator has moved past does not switch the page back, and a failed fetch falls to English.

import { beforeEach, describe, expect, it, vi } from "vitest";

import en from "../src/i18n/en.json";
import ja from "../src/i18n/ja.json";
import viCatalogue from "../src/i18n/vi.json";

type I18n = typeof import("../src/i18n");
type Key = Parameters<I18n["t"]>[0];

/** A fresh copy of the module, holding only what it fetched itself (not the setup file's). */
async function fresh(): Promise<I18n> {
  vi.resetModules();
  return import("../src/i18n");
}

/** A plain message (no argument) whose text in `catalogue` differs from English. */
function translated(catalogue: Record<string, string>): Key {
  const english: Record<string, string> = en;
  const key = Object.keys(catalogue).find(
    (candidate) => !catalogue[candidate]?.includes("{") && catalogue[candidate] !== english[candidate],
  );
  if (key === undefined) {
    throw new Error("the catalogue translates nothing");
  }
  return key as Key;
}

describe("catalogues fetched on demand", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("keeps the current language until the new catalogue is held, then switches", async () => {
    const i18n = await fresh();
    const key = translated(viCatalogue);
    i18n.setLocale("vi");
    expect(i18n.locale()).toBe("en");
    expect(i18n.t(key)).toBe((en as Record<string, string>)[key]);
    await vi.waitFor(() => expect(i18n.locale()).toBe("vi"));
    expect(i18n.t(key)).toBe((viCatalogue as Record<string, string>)[key]);
    expect(localStorage.getItem("pos.dashboard.locale")).toBe("vi");
  });

  it("starts in the remembered language with its catalogue already held", async () => {
    localStorage.setItem("pos.dashboard.locale", "ja");
    const i18n = await fresh();
    const key = translated(ja);
    expect(i18n.locale()).toBe("ja");
    expect(i18n.t(key)).toBe((ja as Record<string, string>)[key]);
  });

  it("applies only the last language asked for", async () => {
    const i18n = await fresh();
    i18n.setLocale("ja");
    i18n.setLocale("en");
    expect(i18n.locale()).toBe("en");
    await i18n.loadCatalogue("ja");
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(i18n.locale()).toBe("en");
  });

  it("holds only the starting language's catalogue, so English is not fetched beside Vietnamese", async () => {
    localStorage.setItem("pos.dashboard.locale", "vi");
    const english = vi.fn();
    vi.doMock("virtual:catalogue/en", () => {
      english();
      return { default: en };
    });
    const i18n = await fresh();
    expect(i18n.locale()).toBe("vi");
    expect(i18n.t(translated(viCatalogue))).not.toBe(en[translated(viCatalogue) as keyof typeof en]);
    expect(english).not.toHaveBeenCalled();
    vi.doUnmock("virtual:catalogue/en");
  });

  it("shows English when the language's catalogue cannot be fetched", async () => {
    const key = translated(ja);
    vi.doMock("virtual:catalogue/ja", () => {
      throw new Error("offline");
    });
    const i18n = await fresh();
    i18n.setLocale("ja");
    await vi.waitFor(() => expect(i18n.locale()).toBe("ja"));
    expect(i18n.t(key)).toBe((en as Record<string, string>)[key]);
    vi.doUnmock("virtual:catalogue/ja");
  });
});
