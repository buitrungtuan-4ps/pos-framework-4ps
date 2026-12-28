// A rare screen loaded when first opened (`src/components/LazyScreen.tsx`, step 6.2): drawn once its
// chunk lands, a loading line only after a pause, and an error state with Try again and Reload when
// the chunk cannot be loaded or takes too long, never a blank screen.

import { afterEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";
import type { Component } from "solid-js";

import { LOADING_SHOWN_AFTER_MS, SCREEN_LOAD_WITHIN_MS, lazyScreen } from "../src/components/LazyScreen";
import { t } from "../src/i18n";

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.innerHTML = "";
  vi.useRealTimers();
});

const Rare: Component = () => {
  const node = document.createElement("p");
  node.dataset["outcome"] = "rare";
  return node;
};

function drawn(screen: Component) {
  const target = document.createElement("div");
  document.body.append(target);
  dispose = render(() => screen({}), target);
  const find = (outcome: string) => target.querySelector(`[data-outcome="${outcome}"]`);
  const button = (label: string) => [...target.querySelectorAll("button")].find((found) => found.textContent === label);
  return { find, button };
}

describe("a rare screen", () => {
  it("is drawn once its chunk lands, and at once when opened again", async () => {
    const load = vi.fn(() => Promise.resolve(Rare));
    const Screen = lazyScreen(load);
    const first = drawn(Screen);
    await vi.waitFor(() => expect(first.find("rare")).not.toBeNull());
    dispose?.();
    const again = drawn(Screen);
    expect(again.find("rare")).not.toBeNull();
    expect(load).toHaveBeenCalledTimes(1);
  });

  it("says it is loading only after a pause", async () => {
    vi.useFakeTimers();
    const Screen = lazyScreen(() => new Promise<Component>(() => undefined));
    const view = drawn(Screen);
    expect(view.find("screen-loading")).toBeNull();
    await vi.advanceTimersByTimeAsync(LOADING_SHOWN_AFTER_MS);
    expect(view.find("screen-loading")?.textContent).toBe(t("screen.loading"));
  });

  it("shows the error state when its chunk fails, and Try again loads it again", async () => {
    const load = vi.fn<() => Promise<Component>>().mockRejectedValueOnce(new Error("gone")).mockResolvedValue(Rare);
    const view = drawn(lazyScreen(load));
    await vi.waitFor(() => expect(view.find("screen-load-failed")).not.toBeNull());
    expect(view.find("screen-load-failed")?.textContent).toContain(t("screen.load_failed"));
    view.button(t("common.try_again"))?.click();
    await vi.waitFor(() => expect(view.find("rare")).not.toBeNull());
    expect(load).toHaveBeenCalledTimes(2);
  });

  it("offers a reload, for a page left on the old release by an update", async () => {
    const reload = vi.fn();
    const view = drawn(lazyScreen(() => Promise.reject(new Error("gone")), { reload }));
    await vi.waitFor(() => expect(view.button(t("version.reload"))).toBeDefined());
    view.button(t("version.reload"))?.click();
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("gives up on a chunk that hangs after the bound", async () => {
    vi.useFakeTimers();
    const view = drawn(lazyScreen(() => new Promise<Component>(() => undefined)));
    await vi.advanceTimersByTimeAsync(SCREEN_LOAD_WITHIN_MS);
    expect(view.find("screen-load-failed")).not.toBeNull();
  });
});
