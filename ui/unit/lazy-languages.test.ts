// The till's catalogues past `en` are chunks of their own (step 6.1): the language a device starts
// in loads before the first render, the rest when the till is idle, a switch to one not loaded yet
// shows a loading state, and one that cannot be loaded keeps the language shown with a notice.

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

/** A fresh copy of the runtime, so each case starts with only `en` loaded. */
async function runtime() {
  vi.resetModules();
  return import("../src/i18n");
}

beforeEach(() => {
  localStorage.clear();
});

afterEach(() => {
  vi.doUnmock("../src/i18n/vi.json");
  vi.doUnmock("../src/i18n/ja.json");
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("the till's catalogues", () => {
  it("hold only English until another language is asked for", async () => {
    const i18n = await runtime();
    expect(i18n.isLanguageLoaded("en")).toBe(true);
    expect(i18n.isLanguageLoaded("vi")).toBe(false);
    expect(i18n.isLanguageLoaded("ja")).toBe(false);
    expect(i18n.locale()).toBe("en");
  });

  it("start in the operator's language before the first render", async () => {
    localStorage.setItem("pos.locale", "vi");
    const i18n = await runtime();
    await i18n.ready();
    expect(i18n.locale()).toBe("vi");
    expect(i18n.t("status.language")).toBe("Ngôn ngữ");
    expect(document.documentElement.lang).toBe("vi");
  });

  it("start in the store's language as last heard when the operator chose none", async () => {
    localStorage.setItem("pos.store_locale", "ja");
    const i18n = await runtime();
    await i18n.ready();
    expect(i18n.locale()).toBe("ja");
  });

  it("show a loading state while a switch loads, then the language, and remember it", async () => {
    const i18n = await runtime();
    const switching = i18n.setLocale("vi");
    expect(i18n.languageLoading()).toBe("vi");
    expect(i18n.locale()).toBe("en");
    expect(await switching).toBe(true);
    expect(i18n.languageLoading()).toBeNull();
    expect(i18n.locale()).toBe("vi");
    expect(localStorage.getItem("pos.locale")).toBe("vi");
  });

  it("switch at once to a language already loaded", async () => {
    const i18n = await runtime();
    expect(await i18n.loadLanguage("ja")).toBe(true);
    void i18n.setLocale("ja");
    expect(i18n.languageLoading()).toBeNull();
    expect(i18n.locale()).toBe("ja");
  });
});

describe("a catalogue that cannot be loaded", () => {
  it("keeps the language shown and says so", async () => {
    vi.doMock("../src/i18n/vi.json", () => {
      throw new Error("the chunk is gone");
    });
    const i18n = await runtime();
    expect(await i18n.setLocale("vi")).toBe(false);
    expect(i18n.locale()).toBe("en");
    expect(i18n.languageLoading()).toBeNull();
    expect(i18n.languageUnavailable()).toBe("vi");
    expect(localStorage.getItem("pos.locale")).toBeNull();
    expect(i18n.t("language.unavailable", { language: i18n.localeName("vi") })).toContain("Tiếng Việt");
    i18n.dismissLanguageUnavailable();
    expect(i18n.languageUnavailable()).toBeNull();
  });

  it("boots in English with the notice when the device's language cannot be loaded", async () => {
    localStorage.setItem("pos.locale", "vi");
    vi.doMock("../src/i18n/vi.json", () => {
      throw new Error("offline");
    });
    const i18n = await runtime();
    await i18n.ready();
    expect(i18n.locale()).toBe("en");
    expect(i18n.languageUnavailable()).toBe("vi");
  });

  it("is given up on after the bound when its load hangs", async () => {
    vi.useFakeTimers();
    vi.doMock("../src/i18n/ja.json", () => new Promise(() => undefined));
    const i18n = await runtime();
    const switching = i18n.setLocale("ja");
    expect(i18n.languageLoading()).toBe("ja");
    await vi.advanceTimersByTimeAsync(i18n.LANGUAGE_LOAD_WITHIN_MS);
    expect(await switching).toBe(false);
    expect(i18n.languageLoading()).toBeNull();
    expect(i18n.languageUnavailable()).toBe("ja");
    expect(i18n.locale()).toBe("en");
  });

  it("never lands over a language tapped after it", async () => {
    const i18n = await runtime();
    const first = i18n.setLocale("vi");
    const second = i18n.setLocale("ja");
    expect(await first).toBe(false);
    expect(await second).toBe(true);
    expect(i18n.locale()).toBe("ja");
  });

  it("is answered false for a language with no catalogue", async () => {
    const i18n = await runtime();
    expect(await i18n.loadLanguage("xx" as never)).toBe(false);
  });
});

describe("the other catalogues", () => {
  it("are fetched when the till is next idle", async () => {
    let idle: (() => void) | undefined;
    vi.stubGlobal("requestIdleCallback", (callback: () => void) => {
      idle = callback;
      return 1;
    });
    const i18n = await runtime();
    i18n.prefetchLanguages();
    expect(i18n.isLanguageLoaded("vi")).toBe(false);
    idle?.();
    await vi.waitFor(() => {
      expect(i18n.isLanguageLoaded("vi")).toBe(true);
      expect(i18n.isLanguageLoaded("ja")).toBe(true);
    });
  });
});
