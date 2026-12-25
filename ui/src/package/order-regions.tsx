// The order screen's parts as catalogued components (ADR-0190, ADR-0203 decision 1).
//
// The order screen hands its regions over through `./regions.tsx`; these three containers draw the
// screen's grid around them, and the default package's `order` screen arranges both.

import type { JSX } from "solid-js";

import { Children, type NodeProps } from "../../../packages/package-renderer/src/render";
import { deviceClass } from "../lib/device-class";
import { billPlacement, billWidth } from "./order-look";

// `order_layout`: the order column and the menu. Where the package puts the bill (`bill`, ADR-0312):
// `side`, side by side from a terminal's width and one above the other below it; `bar`, the menu is
// the screen and the bill a panel over its foot. `data-bill` is what `bill-bar:` (`app.css`) reads.
// The bill column is `bill_width` wide where the package sets one, the menu taking the rest; where it
// sets none, the menu is the 20rem it always was.
export function OrderLayout(props: NodeProps): JSX.Element {
  const placement = () => billPlacement(props.node, deviceClass());
  const width = () => billWidth(props.node);
  return (
    <section
      class="grid gap-4 p-4"
      classList={{
        "terminal:grid-cols-[1fr_20rem]": placement() === "side" && width() === undefined,
        "terminal:grid-cols-[var(--bill-width)_minmax(0,1fr)]": placement() === "side" && width() !== undefined,
      }}
      style={width() === undefined ? undefined : { "--bill-width": width() }}
      data-bill={placement()}
    >
      <Children {...props} />
    </section>
  );
}

// `order_column`: the header and the bill. `min-w-0` on both grid items, or neither can shrink below
// its content and the column runs wider than a phone: a grid item's `min-width` is `auto`, not `0`.
// In the bar this column's own box is dissolved (`contents`): its header becomes a row of the screen
// above the menu, and its body becomes the panel at the bottom.
export function OrderColumn(props: NodeProps): JSX.Element {
  return (
    <div class="min-w-0 bill-bar:contents">
      <Children {...props} />
    </div>
  );
}

// `order_menu`: in the bar the menu is the screen, with room at its foot for the closed panel.
export function OrderMenu(props: NodeProps): JSX.Element {
  return (
    <aside class="min-w-0 bill-bar:pb-56">
      <Children {...props} />
    </aside>
  );
}
