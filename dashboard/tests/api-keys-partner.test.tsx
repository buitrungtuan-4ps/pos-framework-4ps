// The API keys screen names who holds each key, where it may be used from, and rotates a key with
// an overlap (ADR-0287). Pinned here: the partner and networks read back on each row; a new key
// cannot be issued without a partner and sends the networks one per line; Rotate sends the chosen
// overlap and shows the replacement token once; and the partner reference page is one click away.

import { cleanup, fireEvent, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { setLocale, t } from "../src/i18n";
import { ApiKeys } from "../src/screens/ApiKeys";
import { networksOf } from "../src/screens/api-keys/partner";
import { selectTenant } from "../src/state/session";

const TENANT = "01M22190WCY5PS7KCA7ET7H679";
const KEY = {
  id: "01KEYAAAAAAAAAAAAAAAAAAAAA",
  store_id: null,
  scopes: ["place_orders"],
  revoked: false,
  expires_at_ms: null,
  label: "Acme Delivery",
  allowed_networks: ["203.0.113.0/24"],
};

const listApiKeys = vi.fn();
const createApiKey = vi.fn();
const rotateApiKey = vi.fn();

vi.mock("../src/api/client", () => ({
  api: {
    listApiKeys: (...args: unknown[]) => listApiKeys(...args),
    listStores: () => Promise.resolve([]),
    revokeApiKey: () => Promise.resolve(),
  },
  ApiError: class ApiError extends Error {},
}));

vi.mock("../src/api/partner-keys", () => ({
  createPartnerKey: (...args: unknown[]) => createApiKey(...args),
  rotateApiKey: (...args: unknown[]) => rotateApiKey(...args),
}));

describe("the API keys screen", () => {
  beforeEach(() => {
    setLocale("en");
    selectTenant(TENANT, "Fake chain");
    listApiKeys.mockResolvedValue([KEY]);
    createApiKey.mockResolvedValue({ id: "01NEW", token: "pos_new_not_a_real_secret" });
    rotateApiKey.mockResolvedValue({
      id: "01ROT",
      token: "pos_rotated_not_a_real_secret",
      replaced_id: KEY.id,
      replaced_expires_at_ms: 0,
    });
  });
  afterEach(() => {
    cleanup();
    vi.clearAllMocks();
  });

  it("shows who holds each key and where it may be used from", async () => {
    render(() => <ApiKeys />);
    expect(await screen.findByText("Acme Delivery")).toBeTruthy();
    expect(screen.getByText("203.0.113.0/24")).toBeTruthy();
    const reference = screen.getByRole("link", { name: t("apiKeys.reference") });
    expect(reference.getAttribute("href")).toBe("/v1/docs");
  });

  it("will not issue a key without a partner, and sends the networks", async () => {
    render(() => <ApiKeys />);
    await screen.findByText("Acme Delivery");
    fireEvent.click(screen.getByRole("button", { name: t("apiKeys.create") }));
    fireEvent.click(await screen.findByLabelText(t("scope.read_rollups")));
    fireEvent.click(screen.getByRole("button", { name: t("action.create") }));
    expect(await screen.findByText(t("apiKeys.partnerRequired"))).toBeTruthy();
    expect(createApiKey).not.toHaveBeenCalled();

    fireEvent.input(screen.getByLabelText(t("apiKeys.partnerLabel"), { exact: false }), {
      target: { value: " Beta POS " },
    });
    fireEvent.input(screen.getByLabelText(t("apiKeys.networksLabel"), { exact: false }), {
      target: { value: "198.51.100.7\n\n2001:db8::/32" },
    });
    fireEvent.click(screen.getByRole("button", { name: t("action.create") }));
    await waitFor(() =>
      expect(createApiKey).toHaveBeenCalledWith(TENANT, {
        scopes: ["read_rollups"],
        storeId: "",
        label: "Beta POS",
        allowedNetworks: ["198.51.100.7", "2001:db8::/32"],
      }),
    );
    expect(await screen.findByText("pos_new_not_a_real_secret")).toBeTruthy();
  });

  it("rotates a key with the chosen overlap and shows the replacement once", async () => {
    render(() => <ApiKeys />);
    await screen.findByText("Acme Delivery");
    fireEvent.click(screen.getByRole("button", { name: t("apiKeys.rotate") }));
    const overlap = (await screen.findByLabelText(t("apiKeys.overlapLabel"))) as HTMLSelectElement;
    fireEvent.change(overlap, { target: { value: "0" } });
    const dialog = screen.getByRole("dialog", { name: t("apiKeys.rotateTitle") });
    const confirm = Array.from(dialog.querySelectorAll("button")).find(
      (button) => button.textContent === t("apiKeys.rotate"),
    );
    fireEvent.click(confirm as HTMLButtonElement);
    await waitFor(() => expect(rotateApiKey).toHaveBeenCalledWith(KEY.id, 0));
    expect(await screen.findByText("pos_rotated_not_a_real_secret")).toBeTruthy();
  });

  it("reads networks one per line or comma", () => {
    expect(networksOf(" 10.0.0.0/8 ,\n\n192.0.2.1 \n")).toEqual(["10.0.0.0/8", "192.0.2.1"]);
    expect(networksOf("")).toEqual([]);
  });
});
