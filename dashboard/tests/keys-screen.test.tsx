// Keys (ADR-0280): the Owner sees each key's fingerprint, how it is kept and how it rotates, and a
// key that is not set says so. The screen never has a value to show: the server sends none.

import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it, vi } from "vitest";

import { setLocale, t } from "../src/i18n";
import { KEPT_IN_LABEL, Keys, rotationLabel } from "../src/screens/Keys";

vi.mock("../src/api/keys", () => ({
    listKeys: () =>
        Promise.resolve({
            keys: [
                {
                    register_id: "K8",
                    name: "table_token_secret",
                    fingerprint: "7b4e-1e91-20da-a469",
                    kept_in: "KEY_KEPT_IN_BUNDLE",
                    rotation_days: 365,
                    rotation_command: "pos-cloud keys rotate table-token",
                },
                {
                    register_id: "K21",
                    name: "store_lan_root",
                    fingerprint: "3F2A 9C01 77B0 0D1E 5A6C 2B90 11FE 4C3D",
                    kept_in: "KEY_KEPT_IN_BUNDLE",
                    rotation_days: null,
                    rotation_command: null,
                },
                {
                    register_id: "K9",
                    name: "internal_shared_secret",
                    fingerprint: null,
                    kept_in: "KEY_KEPT_IN_BUNDLE",
                    rotation_days: null,
                    rotation_command: null,
                },
            ],
        }),
}));

afterEach(cleanup);

describe("Keys", () => {
    it("lists fingerprints, how each key is kept and its rotation", async () => {
        setLocale("en");
        render(() => <Keys />);
        expect(
            screen.getByRole("heading", { name: t("keys.title") }),
        ).toBeTruthy();
        expect(await screen.findByText("7b4e-1e91-20da-a469")).toBeTruthy();
        expect(
            screen.getByText("pos-cloud keys rotate table-token"),
        ).toBeTruthy();
        expect(screen.getByText(t("keys.notSet"))).toBeTruthy();
        expect(screen.getByText(rotationLabel(365))).toBeTruthy();
        expect(screen.getAllByText(t("keys.rotation.onNeed")).length).toBe(2);
        // K21, the store-LAN root (ADR-0281): no rotation command yet, and the row says so.
        expect(screen.getByText("3F2A 9C01 77B0 0D1E 5A6C 2B90 11FE 4C3D")).toBeTruthy();
        expect(screen.getByText(t("keys.rotation.storeLanRoot"))).toBeTruthy();
    });

    it("names every way a key is kept in each language", () => {
        for (const locale of ["en", "vi", "ja"] as const) {
            setLocale(locale);
            for (const key of Object.values(KEPT_IN_LABEL)) {
                expect(t(key)).not.toBe(key);
            }
            expect(rotationLabel(30)).toContain("30");
        }
        setLocale("en");
    });
});
