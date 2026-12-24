// The Channels & payments screen showed a raw "TypeError: Cannot read properties of undefined
// (reading 'map')" for a store whose delivery apps were published from Integrations, and its other
// forms stayed on their defaults: QR showed off on a store running QR, so a publish from the screen
// could push values the store does not run.
//
// The `vendors` node has two writers (ADR-0080's vendor policies, `{policies:[...]}`, and ADR-0215's
// delivery connections, `{vendors:[...]}`), and the screen read the second as the first. Three
// properties are pinned:
//
//   * a `vendors` read in the integrations shape does not throw, and every other card still shows
//     what the store runs;
//   * the vendor-policy card says, in the operator's words, that it cannot be published from here
//     rather than offering a publish that would overwrite the store's delivery apps;
//   * one read that fails takes only its own card down, never the others.

import { cleanup, render, screen, waitFor } from "@solidjs/testing-library";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { Channels } from "../src/screens/Channels";
import { selectStore, selectTenant } from "../src/state/session";

const TENANT = { id: "01M22190WCY5PS7KCA7ET7H679", name: "Fake Tenant" };
const STORE = { id: "01STOREAAAAAAAAAAAAAAAAAAA", name: "Fake Store" };

/** What a store with a published delivery connection holds in `vendors` (ADR-0215 decision 5). */
const INTEGRATIONS_VENDORS = {
    vendors: [
        {
            vendor_id: "01J0000000000000000000VEN1",
            display_name: "Sandbox delivery",
            commission_bps: 2500,
            payment: "VENDOR_PAYMENT_IN_APP",
            price_source: "VENDOR_PRICE_SOURCE_APP",
            price_difference_bps: 0,
            prep_minutes: 20,
            staff_confirm: true,
        },
    ],
};

const readChannels = vi.fn();
const readTender = vi.fn();
const readQrGuardrails = vi.fn();
const readVendorPolicies = vi.fn();
const readOrigins = vi.fn();
const effectiveConfig = vi.fn();
const publishVendorPolicies = vi.fn();

vi.mock("../src/api/client", () => ({
    api: {
        readChannels: (...args: unknown[]) => readChannels(...args),
        readTender: (...args: unknown[]) => readTender(...args),
        readQrGuardrails: (...args: unknown[]) => readQrGuardrails(...args),
        readVendorPolicies: (...args: unknown[]) => readVendorPolicies(...args),
        readOrigins: (...args: unknown[]) => readOrigins(...args),
        effectiveConfig: (...args: unknown[]) => effectiveConfig(...args),
        configNodes: () =>
            Promise.resolve({ current_version_id: null, nodes: [] }),
        publishVendorPolicies: (...args: unknown[]) =>
            publishVendorPolicies(...args),
    },
    ApiError: class ApiError extends Error {},
}));

/** The `index`th checkbox labelled `label`: "QR" is both a channel and a payment method. */
function checkbox(label: string, index = 0): HTMLInputElement {
    return screen.getAllByLabelText(label)[index] as HTMLInputElement;
}

async function mount() {
    render(() => <Channels />);
    await waitFor(() => expect(readVendorPolicies).toHaveBeenCalled());
    await waitFor(() =>
        expect(screen.getByText("Allowed origins")).toBeTruthy(),
    );
}

describe("the Channels & payments screen", () => {
    beforeEach(() => {
        localStorage.clear();
        vi.clearAllMocks();
        readChannels.mockResolvedValue({ enabled: ["SALES_CHANNEL_DINE_IN"] });
        readTender.mockResolvedValue({ accepted: ["PAYMENT_METHOD_CASH"] });
        readQrGuardrails.mockResolvedValue({
            staff_confirmation_required: false,
            per_table_limit: 4,
            rate_window_secs: 30,
            business_hours: null,
        });
        readVendorPolicies.mockResolvedValue(INTEGRATIONS_VENDORS);
        readOrigins.mockResolvedValue(null);
        effectiveConfig.mockResolvedValue({ qr_ordering_enabled: true });
        selectTenant(TENANT.id, TENANT.name);
        selectStore(STORE.id, STORE.name);
    });
    afterEach(cleanup);

    it("reads a vendors node in the integrations shape without a raw error, and shows what the store runs", async () => {
        await mount();
        await waitFor(() => expect(checkbox("Takeaway").checked).toBe(false));
        expect(
            screen.queryByText(/TypeError|Cannot read properties/),
        ).toBeNull();
        expect(checkbox("Dine-in").checked).toBe(true);
        expect(checkbox("Cash").checked).toBe(true);
        expect(checkbox("Card").checked).toBe(false);
        // QR is on at this store; the QR channel box follows the switch.
        expect(checkbox("QR").checked).toBe(true);
        expect(
            checkbox("Require staff confirmation before firing").checked,
        ).toBe(false);
        expect(
            screen.getByText(
                /delivery apps are set on the Integrations screen/,
            ),
        ).toBeTruthy();
        expect(
            screen.getByRole("button", { name: "Publish vendor policies" }),
        ).toHaveProperty("disabled", true);
        expect(publishVendorPolicies).not.toHaveBeenCalled();
    });

    it("still fills the vendor policies from a node in the policy shape", async () => {
        readVendorPolicies.mockResolvedValue({
            policies: [
                {
                    vendor: "Sandbox delivery",
                    enabled: true,
                    availability: "VENDOR_AVAILABILITY_BUSY",
                    prep_minutes: 25,
                    suppressed_items: [],
                },
            ],
        });
        await mount();
        await waitFor(() =>
            expect(
                (screen.getByLabelText("Vendor") as HTMLInputElement).value,
            ).toBe("Sandbox delivery"),
        );
        expect(
            screen.getByRole("button", { name: "Publish vendor policies" }),
        ).toHaveProperty("disabled", false);
    });

    it("takes down only the card whose read failed", async () => {
        readTender.mockRejectedValue(new Error("network down"));
        readVendorPolicies.mockResolvedValue(null);
        await mount();
        await waitFor(() => expect(checkbox("Takeaway").checked).toBe(false));
        expect(checkbox("Dine-in").checked).toBe(true);
        expect(checkbox("QR").checked).toBe(true);
        expect(
            screen.getAllByText(/could not be read for this store/).length,
        ).toBe(1);
        expect(screen.queryByText(/network down/)).toBeNull();
        expect(
            screen.getByRole("button", { name: "Publish payment methods" }),
        ).toHaveProperty("disabled", true);
        expect(
            screen.getByRole("button", { name: "Publish channels" }),
        ).toHaveProperty("disabled", false);
    });
});
