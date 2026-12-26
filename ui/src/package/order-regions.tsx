// The order screen's parts as catalogued components (ADR-0190, ADR-0203 decision 1).
//
// The order screen hands its regions over through `./regions.tsx`; these three containers draw the
// screen's grid around them, and the default package's `order` screen arranges both.

import { For, Show, type JSX } from "solid-js";

import type { ScreenNode } from "../../../packages/package-renderer/src/components";
import { Children, RenderNode, type NodeProps } from "../../../packages/package-renderer/src/render";
import { Screen } from "../kit/Screen";
import { ScrollRegion } from "../kit/ScrollRegion";
import { SplitPane, type PaneWidth } from "../kit/SplitPane";
import { deviceClass } from "../lib/device-class";
import { billPlacement, billWidth } from "./order-look";

// `order_layout`: the order column and the menu. Where the package puts the bill (`bill`, ADR-0312):
// `side`, the kit's `SplitPane` (ADR-0321 decisions 1 and 5), side by side on a terminal and one
// above the other below it; `bar`, the menu is the screen and the bill a panel over its foot.
// `data-bill` is what `bill-bar:` and `bill-side:` (`app.css`) read.
//
// Side by side, the bill's pane is `bill_width` wide where the package sets one, the menu taking the
// rest; where it sets none, the menu is the 20rem it always was and the bill takes the rest. The
// bill's pane is the one holding `order_column`, wherever the package puts it.
//
// The screen is a kit `Screen` filling the frame's screen row (ADR-0321 decision 1), its body one
// `ScrollRegion`. Side by side, the split is bounded to that region's height, so the region has
// nothing to scroll and each pane scrolls inside itself; otherwise the screen scrolls in it.
export function OrderLayout(props: NodeProps): JSX.Element {
  const placement = () => billPlacement(props.node, deviceClass());
  return (
    <Screen>
      <ScrollRegion body>
        <Show
          when={placement() === "side"}
          fallback={
            <section class="grid gap-4 p-4" data-bill="bar">
              <Children {...props} />
            </section>
          }
        >
          <section class="p-4 terminal:h-full" data-bill="side">
            <OrderSplit {...props} />
          </section>
        </Show>
      </ScrollRegion>
    </Screen>
  );
}

/** The menu's width beside a bill whose package sets no `bill_width`: 20rem, as the till always drew it. */
const MENU_WIDTH: PaneWidth = "narrow";

// The two panes: the first child in the start pane, the rest in the end pane, each scrolling on its
// own on a terminal.
function OrderSplit(props: NodeProps): JSX.Element {
  const children = () => props.node.children ?? [];
  const pane = (nodes: readonly ScreenNode[]) => <For each={nodes}>{(child) => <RenderNode node={child} depth={props.depth + 1} />}</For>;
  const billFirst = () => children()[0]?.component_id !== "order_menu";
  const bill = () => billWidth(props.node);
  const menu = () => (bill() === undefined ? MENU_WIDTH : undefined);
  return (
    <SplitPane
      bounded
      class="gap-4"
      startWidth={billFirst() ? bill() : menu()}
      endWidth={billFirst() ? menu() : bill()}
      start={pane(children().slice(0, 1))}
      end={pane(children().slice(1))}
    />
  );
}

// `order_column`: the header and the bill. `min-w-0` on both grid items, or neither can shrink below
// its content and the column runs wider than a phone: a grid item's `min-width` is `auto`, not `0`.
// Beside the menu on a terminal its own box is dissolved (`contents`): the bill's pane of the
// `SplitPane` is the column, the header on top, the bill's lines scrolling under it and Send and
// Take payment its last row (`bill-side:`, `app.css`). In the bar it is dissolved too: its header
// becomes a row of the screen above the menu, and its body becomes the panel at the bottom.
export function OrderColumn(props: NodeProps): JSX.Element {
  return (
    <div class="min-w-0 bill-side:contents bill-bar:contents">
      <Children {...props} />
    </div>
  );
}

// `order_menu`: in the bar the menu is the screen, with room at its foot for the closed panel. Beside
// the bill on a terminal it scrolls in its own pane of the `SplitPane`, under its pinned category tabs.
export function OrderMenu(props: NodeProps): JSX.Element {
  return (
    <aside class="min-w-0 bill-bar:pb-56">
      <Children {...props} />
    </aside>
  );
}
