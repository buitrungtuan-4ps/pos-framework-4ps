// The offer to reload a till older than its edge (`src/components/ReloadOffer.tsx`, ADR-0340
// decision 3): offered only where no sale is held and the page is the edge's own, never a reload by
// itself, and Later hides it until the edge names another release.

import { afterEach, describe, expect, it, vi } from "vitest";

let dispose: (() => void) | undefined;

afterEach(() => {
  dispose?.();
  dispose = undefined;
  document.body.innerHTML = "";
  localStorage.clear();
  vi.unstubAllEnvs();
});

/**
 * A fresh app built for 1.4.0 (the build stamp is read as the module loads) whose edge answered
 * `reported`, the offer drawn at `/`.
 */
async function drawn(reported: string) {
  vi.resetModules();
  vi.stubEnv("VITE_MINIMUM_EDGE_VERSION", "1.4.0");
  const version = await import("../src/api/edgeVersion");
  const { ReloadOffer } = await import("../src/components/ReloadOffer");
  const { t } = await import("../src/i18n");
  // After the reset, so the signals below and the component's are one Solid's.
  const { createSignal } = await import("solid-js");
  const { render } = await import("solid-js/web");
  version.observeEdgeVersion(new Response(null, { headers: { "pos-edge-version": reported } }));
  const [path, setPath] = createSignal("/");
  const reload = vi.fn();
  const target = document.createElement("div");
  document.body.append(target);
  dispose = render(() => ReloadOffer({ path, reload }), target);
  const offer = () => target.querySelector('[data-outcome="reload-offer"]');
  const button = (key: "version.reload" | "version.later") => [...target.querySelectorAll("button")].find((found) => found.textContent === t(key));
  return { version, setPath, reload, offer, button };
}

describe("the reload offer", () => {
  it("is offered on the floor when the edge is newer, and reloads only when tapped", async () => {
    const { reload, offer, button } = await drawn("1.5.0");
    expect(offer()).not.toBeNull();
    expect(reload).not.toHaveBeenCalled();
    button("version.reload")?.click();
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("is not offered while a sale may be open, and comes back on a quiet screen", async () => {
    const { setPath, offer } = await drawn("1.5.0");
    for (const path of ["/table/01J0000000000000000000000T", "/table/01J0000000000000000000000T/pay", "/counter", "/order/01J0000000000000000000000O"]) {
      setPath(path);
      expect(offer(), path).toBeNull();
    }
    for (const path of ["/signin", "/kds", "/expo", "/"]) {
      setPath(path);
      expect(offer(), path).not.toBeNull();
    }
  });

  it("is not offered when the edge is the same release or older", async () => {
    expect((await drawn("1.4.0")).offer()).toBeNull();
    dispose?.();
    expect((await drawn("1.3.0")).offer()).toBeNull();
  });

  it("is not offered to a page from a second origin, whose bundle a reload would not replace", async () => {
    localStorage.setItem("pos-edge.base-url", "https://edge.store.example");
    expect((await drawn("1.5.0")).offer()).toBeNull();
  });

  it("hides on Later until the edge names another release", async () => {
    const { version, offer, button } = await drawn("1.5.0");
    button("version.later")?.click();
    expect(offer()).toBeNull();
    version.observeEdgeVersion(new Response(null, { headers: { "pos-edge-version": "1.6.0" } }));
    expect(offer()).not.toBeNull();
  });
});
