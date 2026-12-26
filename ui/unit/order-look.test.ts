// How the order screen reads its package nodes' properties (ADR-0312 decision 2): a property a node
// sets wins, and one it leaves out, or sets to a value this release does not know, reads as what the
// till drew before for the device class.

import { describe, expect, it } from "vitest";

import type { ScreenNode } from "../../packages/package-renderer/src/components";
import { billPlacement, billWidth, menuColumns, showsFavourites, tileSize } from "../src/package/order-look";

const node = (properties?: ScreenNode["properties"]): ScreenNode =>
    properties === undefined ? { component_id: "order_layout" } : { component_id: "order_layout", properties };

describe("the order screen's look", () => {
    it("puts the bill where the node says, else a bar on a tablet and a column elsewhere", () => {
        expect(billPlacement(node({ bill: "bar" }), "DEVICE_CLASS_TERMINAL")).toBe("bar");
        expect(billPlacement(node({ bill: "side" }), "DEVICE_CLASS_TABLET")).toBe("side");
        expect(billPlacement(node(), "DEVICE_CLASS_TABLET")).toBe("bar");
        expect(billPlacement(node(), "DEVICE_CLASS_PHONE")).toBe("side");
        expect(billPlacement(node(), "DEVICE_CLASS_TERMINAL")).toBe("side");
        expect(billPlacement(node({ bill: "floating" }), "DEVICE_CLASS_PHONE")).toBe("side");
    });

    it("sizes the bill's column only where the node names a width", () => {
        expect(billWidth(node({ bill_width: "narrow" }))).toBe("var(--size-bill-narrow)");
        expect(billWidth(node({ bill_width: "medium" }))).toBe("var(--size-bill-medium)");
        expect(billWidth(node({ bill_width: "wide" }))).toBe("var(--size-bill-wide)");
        expect(billWidth(node())).toBeUndefined();
        expect(billWidth(node({ bill_width: "huge" }))).toBeUndefined();
    });

    it("takes a column count within its bounds, and none otherwise", () => {
        expect(menuColumns(node({ columns: 1 }))).toBe(1);
        expect(menuColumns(node({ columns: 6 }))).toBe(6);
        for (const columns of [0, 7, 2.5, "3"]) {
            expect(menuColumns(node({ columns }))).toBeUndefined();
        }
        expect(menuColumns(node())).toBeUndefined();
    });

    it("draws regular tiles unless the node asks for compact or large ones", () => {
        expect(tileSize(node({ tile_size: "compact" }))).toBe("compact");
        expect(tileSize(node({ tile_size: "large" }))).toBe("large");
        expect(tileSize(node())).toBe("regular");
        expect(tileSize(node({ tile_size: "giant" }))).toBe("regular");
    });

    it("draws the favourites row unless the node switches it off", () => {
        expect(showsFavourites(node())).toBe(true);
        expect(showsFavourites(node({ favourites: true }))).toBe(true);
        expect(showsFavourites(node({ favourites: false }))).toBe(false);
    });
});
