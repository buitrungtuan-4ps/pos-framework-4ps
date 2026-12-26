// The component gallery, `/__kit` (ADR-0320 decisions 5 and 9, migration plan step 2.2): every
// shared component of the till drawn in each state it has, on one page, so a reviewer sees a change
// to one in every place at once and the visual regression test (`../../../tests/kit.spec.mjs`) can
// photograph each specimen. It grows with the kit: a new component or state lands with its specimen
// in the same pull request.
//
// Built only outside production: `main.tsx` mounts it behind `import.meta.env.DEV`, so a production
// build drops this module and everything only it imports. It reads no store and calls no edge.
//
// `?class=phone|tablet|terminal` and `?theme=light|dark` set the root's `data-device-class` and
// `data-theme` before the first render (`applyGalleryParams`), which is how the test draws each
// specimen on each class in each theme.

import { createSignal, For, type JSX } from "solid-js";
import { MemoryRouter, createMemoryHistory } from "@solidjs/router";

import { ChoiceList } from "../../components/ChoiceList";
import { CodePad } from "../../components/CodePad";
import { Keypad } from "../../components/Keypad";
import { MenuGrid, MenuLookContext, type MenuLook } from "../../components/MenuGrid";
import { RefusalPanel } from "../../components/RefusalPanel";
import { VendorBadge } from "../../components/VendorBadge";
import { WriteRefused } from "../../components/WriteRefused";
import { CheckRow, PageHeader } from "../../components/ui";
import { Nav, type NavItem } from "../Nav";
import {
  CHECK_ROWS,
  CHOICE_ROWS,
  CLASSES,
  DISHES,
  NAV_ITEMS,
  NAV_ITEMS_LONG,
  NAV_LABEL,
  NAV_SHOWN,
  PAD_LABEL,
  REFUSAL,
  THEMES,
  VENDOR,
} from "./fixtures";

/** Takes `?class=` and `?theme=` onto the root, where the variants and the palette read them. */
export function applyGalleryParams(search: string): void {
  const params = new URLSearchParams(search);
  const root = document.documentElement;
  const deviceClass = CLASSES.find((name) => name === params.get("class"));
  if (deviceClass !== undefined) {
    root.dataset["deviceClass"] = deviceClass;
  }
  const theme = THEMES.find((name) => name === params.get("theme"));
  if (theme !== undefined) {
    root.dataset["theme"] = theme;
  }
}

/** One component in one state, named `<component>/<state>` for the test and the reader. */
function Specimen(props: { name: string; children: JSX.Element }): JSX.Element {
  return (
    <section class="rounded-token border border-line bg-surface p-3" data-specimen={props.name}>
      <h2 class="mb-2 font-mono text-xs text-ink-muted">{props.name}</h2>
      {props.children}
    </section>
  );
}

const TILE = "min-h-touch rounded-token border border-line bg-surface-raised px-3 text-start";

/** The menu grid with the look a package's `menu_buttons` node would set. */
function Grid(props: { look: MenuLook }): JSX.Element {
  return (
    <MenuLookContext.Provider value={props.look}>
      <MenuGrid>
        <For each={DISHES}>
          {(dish) => (
            <button type="button" class={TILE}>
              {dish}
            </button>
          )}
        </For>
      </MenuGrid>
    </MenuLookContext.Provider>
  );
}

/** The nav under a router of its own that is on `NAV_SHOWN`, so one destination is the current one. */
function NavOn(props: { items: readonly NavItem[] }): JSX.Element {
  const history = createMemoryHistory();
  history.set({ value: NAV_SHOWN });
  return <MemoryRouter history={history} root={() => <Nav label={NAV_LABEL} items={props.items} />} />;
}

function Pads(): JSX.Element {
  const [amount, setAmount] = createSignal("125000");
  const [percent, setPercent] = createSignal("10");
  const [code, setCode] = createSignal("A01");
  const [pin, setPin] = createSignal("");
  return (
    <>
      <Specimen name="Keypad/amount-with-notes">
        <Keypad value={amount()} onChange={setAmount} notes />
      </Specimen>
      <Specimen name="Keypad/percent">
        <Keypad value={percent()} onChange={setPercent} mode="percent" />
      </Specimen>
      <Specimen name="CodePad/text">
        <CodePad value={code()} onChange={setCode} mode="text" label={PAD_LABEL} />
      </Specimen>
      <Specimen name="CodePad/digits">
        <CodePad value={pin()} onChange={setPin} mode="digits" label={PAD_LABEL} />
      </Specimen>
    </>
  );
}

export function Gallery(): JSX.Element {
  return (
    <main class="mx-auto grid max-w-5xl gap-4 p-4" data-outcome="kit-gallery">
      <Specimen name="PageHeader/lg">
        <PageHeader title={DISHES[0]} />
      </Specimen>
      <Specimen name="PageHeader/xl-long">
        <PageHeader title={DISHES[1]} size="xl" />
      </Specimen>
      <Specimen name="CheckRow/plain-and-minus">
        <For each={CHECK_ROWS}>{(row) => <CheckRow label={row.label} amount={row.amount} minus={"minus" in row} />}</For>
      </Specimen>
      <Specimen name="ChoiceList/default">
        <ChoiceList rows={CHOICE_ROWS} />
      </Specimen>
      <Specimen name="ChoiceList/struck">
        <ChoiceList rows={CHOICE_ROWS} struck />
      </Specimen>
      <Specimen name="VendorBadge/shown">
        <VendorBadge vendor={VENDOR} />
      </Specimen>
      <Specimen name="WriteRefused/shown">
        <WriteRefused message={REFUSAL} outcome="kit-write-refused" />
      </Specimen>
      <Specimen name="RefusalPanel/shown">
        <RefusalPanel message={REFUSAL} onDismiss={() => undefined} />
      </Specimen>
      <Specimen name="MenuGrid/by-class">
        <Grid look={{ columns: undefined, tile: "regular" }} />
      </Specimen>
      <Specimen name="MenuGrid/four-compact">
        <Grid look={{ columns: 4, tile: "compact" }} />
      </Specimen>
      <Specimen name="MenuGrid/two-large">
        <Grid look={{ columns: 2, tile: "large" }} />
      </Specimen>
      <Pads />
      <Specimen name="Nav/role-filtered">
        <NavOn items={NAV_ITEMS} />
      </Specimen>
      <Specimen name="Nav/long-vi">
        <NavOn items={NAV_ITEMS_LONG} />
      </Specimen>
    </main>
  );
}
