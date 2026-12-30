// A screen the till loads when it is first opened, not with its entry (migration plan step 6.2): the
// screens a till opens rarely (store setup, pairing, claiming a box, devices, the cash shift, and the
// kitchen boards on a till that is not one). Measured before it shipped: an entry 21 kB gzip
// lighter, and a cold boot to the floor about a ninth faster, a warm reload unchanged
// (`docs/metrics/till-boot-2026-12-phase-6.md`).
//
// While its chunk loads nothing is drawn, and after `LOADING_SHOWN_AFTER_MS` a loading line: the
// edge serves the chunk from the store's own network, so most opens never show it. A chunk that
// cannot be loaded, or not within `SCREEN_LOAD_WITHIN_MS`, shows an error state instead of a blank
// screen: an edge out of reach, or an OTA that replaced the till's files under a page still running
// the old release (the edge answers a file it no longer has with `index.html`, so the import fails).
// **Try again** loads it again; **Reload** fetches the release the edge now serves, which is what
// the old page needs after an update (the reload offer, `./ReloadOffer.tsx`, says the same on the
// quiet screens).

import { Match, Show, Switch, createResource, createSignal, onCleanup, type Component, type JSX } from "solid-js";
import { Dynamic } from "solid-js/web";

import { Button } from "../../../packages/ui-kit/src/Button";
import { t } from "../i18n";

/** How long a screen's chunk may take before the till says it could not be loaded. */
export const SCREEN_LOAD_WITHIN_MS = 10_000;

/** How long the till draws nothing before it says the screen is loading. */
export const LOADING_SHOWN_AFTER_MS = 300;

/** `load`, or a rejection once `within` ms have passed without it. */
function bounded<T>(load: () => Promise<T>, within: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error("the screen took too long to load")), within);
  });
  return Promise.race([load(), late]).finally(() => clearTimeout(timer));
}

/** The loading line, drawn only once a load has taken longer than `LOADING_SHOWN_AFTER_MS`. */
function Loading(): JSX.Element {
  const [shown, setShown] = createSignal(false);
  const timer = setTimeout(() => setShown(true), LOADING_SHOWN_AFTER_MS);
  onCleanup(() => clearTimeout(timer));
  return (
    <Show when={shown()}>
      <p role="status" class="p-4 text-ink-muted" data-outcome="screen-loading">
        {t("screen.loading")}
      </p>
    </Show>
  );
}

/** What the till says when a screen's chunk could not be loaded. */
function LoadFailed(props: { retry: () => void; reload: () => void }): JSX.Element {
  return (
    <div role="alert" class="m-4 flex flex-col items-start gap-3 rounded-token border border-danger bg-surface p-4" data-outcome="screen-load-failed">
      <p class="text-danger">{t("screen.load_failed")}</p>
      <div class="flex flex-wrap gap-3">
        <Button onClick={props.retry}>{t("common.try_again")}</Button>
        <Button onClick={props.reload}>{t("version.reload")}</Button>
      </div>
    </div>
  );
}

/**
 * A component that loads `load`'s screen when it is first drawn, and draws it from then on. A load
 * that failed is tried again on **Try again** or when the screen is next opened; one that landed is
 * kept for the page's lifetime.
 */
export function lazyScreen<P extends object = object>(
  load: () => Promise<Component<P>>,
  options: { within?: number; reload?: () => void } = {},
): Component<P> {
  let held: Component<P> | undefined;
  const fetchScreen = async (): Promise<Component<P>> => {
    held ??= await bounded(load, options.within ?? SCREEN_LOAD_WITHIN_MS);
    return held;
  };
  return (props) => {
    if (held !== undefined) {
      return <Dynamic<Component<P>> component={held} {...props} />;
    }
    const [screen, { refetch }] = createResource(fetchScreen);
    const ready = (): Component<P> | undefined => (screen.state === "ready" ? screen() : undefined);
    return (
      <Switch fallback={<Loading />}>
        <Match when={screen.state === "errored"}>
          <LoadFailed
            retry={() => void refetch()}
            reload={options.reload ?? (() => window.location.reload())}
          />
        </Match>
        <Match when={ready()}>{(component) => <Dynamic<Component<P>> component={component()} {...props} />}</Match>
      </Switch>
    );
  };
}
