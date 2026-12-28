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
  const { ReloadOffer, holdPadWhile, quietAt } = await import("../src/components/ReloadOffer");
  const { t } = await import("../src/i18n");
  // After the reset, so the signals below and the component's are one Solid's.
  const { createSignal } = await import("solid-js");
  const { render } = await import("solid-js/web");
  version.observeEdgeVersion(new Response(null, { headers: { "pos-edge-version": reported } }));
  const [path, setPath] = createSignal("/");
  const [held, setHeld] = createSignal(false);
  const reload = vi.fn();
  const target = document.createElement("div");
  document.body.append(target);
  dispose = render(() => {
    holdPadWhile(held);
    return ReloadOffer({ quiet: () => quietAt(path()), reload });
  }, target);
  const offer = () => target.querySelector('[data-outcome="reload-offer"]');
  const notice = () => target.querySelector('[data-outcome="update-notice"]');
  const button = (key: "version.reload" | "version.later") => [...target.querySelectorAll("button")].find((found) => found.textContent === t(key));
  return { version, setPath, setHeld, reload, offer, notice, button, t };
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
    for (const path of ["/table/01J0000000000000000000000T", "/table/01J0000000000000000000000T/pay", "/order/new", "/order/01J0000000000000000000000O"]) {
      setPath(path);
      expect(offer(), path).toBeNull();
    }
    for (const path of ["/signin", "/kds", "/expo", "/counter", "/"]) {
      setPath(path);
      expect(offer(), path).not.toBeNull();
    }
  });

  it("is offered on the counter only while its pad holds no order, there and where it is home", async () => {
    const { setPath, setHeld, offer } = await drawn("1.5.0");
    for (const path of ["/counter", "/"]) {
      setPath(path);
      setHeld(true);
      expect(offer(), path).toBeNull();
      setHeld(false);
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

  it("tells a page from a second origin that it needs an update, with no Reload, by the same rules", async () => {
    localStorage.setItem("pos-edge.base-url", "https://edge.store.example");
    const { version, setPath, setHeld, notice, button, t } = await drawn("1.5.0");
    expect(notice()?.textContent).toContain(t("version.update_needed"));
    expect(button("version.reload")).toBeUndefined();
    setPath("/table/01J0000000000000000000000T/pay");
    expect(notice()).toBeNull();
    setPath("/counter");
    setHeld(true);
    expect(notice()).toBeNull();
    setHeld(false);
    button("version.later")?.click();
    expect(notice()).toBeNull();
    version.observeEdgeVersion(new Response(null, { headers: { "pos-edge-version": "1.6.0" } }));
    expect(notice()).not.toBeNull();
  });

  it("tells a page from a second origin nothing when it is not older than the edge", async () => {
    localStorage.setItem("pos-edge.base-url", "https://edge.store.example");
    expect((await drawn("1.4.0")).notice()).toBeNull();
  });

  it("hides on Later until the edge names another release", async () => {
    const { version, offer, button } = await drawn("1.5.0");
    button("version.later")?.click();
    expect(offer()).toBeNull();
    version.observeEdgeVersion(new Response(null, { headers: { "pos-edge-version": "1.6.0" } }));
    expect(offer()).not.toBeNull();
  });
});

describe("the reload offer at a kiosk", () => {
  it("is offered before a guest's first tap, never mid-order, and again for the next guest", async () => {
    vi.resetModules();
    vi.stubEnv("VITE_MINIMUM_EDGE_VERSION", "1.4.0");
    const pizza = { menu_item_id: "PIZZA", display_name: "Demo pizza", unit_price: { currency_code: "VND", amount_minor: 150_000 }, available: true, sold_by_weight: false, standalone: true, modifier_group_ids: [], modifier_assignments: [] };
    vi.doMock("../src/api/client", async (actual) => ({
      ...(await actual<typeof import("../src/api/client")>()),
      revalidate: async () => ({ notModified: false, body: { items: [pizza], modifier_groups: [] }, etag: null }),
      api: {
        session: async () => ({ signed_in: true, permissions: [] }),
        locale: async () => ({ cash_denominations: [], currency_exponent: 0 }),
        reasonCodes: async () => ({ reasons: [] }),
        openOrder: async () => ({ order_id: "01J00000000000000000000001", queue_number: 7 }),
        addOrderLine: async () => ({ order_line_id: "01J0000000000000000000000L" }),
        checkOrder: async () => ({ subtotal: pizza.unit_price, tax_total: pizza.unit_price, total_due: pizza.unit_price, fee_lines: [] }),
      },
    }));
    const version = await import("../src/api/edgeVersion");
    const { KioskApp } = await import("../src/components/KioskApp");
    const { startOver } = await import("../src/state/kiosk");
    const { render } = await import("solid-js/web");
    version.observeEdgeVersion(new Response(null, { headers: { "pos-edge-version": "1.5.0" } }));
    const target = document.createElement("div");
    document.body.append(target);
    dispose = render(KioskApp, target);
    const offer = () => target.querySelector('[data-outcome="reload-offer"]');
    await vi.waitFor(() => expect(target.querySelector('[data-step="kioskItem"]')).not.toBeNull());
    expect(offer()).not.toBeNull();
    target.querySelector<HTMLButtonElement>('[data-step="kioskItem"]')?.click();
    await vi.waitFor(() => expect(offer()).toBeNull());
    startOver();
    expect(offer()).not.toBeNull();
    target.querySelector<HTMLButtonElement>('[data-step="kioskExit"]')?.click();
    expect(offer()).toBeNull();
    vi.doUnmock("../src/api/client");
  });
});

describe("the counter's pad", () => {
  it("holds the offer back while an order is on it, and lets it go when the screen leaves", async () => {
    vi.resetModules();
    const order = { order_id: "01J00000000000000000000001", bill_id: "01J0000000000000000000000B", items: [], total_due: { currency_code: "VND", amount_minor: 97_900 } };
    vi.doMock("../src/api/client", async (actual) => ({
      ...(await actual<typeof import("../src/api/client")>()),
      api: { openOrders: async () => [order] },
    }));
    const { quietAt } = await import("../src/components/ReloadOffer");
    const { Takeaway } = await import("../src/screens/Takeaway");
    const { MemoryRouter, createMemoryHistory } = await import("@solidjs/router");
    const { render } = await import("solid-js/web");
    const history = createMemoryHistory();
    history.set({ value: "/counter" });
    const target = document.createElement("div");
    document.body.append(target);
    const unmount = render(() => MemoryRouter({ history, children: [{ path: "/counter", component: Takeaway }] }), target);
    const step = (name: string) => target.querySelector<HTMLButtonElement>(`[data-step="${name}"]`);
    await vi.waitFor(() => expect(step("charge")).not.toBeNull());
    expect(quietAt("/counter")).toBe(true);
    step("charge")?.click();
    await vi.waitFor(() => expect(quietAt("/counter")).toBe(false));
    unmount();
    expect(quietAt("/counter")).toBe(true);
    vi.doUnmock("../src/api/client");
  });
});
