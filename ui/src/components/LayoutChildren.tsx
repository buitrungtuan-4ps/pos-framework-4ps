// The levels below a tab on the order screen (ADR-0288): each child category that sells is a headed
// section with its buttons and sub-categories, then its own children, indented once per level. The
// edge caps the depth, so the recursion is bounded.

import { For, type JSX } from "solid-js";

import type { LayoutButton, LayoutCategory } from "../api/schemas";

const GRID = "grid grid-cols-2 gap-2 tablet:grid-cols-3 terminal:grid-cols-1";

export function LayoutChildren(props: {
  of: readonly LayoutCategory[] | undefined;
  selling: () => Set<string>;
  button: (button: LayoutButton) => JSX.Element;
}): JSX.Element {
  const shown = () => (props.of ?? []).filter((child) => props.selling().has(child.display_category_id));
  return (
    <For each={shown()}>
      {(child) => (
        <div class="mt-3 ps-2" data-outcome="layout-child">
          <h4 class="mb-2 text-xs text-ink-muted">{child.name}</h4>
          <div class={GRID}>
            <For each={child.buttons}>{(button) => props.button(button)}</For>
          </div>
          <For each={child.subcategories}>
            {(subcategory) => (
              <div class="mt-2">
                <h5 class="mb-2 text-xs text-ink-muted">{subcategory.name}</h5>
                <div class={GRID}>
                  <For each={subcategory.buttons}>{(button) => props.button(button)}</For>
                </div>
              </div>
            )}
          </For>
          <LayoutChildren of={child.children} selling={props.selling} button={props.button} />
        </div>
      )}
    </For>
  );
}
