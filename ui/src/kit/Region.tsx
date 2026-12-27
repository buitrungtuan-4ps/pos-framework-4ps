// A region's error boundary (ADR-0320 decision 1, migration plan step 2.8): a screen is a set of
// regions, and one that throws while it draws takes only itself down. In its place it says that this
// part could not be shown and offers **Try again**, which draws the region afresh; the regions
// beside it, and the frame around them, keep working. Without it a fault in the menu blanked the
// whole order screen, the bill and its Send and Take payment with it.
//
// It catches what a region throws while it draws or updates, not what an event handler throws: a
// tap's failure is the screen's to say (`../components/RefusalPanel.tsx`).
//
// Pure: the sentence, the button's label and what to do when the error state shows are the caller's.

import { ErrorBoundary, type JSX } from "solid-js";

import { Button } from "../../../packages/ui-kit/src/Button";

export function Region(props: {
  /** Which region this is, as `data-region` names it for a test and a reader of the DOM. */
  name: string;
  /** What the error state says, in the operator's language. */
  message: string;
  /** The label of the button that draws the region again. */
  retry: string;
  /** Called each time the error state shows (ADR-0335: the screen counts it for the edge's log). */
  onError?: () => void;
  children: JSX.Element;
}): JSX.Element {
  return (
    <ErrorBoundary
      fallback={(_error, reset) => {
        props.onError?.();
        return (
          <div role="alert" class="flex flex-col items-start gap-3 rounded-token border border-danger bg-surface p-4" data-region-error={props.name}>
            <p class="text-danger">{props.message}</p>
            <Button data-outcome="region-retry" onClick={reset}>
              {props.retry}
            </Button>
          </div>
        );
      }}
    >
      {props.children}
    </ErrorBoundary>
  );
}
