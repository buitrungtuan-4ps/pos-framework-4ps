// How the order screen is drawn, from its package nodes' properties (ADR-0312 decision 2).
//
// `order_layout` says where the bill goes (`bill`: `side` or `bar`) and how wide its column is
// beside the menu (`bill_width`); `menu_buttons` says how many columns the menu's grid has
// (`columns`, 1 to 6) and how large a tile is (`tile_size`). The screen designer sets them per
// device class through the screen's variants. A property a node leaves out reads as what the till
// drew before for the device class, so a package published before these properties draws as it did.

import type { PropertyValue, ScreenNode } from "../../../packages/package-renderer/src/components";

/** Where the bill is drawn: a column beside (or, where narrow, above) the menu, or a bar at its foot. */
export type BillPlacement = "side" | "bar";

/** How large a menu tile is. */
export type TileSize = "compact" | "regular" | "large";

const TABLET = "DEVICE_CLASS_TABLET";

function property(node: ScreenNode, name: string): PropertyValue | undefined {
  return node.properties?.[name];
}

/** Where the bill goes: the node's `bill`, else a bar on a tablet and a column on any other class. */
export function billPlacement(node: ScreenNode, deviceClass: string): BillPlacement {
  const value = property(node, "bill");
  if (value === "side" || value === "bar") {
    return value;
  }
  return deviceClass === TABLET ? "bar" : "side";
}

// The three widths are the layout size tokens in `packages/shared/styles/scale.css` (20/24/28rem),
// named rather than restated, so the column is drawn from the one place that holds them.
const BILL_WIDTHS: Readonly<Record<string, string>> = {
  narrow: "var(--size-bill-narrow)",
  medium: "var(--size-bill-medium)",
  wide: "var(--size-bill-wide)",
};

/**
 * The bill column's width beside the menu, as a CSS length, or `undefined` for the column the till
 * drew before (the bill taking what the menu's 20rem leaves).
 */
export function billWidth(node: ScreenNode): string | undefined {
  const value = property(node, "bill_width");
  return typeof value === "string" ? BILL_WIDTHS[value] : undefined;
}

/** The fewest and the most columns `columns` takes, as the catalogue bounds it. */
const COLUMNS = { min: 1, max: 6 } as const;

/**
 * How many columns the menu's grid has: the node's `columns` within its bounds, or `undefined` for
 * the grid the till drew before (two on a phone, three on a tablet, one on a terminal).
 */
export function menuColumns(node: ScreenNode): number | undefined {
  const value = property(node, "columns");
  return typeof value === "number" && Number.isInteger(value) && value >= COLUMNS.min && value <= COLUMNS.max
    ? value
    : undefined;
}

/** Whether the favourites row is drawn: unless the node switches it off (ADR-0312 decision 3). */
export function showsFavourites(node: ScreenNode): boolean {
  return property(node, "favourites") !== false;
}

/** How large a tile is: the node's `tile_size`, else `regular`, which is what every tile was. */
export function tileSize(node: ScreenNode): TileSize {
  const value = property(node, "tile_size");
  return value === "compact" || value === "large" ? value : "regular";
}
