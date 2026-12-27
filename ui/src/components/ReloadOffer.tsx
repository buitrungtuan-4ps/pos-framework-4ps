// The offer to reload a till older than its edge (ADR-0340 decision 3, ADR-0111): a tab loaded
// before an OTA keeps running its old bundle, which draws a newer package component only as its
// children. The till offers a reload and never reloads by itself: a reload in the middle of a sale
// would throw away what the operator is doing.
//
// So it is offered only where the till holds no sale (the floor, sign-in and the two kitchen
// boards), and only when the page is served by the edge it talks to, where a reload fetches the
// edge's own bundle; a second origin's bundle is not the edge's to replace. While a sheet or the
// idle lock is open, the banner is inert under it like the rest of the screen. Later hides it until
// the edge names another release.

import { Show, createSignal, type JSX } from "solid-js";

import { Button } from "../../../packages/ui-kit/src/Button";
import { edgeBase } from "../api/credentials";
import { edgeIsAhead, edgeVersion } from "../api/edgeVersion";
import { t } from "../i18n";
import { SCREENS } from "../state/screens";

/** The screens a till holds no sale on. */
const QUIET: ReadonlySet<string> = new Set([SCREENS.floor.path, SCREENS.signIn.path, SCREENS.kds.path, SCREENS.expo.path]);

/** Whether a reload is offered at `path`, unless Later was chosen for the release the edge names. */
export function reloadOffered(path: string, later: string | null): boolean {
  const base = edgeBase();
  const served = base === "" || base === window.location.origin;
  return served && QUIET.has(path) && edgeIsAhead() && later !== edgeVersion();
}

export function ReloadOffer(props: { path: () => string; reload?: () => void }): JSX.Element {
  const [later, setLater] = createSignal<string | null>(null);
  return (
    <Show when={reloadOffered(props.path(), later())}>
      <div
        role="status"
        class="flex flex-wrap items-center gap-3 border-b border-line border-s-4 border-s-accent bg-surface-raised px-4 py-2"
        data-outcome="reload-offer"
      >
        <p class="min-w-0 flex-1 text-sm font-semibold text-ink">{t("version.ahead_title")}</p>
        <Button onClick={() => (props.reload ?? (() => window.location.reload()))()}>{t("version.reload")}</Button>
        <Button onClick={() => setLater(edgeVersion())}>{t("version.later")}</Button>
      </div>
    </Show>
  );
}
