// Where the operator is, said by the tab and by the focus (WCAG 2.4.1, 2.4.2, 2.4.3).
//
// Every tab was called "POS Console", whichever of fifty screens it held, and after a nav click the
// focus was still on the link, so a keyboard crossed the whole sidebar again to reach the page. These
// drive the real Shell between two routes, because the parts that go wrong are the moments between
// them: a page that has taken the focus itself, and a context changed without leaving the screen.

import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { lazy, onMount } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { Shell } from "../src/components/Shell";
import { PageHeader } from "../src/components/ui";
import { useDocumentTitle } from "../src/lib/page-place";
import { selectStore, selectTenant } from "../src/state/session";

vi.mock("../src/api/client", () => ({
  api: {
    whoami: () => Promise.resolve({ role: "owner", email: "[EMAIL_REDACTED]" }),
    listTenants: () => Promise.resolve([]),
    listStores: () => Promise.resolve([]),
    listCountries: () => Promise.resolve([]),
  },
  // The bar of changes not applied asks for the store's drafts.
  requestJson: () => Promise.resolve({ drafts: [] }),
  ApiError: class ApiError extends Error {},
  // The pending bar reads each store's drafts.
  requestJson: () => Promise.resolve({ drafts: [] }),
}));

const CHAIN = "01M22190WCY5PS7KCA7ET7H679";
const OTHER = "01M2219YDKJ4Q2X5N0R8BW3T61";
const SHOP = "01M2219QK4T3W6Z0Y8FBQ2X5MV";

/** A screen that opens on its own first field. */
function Search() {
  let box: HTMLInputElement | undefined;
  onMount(() => box?.focus());
  return (
    <>
      <PageHeader title="Devices" />
      <input ref={box} aria-label="Search devices" />
    </>
  );
}

/** A screen whose code arrives a moment after its address, as every screen's does the first time. */
const Late = lazy(async () => {
  await new Promise((resolve) => setTimeout(resolve, 50));
  return { default: () => <PageHeader title="People" /> };
});

function openAt(path: string) {
  const history = createMemoryHistory();
  history.set({ value: path });
  render(() => {
    useDocumentTitle();
    return (
      <MemoryRouter history={history} root={(props) => <Shell>{props.children}</Shell>}>
        <Route path="/t/:tenant/stores" component={() => <PageHeader title="Stores and brands" />} />
        <Route path="/t/:tenant/stations" component={() => <PageHeader title="Kitchen stations" />} />
        <Route path="/t/:tenant/devices" component={Search} />
        <Route path="/t/:tenant/media" component={() => <p>A page that could not be drawn</p>} />
        <Route path="/t/:tenant/people" component={Late} />
        <Route path="/audit" component={() => <PageHeader title="Audit trail" />} />
      </MemoryRouter>
    );
  });
  return history;
}

const go = (history: ReturnType<typeof openAt>, path: string) => history.set({ value: path });

beforeEach(() => {
  localStorage.clear();
  selectTenant(CHAIN, "Demo Pizza");
  selectStore(SHOP, "Ben Thanh");
});
afterEach(cleanup);

describe("the tab's title", () => {
  it("names the page and the chain, or the store when the page is a store's", async () => {
    const history = openAt(`/t/${CHAIN}/stores`);
    await waitFor(() => expect(document.title).toBe("Stores & brands · Demo Pizza · POS Console"));
    go(history, `/t/${CHAIN}/stations`);
    await waitFor(() => expect(document.title).toMatch(/ · Ben Thanh · POS Console$/));
  });

  it("claims no chain for a page that spans every chain, and is plain again once signed out", async () => {
    openAt("/audit");
    await waitFor(() => expect(document.title).toBe("Change history · POS Console"));
    cleanup();
    render(() => {
      useDocumentTitle();
      return <p>Signed out</p>;
    });
    expect(document.title).toBe("POS Console");
  });
});

describe("the focus after a move to another screen", () => {
  it("is on the new screen's heading", async () => {
    const history = openAt(`/t/${CHAIN}/stores`);
    await screen.findByRole("heading", { name: "Stores and brands" });
    // Opening the console takes the focus from nobody.
    expect(document.activeElement).toBe(document.body);
    go(history, `/t/${CHAIN}/stations`);
    const heading = await screen.findByRole("heading", { name: "Kitchen stations" });
    await waitFor(() => expect(document.activeElement).toBe(heading));
  });

  it("waits for a screen that is still being fetched", async () => {
    const history = openAt(`/t/${CHAIN}/stores`);
    await screen.findByRole("heading", { name: "Stores and brands" });
    go(history, `/t/${CHAIN}/people`);
    const heading = await screen.findByRole("heading", { name: "People" });
    await waitFor(() => expect(document.activeElement).toBe(heading));
  });

  it("is left to a screen that takes it for its own first field", async () => {
    const history = openAt(`/t/${CHAIN}/stores`);
    await screen.findByRole("heading", { name: "Stores and brands" });
    go(history, `/t/${CHAIN}/devices`);
    const box = await screen.findByLabelText("Search devices");
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(document.activeElement).toBe(box);
  });

  it("is on the page itself when the screen has no heading", async () => {
    const history = openAt(`/t/${CHAIN}/stores`);
    await screen.findByRole("heading", { name: "Stores and brands" });
    go(history, `/t/${CHAIN}/media`);
    await screen.findByText("A page that could not be drawn");
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("main")), { timeout: 3_000 });
  });

  it("stays in the header when only the chain changed", async () => {
    const history = openAt(`/t/${CHAIN}/stores`);
    await screen.findByRole("heading", { name: "Stores and brands" });
    const picker = screen.getByRole("button", { name: /Change chain or store$/ });
    picker.focus();
    go(history, `/t/${OTHER}/stores`);
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(document.activeElement).toBe(picker);
  });
});

describe("the skip link", () => {
  it("is the first thing the Tab key reaches, and goes to the page's heading", async () => {
    openAt(`/t/${CHAIN}/stores`);
    const heading = await screen.findByRole("heading", { name: "Stores and brands" });
    const first = document.querySelector<HTMLElement>("a[href], button, input, [tabindex='0']");
    expect(first?.textContent).toBe("Skip to the page");
    fireEvent.click(first as HTMLElement);
    expect(document.activeElement).toBe(heading);
  });
});
