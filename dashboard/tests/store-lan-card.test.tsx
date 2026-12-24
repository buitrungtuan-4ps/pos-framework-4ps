// HTTPS on the store LAN on the Devices screen (ADR-0281): the root's short fingerprint leads, the
// full one is there for MDM, and each store shows its mode and how many devices still use HTTP, or
// "Not reported" while its server has sent no counts, never a zero it did not send.

import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import { setLocale, t } from "../src/i18n";
import { selectTenant } from "../src/state/session";
import { MODE_LABEL, StoreLanCard, httpDevicesLabel, modeLabel } from "../src/screens/devices/StoreLanCard";

const view = vi.hoisted(() => ({
    root: {
        fingerprint: "3F2A 9C01 77B0 0D1E 5A6C 2B90 11FE 4C3D",
        fingerprint_sha256: "3F:2A:9C:01",
        created_time: 1766300000000,
        not_after_time: 2081660000000,
    } as null | Record<string, unknown>,
}));

vi.mock("../src/api/store-lan-tls", () => ({
    readStoreLanTls: () =>
        Promise.resolve({
            root: view.root,
            stores: [
                {
                    store_id: "s1",
                    mode: "STORE_LAN_TLS_MODE_OFFERED",
                    intermediate_expiry_time: 1797836000000,
                    http_device_count: 3,
                    https_device_count: 5,
                    device_counts_reported_time: 1766300000000,
                },
                {
                    store_id: "s2",
                    mode: "STORE_LAN_TLS_MODE_OFF",
                    intermediate_expiry_time: null,
                    http_device_count: 0,
                    https_device_count: 0,
                    device_counts_reported_time: null,
                },
            ],
        }),
}));
vi.mock("../src/api/client", () => ({
    api: {
        listStores: () =>
            Promise.resolve([
                { store_id: "s1", name: "District 1" },
                { store_id: "s2", name: "Thao Dien" },
            ]),
    },
}));

afterEach(cleanup);

describe("StoreLanCard", () => {
    it("shows the root's fingerprint and each store's mode and devices on HTTP", async () => {
        setLocale("en");
        selectTenant("t1", "Tenant");
        render(() => <StoreLanCard />);
        expect(await screen.findByText("3F2A 9C01 77B0 0D1E 5A6C 2B90 11FE 4C3D")).toBeTruthy();
        expect(screen.getByText("3F:2A:9C:01")).toBeTruthy();
        expect(screen.getByText("District 1")).toBeTruthy();
        expect(screen.getByText(t("devices.storeLan.mode.offered"))).toBeTruthy();
        const counts = screen.getAllByTestId("store-lan-http").map((cell) => cell.textContent);
        expect(counts).toContain("3");
        expect(counts).toContain(t("devices.storeLan.notReported"));
        expect(screen.getByText(t("devices.storeLan.noIntermediate"))).toBeTruthy();
    });

    it("says there is no root yet rather than an empty fingerprint", async () => {
        view.root = null;
        setLocale("en");
        selectTenant("t1", "Tenant");
        render(() => <StoreLanCard />);
        expect(await screen.findByText(t("devices.storeLan.noRoot"))).toBeTruthy();
    });

    it("reads an unknown mode as off, and names every mode in each language", () => {
        expect(modeLabel("STORE_LAN_TLS_MODE_SOMETHING_NEW")).toBe(modeLabel("STORE_LAN_TLS_MODE_OFF"));
        expect(
            httpDevicesLabel({
                store_id: "s",
                mode: "STORE_LAN_TLS_MODE_OFF",
                intermediate_expiry_time: null,
                http_device_count: 0,
                https_device_count: 0,
                device_counts_reported_time: null,
            }),
        ).toBe(t("devices.storeLan.notReported"));
        for (const locale of ["en", "vi", "ja"] as const) {
            setLocale(locale);
            for (const key of Object.values(MODE_LABEL)) {
                expect(t(key)).not.toBe(key);
            }
        }
        setLocale("en");
    });
});
