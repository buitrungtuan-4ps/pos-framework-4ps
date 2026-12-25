// The console's route-level error boundary and its "new version, reload" state.
//
// A tab opened before a release asks for a screen's chunk by a file name the new build no longer
// serves; the dynamic import fails and the screen used to stay blank. These tests pin that the
// failure becomes a reload prompt, that any other fault becomes a retry, and that Vite's
// `vite:preloadError` marks the build stale without breaking the screen that did load.

import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen } from "@solidjs/testing-library";
import { type Component, createSignal, lazy } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { RouteBoundary } from "../src/components/RouteBoundary";
import { setLocale } from "../src/i18n";
import * as stale from "../src/lib/stale-build";

// The stale flag lives for the tab, as it should. The test that raises it runs after every test that
// needs it down; a fresh module per test would also mean a second copy of the router.
beforeEach(() => setLocale("en"));

afterEach(cleanup);

const chunkMissing = () =>
  Promise.reject(new TypeError("Failed to fetch dynamically imported module: https://console.test/assets/Reports-old.js"));

function mount(screens: Record<string, Component>, onReload = vi.fn()) {
  const history = createMemoryHistory();
  history.set({ value: "/a" });
  render(() => (
    <MemoryRouter history={history} root={(props) => <RouteBoundary onReload={onReload}>{props.children}</RouteBoundary>}>
      {Object.entries(screens).map(([path, component]) => (
        <Route path={path} component={component} />
      ))}
    </MemoryRouter>
  ));
  return { history, onReload };
}

describe("route boundary", () => {
  it("a screen whose chunk cannot be loaded says a new version is available and reloads", async () => {
    const Missing = lazy(chunkMissing as () => Promise<{ default: Component }>);
    const { onReload } = mount({ "/a": Missing });
    expect(await screen.findByText("A new version of the console is available.")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Reload" }));
    expect(onReload).toHaveBeenCalledTimes(1);
  });

  it("any other fault offers a retry, and leaving the screen clears it", async () => {
    const [broken, setBroken] = createSignal(true);
    const Flaky = () => {
      if (broken()) throw new Error("a screen bug");
      return <p>Screen A</p>;
    };
    const { history } = mount({ "/a": Flaky, "/b": () => <p>Screen B</p> });
    expect(await screen.findByText("This screen could not be shown.")).toBeTruthy();
    expect(screen.queryByText("A new version of the console is available.")).toBeNull();
    history.set({ value: "/b" });
    expect(await screen.findByText("Screen B")).toBeTruthy();
    expect(screen.queryByText("This screen could not be shown.")).toBeNull();
    history.set({ value: "/a" });
    expect(await screen.findByText("This screen could not be shown.")).toBeTruthy();
    setBroken(false);
    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText("Screen A")).toBeTruthy();
  });

  it("vite:preloadError is caught, and says reload above the screen that did load", async () => {
    const target = new EventTarget();
    stale.listenForStaleBuild(target);
    mount({ "/a": () => <p>Screen A</p> });
    expect(await screen.findByText("Screen A")).toBeTruthy();
    const event = new Event("vite:preloadError", { cancelable: true });
    target.dispatchEvent(event);
    // Prevented, so Vite does not rethrow it into the screen.
    expect(event.defaultPrevented).toBe(true);
    expect(await screen.findByText("A new version of the console is available.")).toBeTruthy();
    expect(screen.getByText("Screen A")).toBeTruthy();
  });

  it("recognises each engine's words for a module it could not fetch, and nothing else", () => {
    for (const message of [
      "Failed to fetch dynamically imported module: /assets/x.js",
      "Importing a module script failed.",
      "error loading dynamically imported module: /assets/x.js",
      "Unable to preload CSS for /assets/x.css",
    ]) {
      expect(stale.isChunkLoadError(new TypeError(message))).toBe(true);
    }
    expect(stale.isChunkLoadError(new Error("Cannot read properties of undefined"))).toBe(false);
    expect(stale.isChunkLoadError("Failed to fetch dynamically imported module")).toBe(false);
  });
});
