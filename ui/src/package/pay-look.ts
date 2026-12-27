// How the pay screen is laid out, from its `pay_layout` node's properties (ADR-0337 decision 1).
//
// `panes` says whether what scrolls is two panes side by side (`side`) or one column (`stack`), and
// `start_width` how wide the start pane is beside the other. The screen designer sets them per
// device class through the screen's variants. A property a node leaves out, or sets to a value this
// release does not know, reads as what the device class draws by default: side by side on a
// terminal, one column below it.

import type { PropertyValue, ScreenNode } from "../../../packages/package-renderer/src/components";
import type { PaneWidth } from "../kit/SplitPane";

/** What scrolls on the pay screen: two panes side by side, or one column. */
export type PayPanes = "side" | "stack";

const TERMINAL = "DEVICE_CLASS_TERMINAL";

function property(node: ScreenNode, name: string): PropertyValue | undefined {
  return node.properties?.[name];
}

/**
 * The panes drawn: the node's `panes`, else `side` on a terminal and `stack` below it. Two panes
 * side by side need the terminal's width, where the kit's `SplitPane` splits, so `side` on a
 * smaller class reads as `stack`: one column, never two squeezed ones.
 */
export function payPanes(node: ScreenNode, deviceClass: string): PayPanes {
  if (deviceClass !== TERMINAL) {
    return "stack";
  }
  return property(node, "panes") === "stack" ? "stack" : "side";
}

/**
 * The start pane's width beside the other, one of the layout's pane widths (the size tokens
 * `--size-bill-*` in `packages/shared/styles/scale.css`), or `undefined` for two even panes, as the
 * till drew them before.
 */
export function payStartWidth(node: ScreenNode): PaneWidth | undefined {
  const value = property(node, "start_width");
  return value === "narrow" || value === "medium" || value === "wide" ? value : undefined;
}
