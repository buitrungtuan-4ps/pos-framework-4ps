// The offer to reload a till older than its edge (ADR-0340 decision 3, ADR-0111): a tab loaded
// before an OTA keeps running its old bundle, which draws a newer package component only as its
// children. The till offers a reload and never reloads by itself: a reload in the middle of a sale
// would throw away what the operator is doing.
//
// So it is offered only where the till holds no sale (the floor, sign-in, the two kitchen boards,
// the counter with no order on its pad, and a kiosk's screen before a guest's first tap). A reload
// fetches the edge's own bundle only when the page is served by the edge it talks to; a page from a
// second origin (ADR-0111) is told instead that it needs an update, with no Reload, since its bundle
// is not the edge's to replace. While a sheet or the idle lock is open, the banner is inert under it
// like the rest of the screen. Later hides it until the edge names another release.

import { Show, createEffect, createSignal, onCleanup, type JSX } from "solid-js";

import { Button } from "../../../packages/ui-kit/src/Button";
import { edgeBase } from "../api/credentials";
import { edgeIsAhead, edgeVersion } from "../api/edgeVersion";
import { t } from "../i18n";
import { SCREENS } from "../state/screens";

/** The screens a till holds no sale on, the counter while its pad holds none. */
const QUIET: ReadonlySet<string> = new Set([SCREENS.floor.path, SCREENS.signIn.path, SCREENS.kds.path, SCREENS.expo.path, SCREENS.counter.path]);

/**
 * Whether the counter's pad holds an order, being charged or just paid (`screens/Takeaway.tsx`), at
 * `/counter` or at `/`, which is the counter on a store with no tables.
 */
const [padHeld, holdPad] = createSignal(false);

/** Holds the offer back while `held` says an order is on the counter's pad, and lets it go on unmount. */
export function holdPadWhile(held: () => boolean): void {
  createEffect(() => holdPad(held()));
  onCleanup(() => holdPad(false));
}

/** Whether the till holds no sale at `path`. */
export function quietAt(path: string): boolean {
  return QUIET.has(path) && !padHeld();
}

/**
 * What is offered where `quiet` to a page older than its edge: a reload to a page the edge serves, an
 * update notice to one from a second origin, or nothing once Later was chosen for that release.
 */
export function reloadOffered(quiet: boolean, later: string | null): "reload" | "update" | null {
  if (!quiet || !edgeIsAhead() || later === edgeVersion()) return null;
  const base = edgeBase();
  return base === "" || base === window.location.origin ? "reload" : "update";
}

export function ReloadOffer(props: { quiet: () => boolean; reload?: () => void }): JSX.Element {
  const [later, setLater] = createSignal<string | null>(null);
  return (
    <Show when={reloadOffered(props.quiet(), later())}>
      {(offer) => (
        <div
          role="status"
          class="flex flex-wrap items-center gap-3 border-b border-line border-s-4 border-s-accent bg-surface-raised px-4 py-2"
          data-outcome={offer() === "reload" ? "reload-offer" : "update-notice"}
        >
          <p class="min-w-0 flex-1 text-sm font-semibold text-ink">{t(offer() === "reload" ? "version.ahead_title" : "version.update_needed")}</p>
          <Show when={offer() === "reload"}>
            <Button onClick={() => (props.reload ?? (() => window.location.reload()))()}>{t("version.reload")}</Button>
          </Show>
          <Button onClick={() => setLater(edgeVersion())}>{t("version.later")}</Button>
        </div>
      )}
    </Show>
  );
}
