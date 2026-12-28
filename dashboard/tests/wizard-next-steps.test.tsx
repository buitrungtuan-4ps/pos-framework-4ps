// Finishing the new-store wizard has to hand over two links, not two screen names (Wave 3 · Stage 2).
//
// The wizard ends on "Store is ready" and closed with: *"Next: activate the store's devices
// (Activation) and publish its configuration (Configuration)."* Correct advice, addressed to
// somebody who already knows where those two screens are and can pick the new store in the top bar
// again — which is nobody who needed a wizard. Both are also the two steps without which the store
// cannot trade, so the sentence names the whole remaining critical path and helps with none of it.
//
// A missing link is the kind of defect nothing catches: prose naming a screen type-checks, renders,
// reads well, and passes every gate. So it is asserted here — both links present, and both carrying
// the store the wizard just created rather than whatever store happened to be in context before.

import { MemoryRouter, Route } from "@solidjs/router";
import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it } from "vitest";

import { NextSteps } from "../src/screens/NewStore";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const STORE = "01M2219QK4T3W6Z0Y8FBQ2X5MV";

/** The store in context *before* the wizard ran — the one the links must not point at. */
const OTHER_STORE = "01M221A7XN6R4H9V2C0KDPJ8ZE";

function mountNextSteps(store = STORE, applied?: readonly string[]) {
  render(() => (
    <MemoryRouter>
      <Route
        path="/"
        component={() => <NextSteps tenant={TENANT} store={store} applied={applied} />}
      />
    </MemoryRouter>
  ));
}

/** What a store given a drawer for each till needs before it takes cash (ADR-0167). */
const DRAWERS =
  "This store keeps a drawer for each till, so a device takes cash only once it is bound to a till. Create an entry for each till under Devices → Tills and publish to the store, then on each till's device open Devices → This device and bind it to its till. For its cash drawer to open, mark the drawer on the till's receipt printer under Devices.";

afterEach(cleanup);

describe("the wizard's closing step", () => {
  it("links to activation, scoped to the store it just created", () => {
    mountNextSteps();
    const link = screen.getByRole("link", { name: "Activate this store's devices" });
    expect(link.getAttribute("href")).toBe(`/t/${TENANT}/activation?store=${STORE}`);
  });

  // Wave 4 · PR-1 (F2): the second link used to open Configuration, which holds capability flags
  // and the version history — the one screen in the publish chain a brand-new store does not need.
  // The chain starts at the store's locale, and the wizard now hands over its Settings group (the
  // Store settings screen until step 4.9).
  it("links to the Store profile group, scoped to the store it just created", () => {
    mountNextSteps();
    const link = screen.getByRole("link", { name: "Set up and publish this store's settings" });
    expect(link.getAttribute("href")).toBe(`/t/${TENANT}/settings?store=${STORE}&node=store`);
  });

  it("names the publish order, which nothing else on the path says", () => {
    mountNextSteps();
    expect(
      screen.getByText(/Publish in this order: Store profile and language, then Tax rates, then the Menu/),
    ).toBeTruthy();
  });

  it("carries the store it is given, so an unrelated store in context cannot leak in", () => {
    mountNextSteps(OTHER_STORE);
    for (const name of [
      "Activate this store's devices",
      "Set up and publish this store's settings",
    ]) {
      expect(screen.getByRole("link", { name }).getAttribute("href")).toContain(OTHER_STORE);
    }
  });

  // A device bound to no till takes no cash, and a drawer at a printer nobody marked does not open,
  // so a store the new-store values give a drawer for each till is told what it needs, and only it.
  it("says what a drawer for each till needs where the new-store values gave the store one", () => {
    mountNextSteps(STORE, ["shift.no_shift_selling", "shift.drawer_model"]);
    expect(screen.getByText(DRAWERS)).toBeTruthy();
  });

  // Pilot run 2, N5: a new store has no terminal, and cash waits for one. The step is a link to the
  // store's Devices screen, where terminals are created, as the other two steps are links.
  it("links to the store's devices to create a terminal for each till where it needs them", () => {
    mountNextSteps(STORE, ["shift.drawer_model"]);
    const link = screen.getByRole("link", { name: "Create an entry for each till, and publish" });
    expect(link.getAttribute("href")).toBe(`/t/${TENANT}/devices?store=${STORE}`);
  });

  it("says nothing about drawers where the new-store values gave none", () => {
    mountNextSteps(STORE, ["shift.no_shift_selling"]);
    expect(screen.queryByText(DRAWERS)).toBeNull();
    expect(screen.getAllByRole("link")).toHaveLength(3);
    cleanup();
    mountNextSteps();
    expect(screen.queryByText(DRAWERS)).toBeNull();
  });

  it("offers both steps and the technician's page, and nothing else", () => {
    // Since UX Phase 2 the key and the setup files are on their own page, linked here last.
    mountNextSteps();
    expect(screen.getAllByRole("link")).toHaveLength(3);
    const technician = screen.getByRole("link", { name: /For the technician/ });
    expect(technician.getAttribute("href")).toBe(`/t/${TENANT}/stores/technician?store=${STORE}`);
  });
});
