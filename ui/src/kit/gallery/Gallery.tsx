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

import { ChoiceList } from "../../components/ChoiceList";
import { CodePad } from "../../components/CodePad";
import { Keypad } from "../../components/Keypad";
import { MenuGrid, MenuLookContext, type MenuLook } from "../../components/MenuGrid";
import { RefusalPanel } from "../../components/RefusalPanel";
import { VendorBadge } from "../../components/VendorBadge";
import { WriteRefused } from "../../components/WriteRefused";
import { CheckRow, PageHeader } from "../../components/ui";
import { ActionBar } from "../ActionBar";
import { AppFrame } from "../AppFrame";
import { Keypad as KitKeypad } from "../Keypad";
import { PinField } from "../PinField";
import { Screen } from "../Screen";
import { ScrollRegion } from "../ScrollRegion";
import { SegmentedControl } from "../SegmentedControl";
import { SplitPane } from "../SplitPane";
import { TenderKey } from "../TenderKey";
import { BILL_LINES, CHECK_ROWS, CHOICE_ROWS, CLASSES, DISHES, KEYPAD, PAD_LABEL, PIN_LABELS, REFUSAL, SEGMENTS, TENDERS, THEMES, VENDOR } from "./fixtures";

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

/** A manager's badge and PIN: empty, the badge bound to the pad, and both typed with the PIN bound. */
function PinFields(): JSX.Element {
  const [code, setCode] = createSignal("A01");
  const [pin, setPin] = createSignal("0512");
  const none = (): void => undefined;
  return (
    <>
      <Specimen name="PinField/empty">
        <PinField id="kit-pin-empty-code" kind="code" label={PIN_LABELS.code} value="" onInput={none} />
        <PinField id="kit-pin-empty-pin" class="mt-2" kind="pin" label={PIN_LABELS.pin} value="" onInput={none} />
      </Specimen>
      <Specimen name="PinField/code-bound">
        <PinField id="kit-pin-code" kind="code" label={PIN_LABELS.code} value={code()} onInput={setCode} bound />
      </Specimen>
      <Specimen name="PinField/pin-bound">
        <PinField id="kit-pin-pin" kind="pin" label={PIN_LABELS.pin} value={pin()} onInput={setPin} bound />
      </Specimen>
    </>
  );
}

/** A bill's lines, the one at `changed` marked as the line a tap last changed. */
function Lines(props: { changed?: number }): JSX.Element {
  return (
    <ul class="flex flex-col gap-2 p-2">
      <For each={BILL_LINES}>
        {(line, index) => (
          <li class="rounded-token border border-line bg-surface-raised px-3 py-2" data-changed={index() === props.changed ? "" : undefined}>
            {line}
          </li>
        )}
      </For>
    </ul>
  );
}

/** The acts that end the order screen, as its `ActionBar` holds them. */
function Acts(): JSX.Element {
  return (
    <ActionBar class="border-t border-line bg-canvas p-2">
      <div class="grid grid-cols-2 gap-2">
        <button type="button" class="min-h-touch rounded-token bg-primary px-3 font-semibold text-primary-ink">{DISHES[2]}</button>
        <button type="button" class="min-h-touch rounded-token border border-primary px-3 font-semibold text-ink">{DISHES[3]}</button>
      </div>
    </ActionBar>
  );
}

/**
 * The frame primitives (ADR-0321 decision 1), each in a box of fixed height standing for the
 * viewport, so a specimen shows what stays put while the rest scrolls.
 */
function Frames(): JSX.Element {
  return (
    <>
      <Specimen name="AppFrame/bounded">
        <div class="h-64 border border-line">
          <AppFrame status={<p class="border-b border-line bg-surface px-3 py-2 font-semibold">{DISHES[0]}</p>} banners={<p class="border-b border-line bg-surface-raised px-3 py-2 text-sm">{REFUSAL}</p>}>
            <ScrollRegion body>
              <Lines />
            </ScrollRegion>
          </AppFrame>
        </div>
      </Specimen>
      <Specimen name="Screen/header-body-actions">
        <div class="h-64 border border-line">
          <Screen header={<h3 class="px-3 py-2 font-semibold">{DISHES[1]}</h3>} actions={<Acts />}>
            <ScrollRegion body>
              <Lines />
            </ScrollRegion>
          </Screen>
        </div>
      </Specimen>
      <Specimen name="ScrollRegion/changed-in-view">
        <div class="flex h-48 flex-col border border-line">
          <ScrollRegion changed="last">
            <Lines changed={BILL_LINES.length - 1} />
          </ScrollRegion>
        </div>
      </Specimen>
      <Specimen name="ActionBar/two-acts">
        <Acts />
      </Specimen>
    </>
  );
}

