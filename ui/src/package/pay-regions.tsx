// The pay screen's layout as a catalogued component (ADR-0337, ADR-0190).
//
// `pay_layout` holds the pay screen's flow (`pay_flow`, drawn by `../screens/Pay.tsx`) and bounds it
// to the frame's screen row: it fills the row and tells the flow how to lay out what scrolls through
// `PayLayoutContext`. With `side` the flow draws its two panes in the kit's bounded `SplitPane`, each
// its own `ScrollRegion`, the start pane `start_width` wide; with `stack` one column in one
// `ScrollRegion`. Either way the amount owed is pinned at the head and Take cash at the foot
// (ADR-0321 decision 1). A flow drawn outside it reads no context and scrolls with the screen's body,
// as every pay screen did before.
//
// On a frame too short to bound (`frame-short:`, `../app.css`) it does not fill the row, so the page
// scrolls, as every bounded screen does there.

import { createContext, type JSX } from "solid-js";

import { Children, type NodeProps } from "../../../packages/package-renderer/src/render";
import type { PaneWidth } from "../kit/SplitPane";
import { deviceClass } from "../lib/device-class";
import { payPanes, payStartWidth, type PayPanes } from "./pay-look";

/** How the flow inside a `pay_layout` lays out what scrolls. */
export interface PayLook {
  readonly panes: PayPanes;
  readonly startWidth: PaneWidth | undefined;
}

/** The layout of the `pay_layout` the flow is drawn in, read as it changes; none outside one. */
export const PayLayoutContext = createContext<(() => PayLook) | undefined>(undefined);

export function PayLayout(props: NodeProps): JSX.Element {
  const layout = (): PayLook => ({ panes: payPanes(props.node, deviceClass()), startWidth: payStartWidth(props.node) });
  return (
    <div class="flex min-h-0 flex-1 flex-col frame-short:flex-none" data-pay-panes={layout().panes}>
      <PayLayoutContext.Provider value={layout}>
        <Children {...props} />
      </PayLayoutContext.Provider>
    </div>
  );
}
