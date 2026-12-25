// The order screen's opening tab and favourites row, from the store's `menu_screen` node on the
// `/api/layout` read (ADR-0312 decision 3). Kept beside the store rather than in it: `null` for
// either means the first tab and no row, which is what a store that sets neither draws.

import { createSignal } from "solid-js";

import type { LayoutResponse } from "../api/schemas";

export interface MenuScreen {
  opening: string | null;
  favourites: string | null;
}

const [current, setCurrent] = createSignal<MenuScreen>({ opening: null, favourites: null });

/** The opening tab and favourites category the store last sent. */
export const menuScreen = current;

/** Takes the `menu_screen` choices off a layout read; an edge that sends neither clears both. */
export function applyMenuScreen(response: LayoutResponse): void {
  setCurrent({
    opening: response.default_category_id ?? null,
    favourites: response.favourites_category_id ?? null,
  });
}
