// The console's route-level error boundary. A screen that throws, or whose chunk cannot be loaded,
// takes only the page area with it: the nav, the header and the footer stay, and the operator gets a
// way forward instead of a blank page.
//
// A chunk that cannot be loaded means this tab is older than the server's build
// (`lib/stale-build.ts`), so the way forward is a reload. Anything else is a fault in the screen;
// the operator can try it again, and moving to another screen clears it.

import { useLocation } from "@solidjs/router";
import { createEffect, ErrorBoundary, on, type ParentProps, Show } from "solid-js";

import { t } from "../i18n";
import { isChunkLoadError, staleBuild } from "../lib/stale-build";
import { Button } from "./ui";

/** "A new version of the console is available", with the button that loads it. */
export function NewVersionPanel(props: { onReload?: () => void }) {
  const reload = () => (props.onReload ? props.onReload() : window.location.reload());
  return (
    <div role="alert" class="flex flex-col items-start gap-3 rounded-token border border-line bg-surface-raised p-4">
      <p class="font-medium text-ink">{t("app.newVersion")}</p>
      <p class="text-sm text-ink-muted">{t("app.newVersionHint")}</p>
      <Button onClick={reload}>{t("app.reload")}</Button>
    </div>
  );
}

function ScreenErrorPanel(props: { onRetry: () => void }) {
  return (
    <div role="alert" class="flex flex-col items-start gap-3 rounded-token border border-danger bg-surface-raised p-4">
      <p class="font-medium text-danger">{t("app.screenError")}</p>
      <p class="text-sm text-ink-muted">{t("app.screenErrorHint")}</p>
      <Button variant="secondary" onClick={() => props.onRetry()}>{t("app.tryAgain")}</Button>
    </div>
  );
}

/** Wraps the routed screen. `onReload` replaces the page reload, for a test. */
export function RouteBoundary(props: ParentProps<{ onReload?: () => void }>) {
  const location = useLocation();
  let resetBoundary: (() => void) | undefined;
  // Another screen is another chance: leaving the one that failed clears the boundary.
  createEffect(
    on(
      () => location.pathname,
      () => {
        const reset = resetBoundary;
        resetBoundary = undefined;
        reset?.();
      },
      { defer: true },
    ),
  );
  // A stale build seen through `vite:preloadError` is said above the screen rather than instead of
  // it: a screen that did load keeps whatever the operator was typing until they choose to reload.
  return (
    <>
      <Show when={staleBuild()}>
        <div class="mb-4">
          <NewVersionPanel onReload={props.onReload} />
        </div>
      </Show>
      <ErrorBoundary
        fallback={(caught, reset) => {
          resetBoundary = reset;
          if (isChunkLoadError(caught)) {
            return (
              <Show when={!staleBuild()}>
                <NewVersionPanel onReload={props.onReload} />
              </Show>
            );
          }
          return <ScreenErrorPanel onRetry={reset} />;
        }}
      >
        {props.children}
      </ErrorBoundary>
    </>
  );
}
