// The till draws for the device class the store publishes for it (ADR-0201 decision 3, ADR-0321
// decision 4): the class `GET /api/session` names, where its till names one, else the class this
// device was last published, else the screen's breakpoints. A package screen's variant follows it,
// and so does the root's `data-device-class`, which the `tablet:`/`terminal:` variants read.

import { afterEach, describe, expect, it, vi } from "vitest";
import { render } from "solid-js/web";

import { deviceClass, publishDeviceClass } from "../src/lib/device-class";
import { NO_ACTS, PackageScreen } from "../src/package/screen";
import { applyScreens } from "../src/state/package-screens";
import { takeSession } from "../src/state/session";

const SESSION = { signed_in: false, lease_standing: "active", sign_in_ready: true, permissions_enforced: false, permissions: [], permissions_with_approval: [], idle_lock_seconds: 0, opening_float_minor: 0 };

afterEach(() => {
    publishDeviceClass(undefined);
    vi.unstubAllGlobals();
    vi.resetModules();
    applyScreens({ running: null });
    document.body.innerHTML = "";
});

describe("the device class", () => {
    it("is the one the session names, and the screen's where it names none", () => {
        // jsdom has no `matchMedia`: the screen reads as a terminal.
        expect(deviceClass()).toBe("DEVICE_CLASS_TERMINAL");
        takeSession({ ...SESSION, device_class: "DEVICE_CLASS_KITCHEN_DISPLAY" } as never);
        expect(deviceClass()).toBe("DEVICE_CLASS_KITCHEN_DISPLAY");
        takeSession({ ...SESSION, device_class: "DEVICE_CLASS_UNSPECIFIED" } as never);
        expect(deviceClass()).toBe("DEVICE_CLASS_TERMINAL");
        takeSession({ ...SESSION, device_class: "DEVICE_CLASS_PHONE" } as never);
        takeSession(SESSION as never);
        expect(deviceClass()).toBe("DEVICE_CLASS_TERMINAL");
    });

    it("chooses the variant a package screen draws, and draws it again when it changes", () => {
        const base = { screen_id: "welcome", root: { component_id: "screen_frame" } };
        const phone = { screen_id: "welcome", root: { component_id: "stack" } };
        applyScreens({ running: { screens: [{ body: base }, { selector: { device_class: "DEVICE_CLASS_PHONE" }, body: phone }] } });
        const target = document.createElement("div");
        document.body.append(target);
        const dispose = render(() => PackageScreen({ screenId: "welcome", host: NO_ACTS }), target);
        expect(target.firstElementChild?.tagName).toBe("SECTION");
        publishDeviceClass("DEVICE_CLASS_PHONE");
        expect(target.firstElementChild?.tagName).toBe("DIV");
        dispose();
    });

    it("is the root attribute, and the published class wins over a width that disagrees", () => {
        // jsdom has no `matchMedia`: the screen reads as a terminal.
        expect(document.documentElement.dataset["deviceClass"]).toBe("terminal");
        publishDeviceClass("DEVICE_CLASS_PHONE");
        expect(deviceClass()).toBe("DEVICE_CLASS_PHONE");
        expect(document.documentElement.dataset["deviceClass"]).toBe("phone");
        publishDeviceClass("DEVICE_CLASS_KITCHEN_DISPLAY");
        expect(document.documentElement.dataset["deviceClass"]).toBe("kitchen_display");
        // A class from a newer release chooses no variant here: the root takes the screen's.
        publishDeviceClass("DEVICE_CLASS_WRISTWATCH");
        expect(document.documentElement.dataset["deviceClass"]).toBe("terminal");
        publishDeviceClass(undefined);
        expect(document.documentElement.dataset["deviceClass"]).toBe("terminal");
    });

    it("is remembered across a reload until a session read answers, and read from the screen after one that names none", async () => {
        // A phone-wide screen, on a device the store publishes as a terminal.
        vi.stubGlobal("matchMedia", (query: string) => ({ matches: false, media: query, addEventListener: () => undefined }));
        publishDeviceClass("DEVICE_CLASS_TERMINAL");
        expect(localStorage.getItem("pos.device_class")).toBe("DEVICE_CLASS_TERMINAL");

        vi.resetModules();
        const reloaded = await import("../src/lib/device-class");
        expect(reloaded.deviceClass()).toBe("DEVICE_CLASS_TERMINAL");
        expect(document.documentElement.dataset["deviceClass"]).toBe("terminal");

        reloaded.publishDeviceClass(undefined);
        expect(reloaded.deviceClass()).toBe("DEVICE_CLASS_PHONE");
        expect(document.documentElement.dataset["deviceClass"]).toBe("phone");
        expect(localStorage.getItem("pos.device_class")).toBeNull();
    });
});
