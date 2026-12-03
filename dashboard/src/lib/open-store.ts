// "Mở cửa hàng": what a store still lacks before it can sell, read from what it already runs
// (ADR-0262 decision 5). Read-only: each step is ✓ when the store has what the step publishes, ✗
// when not, and a step whose prerequisite is ✗ names what must come first. Nothing here writes or
// blocks a write; the cloud's own prerequisite checks (ADR-0122 §7) stay the gate.

import type { MessageKey } from "../i18n";
import type { ScreenId } from "../state/screens";

/** One step of opening a store. */
export type OpenStep = {
  readonly id: StepId;
  /** The step's name. */
  readonly key: MessageKey;
  /** The screen the step is done on. */
  readonly screen: ScreenId;
  /** The config nodes the store must run, all of them, for the step to be done. */
  readonly nodes: readonly string[];
  /** The steps that must be done first. */
  readonly after: readonly StepId[];
};

export type StepId =
  | "settings"
  | "tax"
  | "menu"
  | "channels"
  | "floor"
  | "people"
  | "devices"
  | "einvoice";

/**
 * The steps, in the order they must be done. Tax and the store's locale before the menu is the
 * cloud's own rule (ADR-0122 §7); a menu before its channels and floor is the order the wizard has
 * always told HQ; people, devices and the e-invoice symbol need only the store's own settings.
 */
export const OPEN_STEPS: readonly OpenStep[] = [
  { id: "settings", key: "openStore.step.settings", screen: "storeSettings", nodes: ["locale", "store_profile"], after: [] },
  { id: "tax", key: "openStore.step.tax", screen: "taxRates", nodes: ["tax"], after: ["settings"] },
  { id: "menu", key: "openStore.step.menu", screen: "catalog", nodes: ["menu"], after: ["settings", "tax"] },
  { id: "channels", key: "openStore.step.channels", screen: "channels", nodes: ["channels", "tender"], after: ["menu"] },
  { id: "floor", key: "openStore.step.floor", screen: "floor", nodes: ["floor"], after: ["menu"] },
  { id: "people", key: "openStore.step.people", screen: "people", nodes: ["permissions"], after: ["settings"] },
  { id: "devices", key: "openStore.step.devices", screen: "devices", nodes: [], after: ["settings"] },
  { id: "einvoice", key: "openStore.step.einvoice", screen: "einvoices", nodes: ["einvoice"], after: ["settings"] },
];

/** What a store runs, as the checklist reads it. */
export type StoreFacts = {
  /** The config nodes the store has had published. */
  readonly published: ReadonlySet<string>;
  /** How many devices the store has that are not archived. */
  readonly devices: number;
};

/** One step's state: done, and the earlier steps that are not, in order. */
export type StepState = { readonly step: OpenStep; readonly done: boolean; readonly waitsFor: readonly OpenStep[] };

/** Every step's state for a store. */
export function readiness(facts: StoreFacts): StepState[] {
  const done = new Map<StepId, boolean>();
  for (const step of OPEN_STEPS) {
    done.set(
      step.id,
      step.id === "devices" ? facts.devices > 0 : step.nodes.every((node) => facts.published.has(node)),
    );
  }
  return OPEN_STEPS.map((step) => ({
    step,
    done: done.get(step.id) ?? false,
    waitsFor: OPEN_STEPS.filter((earlier) => step.after.includes(earlier.id) && !done.get(earlier.id)),
  }));
}
