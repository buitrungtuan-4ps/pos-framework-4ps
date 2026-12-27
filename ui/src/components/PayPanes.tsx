// How the pay flow (`../screens/Pay.tsx`) lays out its blocks, by the `pay_layout` it is drawn in
// (`../package/pay-regions.tsx`, ADR-0337).
//
// - **No layout** (a package that does not name `pay_layout`): today's screen. The kit's unbounded
//   `SplitPane`, two panes on a terminal and one column below it, scrolled together by the screen's
//   body, with the `ActionBar` after it at the body's foot.
// - **`side`** (a terminal): the bounded `SplitPane`, the start pane `startWidth` wide. The amount
//   owed is pinned at the head of the start pane and the rest of each pane is its own `ScrollRegion`,
//   so a long split by item never carries the cash keys off the screen.
// - **`stack`**: the amount owed pinned at the head, then one column in one `ScrollRegion`, the
//   blocks in the order their `order-*` gives, as a phone reads them.
//
// In both bounded layouts the `ActionBar` (Take cash) is the last row, under what scrolls (ADR-0321
// decision 1). It reads the layout from `PayLayoutContext`, no store, and holds no words.

import { Match, Switch, useContext, type JSX } from "solid-js";

import { ScrollRegion } from "../kit/ScrollRegion";
import { SplitPane } from "../kit/SplitPane";
import { PayLayoutContext } from "../package/pay-regions";

export function PayPanes(props: {
  /** The amount owed on one line, pinned where the flow is bounded. */
  readonly amount: JSX.Element;
  /** The start pane's blocks: the figure's notices, the split and tip, the reductions. */
  readonly start: JSX.Element;
  /** The end pane's blocks: the tenders. */
  readonly end: JSX.Element;
  /** The screen's `ActionBar`. */
  readonly actions: JSX.Element;
}): JSX.Element {
  const look = useContext(PayLayoutContext);
  const layout = () => look?.();
  return (
    <Switch fallback={<><SplitPane start={props.start} end={props.end} />{props.actions}</>}>
      <Match when={layout()?.panes === "side"}>
        <SplitPane
          bounded
          class="min-h-0 flex-1"
          startWidth={layout()?.startWidth}
          start={<><div class="shrink-0">{props.amount}</div><ScrollRegion body>{props.start}</ScrollRegion></>}
          end={<ScrollRegion body>{props.end}</ScrollRegion>}
        />
        {props.actions}
      </Match>
      <Match when={layout()?.panes === "stack"}>
        <div class="shrink-0">{props.amount}</div>
        <ScrollRegion body>
          <div class="flex min-w-0 flex-col">
            {props.start}
            {props.end}
          </div>
        </ScrollRegion>
        {props.actions}
      </Match>
    </Switch>
  );
}

/** What the flow draws in place of its panes (a settled, voided or ended bill): its own region when bounded. */
export function PayScroll(props: { readonly children: JSX.Element }): JSX.Element {
  const bounded = useContext(PayLayoutContext) !== undefined;
  return bounded ? <ScrollRegion body>{props.children}</ScrollRegion> : props.children;
}
