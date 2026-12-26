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

import { createContext, For, useContext, type JSX } from "solid-js";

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
  return (
    <Screen header={<div class={`${width()} px-4 pt-4`}>{drawn(true)}</div>}>
      <ScrollRegion body>
        <section class={`${width()} px-4 pb-4`}>{drawn(false)}</section>
      </ScrollRegion>
    </Screen>
  );
}
