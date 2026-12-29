// Saving a reason sent English and Vietnamese only, and the cloud stores what it is sent, so a name
// held in any other language was lost on the next edit of the row.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { createMemoryHistory, MemoryRouter, Route } from "@solidjs/router";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

import { api } from "../src/api/client";
import { ReasonCodes } from "../src/screens/ReasonCodes";
import { selectTenant, setActingAdmin } from "../src/state/session";

const ROW = {
  id: "01REASONAAAAAAAAAAAAAAAAAA",
  code: "spoiled",
  display_name: "Spoiled",
  display_name_translations: { vi: "Hàng hỏng", ja: "傷み", ko: "상함" },
  applies_to: ["REASON_ACTION_VOID_LINE"],
  active: true,
  etag: "1",
};

beforeEach(() => {
  vi.stubGlobal("fetch", vi.fn(() => Promise.resolve(Response.json([]))));
  vi.spyOn(api, "listReasonCodes").mockResolvedValue([ROW] as never);
  selectTenant("01M22190WCY5PS7KCA7ET7H679", "Pizza Co. (demo)");
  setActingAdmin({ id: "01ADMINAAAAAAAAAAAAAAAAAAA", email: "a@example.test", name: "A", role: "owner", status: "active" } as never);
});
afterEach(() => {
  cleanup();
  setActingAdmin(null);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("keeps every language a reason holds, and changes the one that was typed", async () => {
  const update = vi.spyOn(api, "updateReasonCode").mockResolvedValue(undefined as never);
  const history = createMemoryHistory();
  render(() => (
    <MemoryRouter history={history}>
      <Route path="/" component={ReasonCodes} />
    </MemoryRouter>
  ));
  fireEvent.click(await screen.findByRole("button", { name: /^Actions/ }));
  fireEvent.click(await screen.findByRole("button", { name: "Edit" }));
  fireEvent.input(await screen.findByLabelText(/^Name \((Vietnamese|Tiếng Việt)\)/), { target: { value: "Hư hỏng" } });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() => expect(update).toHaveBeenCalled());
  expect(update.mock.calls[0]?.[3]).toMatchObject({ display_name_translations: { vi: "Hư hỏng", ja: "傷み", ko: "상함" } });
});
