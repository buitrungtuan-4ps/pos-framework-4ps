// The scale's reading (`src/components/WeightDisplay.tsx`): asked every half second, one read at a
// time, so slow reads neither pile up nor land out of order.

import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { render } from "solid-js/web";

import { api } from "../src/api/client";
import type { MenuItemResponse, ScaleResponse } from "../src/api/schemas";
import { WeightDisplay } from "../src/components/WeightDisplay";
import { askWeight, stopWeighing } from "../src/state/weigh";

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  stopWeighing();
  document.body.replaceChildren();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

it("asks the scale again only once it has answered", async () => {
  const answers: ((reading: ScaleResponse) => void)[] = [];
  const read = vi.spyOn(api, "readScale").mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
  const dispose = render(WeightDisplay, document.body);
  askWeight({ menu_item_id: "m1", display_name: "Beef", sold_by_weight: true } as MenuItemResponse);
  await vi.advanceTimersByTimeAsync(3_000);
  expect(read).toHaveBeenCalledTimes(1);

  answers[0]?.({ state: "SCALE_STATE_STABLE", net_grams: 375 } as ScaleResponse);
  await vi.advanceTimersByTimeAsync(500);
  expect(document.querySelector('[data-outcome="scale-reading"]')?.textContent).toBe("0.375 kg");
  expect(read).toHaveBeenCalledTimes(2);
  dispose();
});
