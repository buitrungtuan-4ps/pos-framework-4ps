// "Mở cửa hàng": what a store still lacks before it can sell, read from what it already runs
// (ADR-0262 decision 5). Read-only: each step is ✓ when the store has what the step publishes, ✗
// when not, and a step whose prerequisite is ✗ names what must come first. Nothing here writes or
// blocks a write; the cloud's own prerequisite checks (ADR-0122 §7) stay the gate. "Nhân sự" needs
// somebody holding a role at the store, and "Hóa đơn điện tử" a symbol where the store's country
// issues e-invoices, and reads "không áp dụng" where it does not (ADR-0266 decision 5, UX Phase 3).

import type { MessageKey } from "../i18n";
import type { ScreenId } from "../state/screens";

/** One step of opening a store. */
export type OpenStep = {
  readonly id: StepId;
  /** The step's name. */
  readonly key: MessageKey;
  /** The screen the step is done on. */
  readonly screen: ScreenId;
  /** The Settings area's node group the step is done in, when it is one (`lib/node-groups.ts`). */
  readonly group?: string;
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
  { id: "settings", key: "openStore.step.settings", screen: "settingsArea", group: "store", nodes: ["locale", "store_profile"], after: [] },
  { id: "tax", key: "openStore.step.tax", screen: "taxRates", nodes: ["tax"], after: ["settings"] },
  { id: "menu", key: "openStore.step.menu", screen: "catalog", nodes: ["menu"], after: ["settings", "tax"] },
  { id: "channels", key: "openStore.step.channels", screen: "settingsArea", group: "channels", nodes: ["channels", "tender"], after: ["menu"] },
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
  /**
   * Whether an active person holds an active role at the store, through any assignment that reaches
   * it (ADR-0266 decision 5); `undefined` when the console could not read it, and then the
   * `permissions` node alone decides, as before.
   */
  readonly roleHeld?: boolean;
  /**
   * The store's e-invoicing: whether its issue moment needs a symbol (the store's own value, else
   * its country's), `null` while its country is not known yet, and whether a symbol is set.
   * `undefined` when the console could not read it, and then the `einvoice` node alone decides.
   */
  readonly invoicing?: { readonly needsSymbol: boolean | null; readonly symbol: boolean };
};

/**
 * One step's state: done, the earlier steps that are not, in order, and whether the step does not
 * apply to this store at all (counted as done: a country with no e-invoice has nothing to do).
 */
export type StepState = {
  readonly step: OpenStep;
  readonly done: boolean;
  readonly waitsFor: readonly OpenStep[];
  readonly notApplicable?: boolean;
};

/** Whether one step is done, and whether it applies. */
function stepDone(step: OpenStep, facts: StoreFacts): { done: boolean; notApplicable?: boolean } {
  if (step.id === "devices") {
    return { done: facts.devices > 0 };
  }
  if (step.id === "people" && facts.roleHeld !== undefined) {
    return { done: facts.roleHeld };
  }
  if (step.id === "einvoice" && facts.invoicing !== undefined) {
    const { needsSymbol, symbol } = facts.invoicing;
    return needsSymbol === false ? { done: true, notApplicable: true } : { done: needsSymbol === true && symbol };
  }
  return { done: step.nodes.every((node) => facts.published.has(node)) };
}

/** Every step's state for a store. */
export function readiness(facts: StoreFacts): StepState[] {
  const states = new Map(OPEN_STEPS.map((step) => [step.id, stepDone(step, facts)]));
  const done = (id: StepId) => states.get(id)?.done ?? false;
  return OPEN_STEPS.map((step) => ({
    step,
    done: done(step.id),
    waitsFor: OPEN_STEPS.filter((earlier) => step.after.includes(earlier.id) && !done(earlier.id)),
    ...(states.get(step.id)?.notApplicable === true ? { notApplicable: true } : {}),
  }));
}

/** The issue moment that needs no symbol: the store issues no e-invoice. */
const ISSUE_MOMENT_OFF = "EINVOICE_ISSUE_MOMENT_OFF";

/**
 * Whether a store needs an e-invoice symbol: by its own published issue moment, else by the one its
 * country's pack starts a store with, else none. `null` while the store names no country.
 */
export function symbolNeeded(
  issueMoment: string | null,
  country: string | null,
  countryIssueMoment: (country: string) => string | null,
): boolean | null {
  if (issueMoment !== null) {
    return issueMoment !== ISSUE_MOMENT_OFF;
  }
  if (country === null) {
    return null;
  }
  const seeded = countryIssueMoment(country);
  return seeded !== null && seeded !== ISSUE_MOMENT_OFF;
}
