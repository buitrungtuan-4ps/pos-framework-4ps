// A screen's regions, each inside its own error boundary (ADR-0320 decision 1, migration plan step
// 2.8): the regions a screen hands the renderer (`RegionsContext`), each drawn inside the kit's
// `Region`, so one that throws shows its own error state with Try again and the rest of the screen
// keeps working. The order screen is the first to use it.

import type { ComponentId } from "../../../packages/package-renderer/src/components";
import type { Region as RegionView, Regions } from "../../../packages/package-renderer/src/regions";
import { t } from "../i18n";
import { Region } from "../kit/Region";

/** `regions`, each drawn inside a `Region` named by its component id. */
export function bounded(regions: Regions): Regions {
  const wrapped: Partial<Record<ComponentId, RegionView>> = {};
  for (const [id, draw] of Object.entries(regions) as [ComponentId, RegionView | undefined][]) {
    if (draw !== undefined) {
      wrapped[id] = (props) => (
        <Region name={id} message={t("common.region_error")} retry={t("common.try_again")}>
          {draw(props)}
        </Region>
      );
    }
  }
  return wrapped;
}
