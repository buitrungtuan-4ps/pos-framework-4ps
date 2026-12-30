// The till's `screen_frame` (ADR-0190, ADR-0321 decision 1): a package screen's frame drawn as a kit
// `Screen`. Its `page_header` children are the screen's header, pinned above the body, and the rest
// is the body, one `ScrollRegion`, so a long list scrolls under the title rather than taking it off
// the screen. The width the package names bounds both, as the renderer's own frame does
// (`packages/package-renderer/src/base.tsx`), and the spacing is that frame's.
//
// A screen moves onto it by drawing its package tree inside `KitFrame` (step 3.7 of the UI
// migration). A screen that has not yet keeps the renderer's frame, inside the till's default
// scrolling body (`../App.tsx`), and scrolls as it always has. The console's preview draws the
// renderer's frame alone.
//
// A body holding a layout that bounds itself (`pay_layout`, `./pay-regions.tsx`, ADR-0337) is not a
// `ScrollRegion`: it is a column as tall as the screen's body, the layout taking what its siblings
// leave and scrolling only its own regions. On a frame too short to bound the page scrolls instead.

import { createContext, For, Show, useContext, type JSX } from "solid-js";

import { BASE } from "../../../packages/package-renderer/src/base";
import { RenderNode, textProperty, type NodeProps } from "../../../packages/package-renderer/src/render";
import { Screen } from "../kit/Screen";
import { ScrollRegion } from "../kit/ScrollRegion";

/** Whether the screen drawn inside it is on the kit; a screen opts in by providing `true`. */
export const KitFrame = createContext(false);

/** The bound of each width a package may name, as the renderer's frame has them. */
const WIDTH: Readonly<Record<string, string>> = {
  full: "",
  narrow: "mx-auto max-w-xl",
  medium: "mx-auto max-w-2xl",
  small: "mx-auto max-w-sm",
};

/** The components that bound themselves to the screen's body and scroll only their own regions. */
const BOUNDS_ITSELF: ReadonlySet<string> = new Set(["pay_layout"]);

/** `screen_frame` in the till: the kit's `Screen` for a screen on the kit, else the renderer's frame. */
export function TillScreenFrame(props: NodeProps): JSX.Element {
  if (!useContext(KitFrame)) {
    return BASE.screen_frame(props);
  }
  const width = () => WIDTH[textProperty(props.node, "width") ?? "full"] ?? "";
  const children = () => props.node.children ?? [];
  const drawn = (header: boolean) => (
    <For each={children().filter((child) => (child.component_id === "page_header") === header)}>
      {(child) => <RenderNode node={child} depth={props.depth + 1} />}
    </For>
  );
  const bounded = () => children().some((child) => BOUNDS_ITSELF.has(child.component_id));
  return (
    <Screen header={<div class={`${width()} px-4 pt-4`}>{drawn(true)}</div>}>
      <Show
        when={bounded()}
        fallback={
          <ScrollRegion body focusable>
            <section class={`${width()} px-4 pb-4`}>{drawn(false)}</section>
          </ScrollRegion>
        }
      >
        <section class={`${width()} flex min-h-0 w-full flex-1 flex-col px-4 pb-4 frame-short:flex-none`}>{drawn(false)}</section>
      </Show>
    </Screen>
  );
}
