// The order screen's menu grid, in the columns and tile size the package's `menu_buttons` node sets
// (ADR-0312 decision 2). Every grid of buttons the menu draws, the search's matches and each level
// of the layout, is one of these, so they agree.
//
// A node that sets no `columns` draws the grid the till drew before: two columns on a phone, three
// on a tablet, one on a terminal. One that does draws that many on every width, as one inline
// style, so the count is the package's and not a breakpoint's.

import { createContext, useContext, type JSX } from "solid-js";

import type { TileSize } from "../package/order-look";

/** What the `menu_buttons` node sets for the grids under it. */
export interface MenuLook {
  readonly columns: number | undefined;
  readonly tile: TileSize;
}

export const MenuLookContext = createContext<MenuLook>({ columns: undefined, tile: "regular" });

/** The classes a tile size adds to each button in the grid; `regular` is the button as it is. */
const TILE: Readonly<Record<TileSize, string>> = {
  compact: "[&_button]:py-1 [&_button]:text-sm",
  regular: "",
  large: "[&_button]:min-h-[5.5rem] [&_button]:flex-col [&_button]:items-start [&_button]:justify-center [&_button]:text-lg",
};

export function MenuGrid(props: { children: JSX.Element; outcome?: string }): JSX.Element {
  const look = useContext(MenuLookContext);
  const columns = () => look.columns;
  return (
    <div
      class={`grid gap-2 ${TILE[look.tile]}`}
      classList={{ "grid-cols-2 tablet:grid-cols-3 terminal:grid-cols-1": columns() === undefined }}
      style={columns() === undefined ? undefined : { "grid-template-columns": `repeat(${columns()}, minmax(0, 1fr))` }}
      data-outcome={props.outcome}
    >
      {props.children}
    </div>
  );
}
