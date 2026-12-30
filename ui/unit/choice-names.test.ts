// A choice's name on a line (`src/state/slices/order.ts`): looked up in one map per price book, not by
// walking the menu for every choice of every line, and following the price book as it changes.

import { afterEach, expect, it } from "vitest";

import type { MenuItemResponse } from "../src/api/schemas";
import { setState } from "../src/state/slices/core";
import { choiceRowsOf } from "../src/state/slices/order";

afterEach(() => {
  setState("menu", []);
  setState("walkInMenu", { takeaway: [] });
});

const dish = (id: string, name: string) => ({ menu_item_id: id, display_name: name }) as MenuItemResponse;
const names = (...ids: string[]) => choiceRowsOf(undefined, ids).map((row) => row.text);

it("reads the menu once for any number of lines", () => {
  let reads = 0;
  const MENU = 200;
  setState(
    "menu",
    Array.from({ length: MENU }, (_, index) => ({
      get menu_item_id() {
        reads += 1;
        return `m${index}`;
      },
      display_name: `Dish ${index}`,
    })) as unknown as MenuItemResponse[],
  );
  const LINES = 30;
  for (let line = 0; line < LINES; line += 1) {
    expect(names(`m${MENU - 1}`)).toEqual([`Dish ${MENU - 1}`]);
  }
  // Twice at most: once to ask whether the id is named yet, once to name it.
  expect(reads).toBeLessThanOrEqual(MENU * 2);
});

it("names a choice from the store's book first, then the counter's, and by its id where neither does", () => {
  setState("menu", [dish("m1", "Oat milk")]);
  setState("walkInMenu", { takeaway: [dish("m1", "Oat milk, to go"), dish("m2", "Lid")] });
  expect(names("m1", "m2", "m3")).toEqual(["Oat milk", "Lid", "m3"]);
  setState("menu", [dish("m1", "Oat drink")]);
  expect(names("m1")).toEqual(["Oat drink"]);
});
