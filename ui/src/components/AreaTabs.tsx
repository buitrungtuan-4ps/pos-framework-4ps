// The floor's top-level areas as a row of buttons, one pressed (ADR-0211): a store on several floors shows one at a time, so a
// server upstairs does not scroll past the ground floor. Drawn only for a nested store with more than
// one top-level area; a store whose areas are all at the top keeps the screen it always had. One line
// that scrolls sideways; the edge with areas past it fades, and the chosen one is kept in view
// (`../lib/more-cue.ts`).

import { For, Show, type JSX } from "solid-js";

import { t } from "../i18n";
import { moreCue } from "../lib/more-cue";
import { activeTop, chooseTop, floorIsNested, topAreas } from "../state/floor-tree";

export function AreaTabs(): JSX.Element {
  return (
    <Show when={floorIsNested() && topAreas().length > 1}>
      <div ref={moreCue} class="mb-4 overflow-x-auto" role="group" aria-label={t("floor.area_tabs")} data-outcome="area-tabs">
        <div class="flex w-max gap-2">
          <For each={topAreas()}>
            {(top) => (
              <button
                type="button"
                aria-pressed={activeTop() === top.id}
                class="min-h-touch shrink-0 rounded-token border border-line px-4 aria-pressed:border-accent aria-pressed:bg-surface aria-pressed:font-semibold"
                data-area-tab={top.id}
                onClick={() => chooseTop(top.id)}
              >
                {top.name}
              </button>
            )}
          </For>
        </div>
      </div>
    </Show>
  );
}
