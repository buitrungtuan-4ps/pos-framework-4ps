// The order screen's parts as catalogued components (ADR-0190, ADR-0203 decision 1).
//
// The order screen hands its regions over through `./regions.tsx`; these three containers draw the
// screen's grid around them, and the default package's `order` screen arranges both.

import type { JSX } from "solid-js";

import { Children, type NodeProps } from "../../../packages/package-renderer/src/render";
import { Screen } from "../kit/Screen";
import { ScrollRegion } from "../kit/ScrollRegion";
import { deviceClass } from "../lib/device-class";
import { billPlacement, billWidth } from "./order-look";

// `order_layout`: the order column and the menu. Where the package puts the bill (`bill`, ADR-0312):
// `side`, side by side from a terminal's width and one above the other below it; `bar`, the menu is
// the screen and the bill a panel over its foot. `data-bill` is what `bill-bar:` (`app.css`) reads.
// The bill column is `bill_width` wide where the package sets one, the menu taking the rest; where it
// sets none, the menu is the 20rem it always was.
//
// The screen is a kit `Screen` filling the frame's screen row (ADR-0321 decision 1), its body one
// `ScrollRegion`. Side by side, the grid is exactly that region's height, so the region has nothing
// to scroll and each column scrolls inside itself (`app.css`); otherwise the screen scrolls in it.
export function OrderLayout(props: NodeProps): JSX.Element {
  const placement = () => billPlacement(props.node, deviceClass());
  const width = () => billWidth(props.node);
  return (
    <Screen>
      <ScrollRegion body>
        <section
          class="grid gap-4 p-4"
          classList={{
            "terminal:h-full terminal:grid-rows-[minmax(0,1fr)]": placement() === "side",
            "terminal:grid-cols-[1fr_20rem]": placement() === "side" && width() === undefined,
            "terminal:grid-cols-[var(--bill-width)_minmax(0,1fr)]": placement() === "side" && width() !== undefined,
          }}
          style={width() === undefined ? undefined : { "--bill-width": width() }}
          data-bill={placement()}
        >
          <Children {...props} />
        </section>
      </ScrollRegion>
    </Screen>
  );
}

// `order_column`: the header and the bill. `min-w-0` on both grid items, or neither can shrink below
// its content and the column runs wider than a phone: a grid item's `min-width` is `auto`, not `0`.
// Beside the menu on a terminal it is a column of the bounded screen: the header on top, the bill
// filling the rest (`bill-side:`, `app.css`). In the bar this column's own box is dissolved (`contents`): its header becomes a row of the screen
// above the menu, and its body becomes the panel at the bottom.
export function OrderColumn(props: NodeProps): JSX.Element {
  return (
    <div class="min-w-0 bill-side:flex bill-side:min-h-0 bill-side:flex-col bill-bar:contents">
      <Children {...props} />
    </div>
  );
}

// `order_menu`: in the bar the menu is the screen, with room at its foot for the closed panel. Beside
// the bill on a terminal it scrolls inside its own column, under its pinned category tabs.
export function OrderMenu(props: NodeProps): JSX.Element {
  return (
    <aside class="min-w-0 bill-side:min-h-0 bill-side:overflow-y-auto bill-bar:pb-56">
      <Children {...props} />
    </aside>
  );
}
