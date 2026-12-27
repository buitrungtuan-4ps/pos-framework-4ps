// How the pay screen reads its `pay_layout` node's properties (ADR-0337 decision 1): a property the
// node sets wins where the device can draw it, and one it leaves out, or sets to a value this release
// does not know, reads as the device class's default.

import { describe, expect, it } from "vitest";

import type { ScreenNode } from "../../packages/package-renderer/src/components";
import { payPanes, payStartWidth } from "../src/package/pay-look";

const node = (properties?: ScreenNode["properties"]): ScreenNode =>
    properties === undefined ? { component_id: "pay_layout" } : { component_id: "pay_layout", properties };

describe("the pay screen's layout", () => {
    it("draws two panes on a terminal and one column below it, unless the node says otherwise", () => {
        expect(payPanes(node(), "DEVICE_CLASS_TERMINAL")).toBe("side");
        expect(payPanes(node(), "DEVICE_CLASS_TABLET")).toBe("stack");
        expect(payPanes(node(), "DEVICE_CLASS_PHONE")).toBe("stack");
        expect(payPanes(node({ panes: "stack" }), "DEVICE_CLASS_TERMINAL")).toBe("stack");
        expect(payPanes(node({ panes: "side" }), "DEVICE_CLASS_TERMINAL")).toBe("side");
        expect(payPanes(node({ panes: "floating" }), "DEVICE_CLASS_TERMINAL")).toBe("side");
    });

    it("never squeezes two panes onto a class narrower than a terminal", () => {
        expect(payPanes(node({ panes: "side" }), "DEVICE_CLASS_TABLET")).toBe("stack");
        expect(payPanes(node({ panes: "side" }), "DEVICE_CLASS_PHONE")).toBe("stack");
    });

    it("sizes the start pane only where the node names a width", () => {
        expect(payStartWidth(node({ start_width: "narrow" }))).toBe("narrow");
        expect(payStartWidth(node({ start_width: "medium" }))).toBe("medium");
        expect(payStartWidth(node({ start_width: "wide" }))).toBe("wide");
        expect(payStartWidth(node())).toBeUndefined();
        expect(payStartWidth(node({ start_width: "huge" }))).toBeUndefined();
    });
});