/** The pay screen's presets: chosen, plain, disabled, and a key that opens a pad. */
function Tenders(): JSX.Element {
  const none = (): void => undefined;
  return (
    <>
      <Specimen name="TenderKey/cash">
        <div class="grid grid-cols-2 gap-2">
          <TenderKey label={TENDERS.exact} amount={TENDERS.due} selected onClick={none} />
          <TenderKey label={TENDERS.note} selected={false} onClick={none} />
          <TenderKey label={TENDERS.note} disabled onClick={none} />
          <TenderKey label={TENDERS.other} expanded={false} onClick={none} />
        </div>
      </Specimen>
      <Specimen name="TenderKey/tip">
        <div class="grid grid-cols-4 gap-2">
          <TenderKey label={TENDERS.none} selected={false} onClick={none} />
          <TenderKey label={TENDERS.tip} amount={TENDERS.tipAmount} selected onClick={none} />
        </div>
      </Specimen>
    </>
  );
}

/** Two modes with the second on, and three long ones with the first on. */
function Segments(): JSX.Element {
  const [two, setTwo] = createSignal<string>("rate");
  const [three, setThree] = createSignal<string>("amount");
  return (
    <>
      <Specimen name="SegmentedControl/two">
        <SegmentedControl label={SEGMENTS.label} segments={SEGMENTS.two} value={two()} onChange={setTwo} />
      </Specimen>
      <Specimen name="SegmentedControl/three-long">
        <SegmentedControl label={SEGMENTS.label} segments={SEGMENTS.three} value={three()} onChange={setThree} />
      </Specimen>
    </>
  );
}

/**
 * A pad bound to the field it types into, the field marked. Last on the page: drawn above the frame
 * specimens, it moved each of them by a fraction of a pixel and every one of their baselines repainted.
 */
function BoundPad(): JSX.Element {
  const [bound, setBound] = createSignal("600000");
  return (
    <Specimen name="Keypad/bound">
      <p id="kit-keypad-field-label" class="text-sm text-ink-muted">{KEYPAD.field}</p>
      <output id="kit-keypad-field" aria-labelledby="kit-keypad-field-label" class="block rounded-token border border-focus bg-surface px-2 text-2xl font-semibold tabular-nums" data-bound="">
        {bound()}
      </output>
      <KitKeypad value={bound()} onChange={setBound} words={KEYPAD} thousands target="kit-keypad-field" />
    </Specimen>
  );
}

/**
 * The pay screen's two panes over its action bar: side by side on a terminal; below it one column,
 * the blocks in the order they are numbered, so the end pane's first block reads second.
 */
function Panes(): JSX.Element {
  const block = "rounded-token border border-line bg-surface-raised px-3 py-2";
  return (
    <Specimen name="SplitPane/pay">
      <SplitPane
        start={
          <>
            <p class={`order-1 ${block} text-2xl font-semibold tabular-nums`}>{TENDERS.due}</p>
            <p class={`order-3 mt-2 ${block}`}>{DISHES[1]}</p>
          </>
        }
        end={
          <>
            <p class={`order-2 mt-2 terminal:mt-0 ${block}`}>{TENDERS.exact}</p>
            <p class={`order-4 mt-2 ${block}`}>{TENDERS.other}</p>
          </>
        }
      />
      <ActionBar class="mt-2 bg-canvas py-2">
        <button type="button" class="min-h-money w-full rounded-token bg-primary text-lg font-semibold text-primary-ink">{DISHES[2]}</button>
      </ActionBar>
    </Specimen>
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
      <PinFields />
      <Tenders />
      <Segments />
      <Frames />
      <BoundPad />
      <Panes />
    </main>
  );
}
