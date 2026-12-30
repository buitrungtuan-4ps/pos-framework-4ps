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
import { ActionBar } from "../ActionBar";
import { AppFrame } from "../AppFrame";
import { BillBar } from "../BillBar";
import { Keypad as KitKeypad } from "../Keypad";
import { MenuTile } from "../MenuTile";
import { ListRow } from "../ListRow";
import { Money } from "../Money";
import { Notice } from "../Notice";
import { Stepper } from "../Stepper";
import { Board } from "../Board";
import { Button } from "../../../../packages/ui-kit/src/Button";
import { BASE } from "../../../../packages/package-renderer/src/base";
import { PackageTree, type Implementations } from "../../../../packages/package-renderer/src/render";
import { Nav, type NavItem } from "../Nav";
import { PinField } from "../PinField";
import { ReasonList } from "../ReasonList";
import { RowMenu } from "../RowMenu";
import { Region } from "../Region";
import { SheetPanel } from "../Sheet";
import { Screen } from "../Screen";
import { ScrollRegion } from "../ScrollRegion";
import { SegmentedControl } from "../SegmentedControl";
import { SplitPane } from "../SplitPane";
import { TenderKey } from "../TenderKey";
import { Ticket } from "../Ticket";
import {
  AMOUNTS,
  BILL_LINES,
  BILL_SUMMARY,
  BUTTON_LABELS,
  CHECK_ROWS,
  CHOICE_ROWS,
  CLASSES,
  DISHES,
  LONGEST_LABELS,
  KEYPAD,
  MENU_TILES,
  NAV_ITEMS,
  NAV_ITEMS_LONG,
  NAV_LABEL,
  NAV_SHOWN,
  PAD_LABEL,
  PIN_LABELS,
  REASONS,
  REFUSAL,
  ROW_MENU,
  REGION_TEXT,
  SEGMENTS,
  SHEET_TEXT,
  STEPPER,
  THEMES,
  TENDERS,
  TICKET,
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

/** A kitchen ticket in one state, its dishes at the kitchen's type. */
function KitchenTicket(props: { late?: boolean; disabled?: boolean }): JSX.Element {
  return (
    <Ticket
      late={props.late}
      disabled={props.disabled}
      onClick={() => undefined}
      heading={<span class="text-sm text-ink-muted">{TICKET.heading}</span>}
      age={
        <span
          class="text-lg font-semibold tabular-nums"
          classList={{ "text-ink-muted": props.late !== true, "text-danger": props.late === true }}
        >
          {props.late === true ? TICKET.lateAge : TICKET.age}
        </span>
      }
      foot={props.disabled === true ? undefined : <span class="mt-1 text-sm text-ink-muted">{TICKET.foot}</span>}
    >
      <ul class="flex w-full flex-col gap-1">
        <For each={TICKET.dishes}>{(dish) => <li class="text-xl font-semibold kds:text-kds">{dish}</li>}</For>
      </ul>
    </Ticket>
  );
}

function Kitchen(): JSX.Element {
  return (
    <>
      <Specimen name="Ticket/waiting">
        <KitchenTicket />
      </Specimen>
      <Specimen name="Ticket/late">
        <KitchenTicket late />
      </Specimen>
      <Specimen name="Ticket/disabled">
        <KitchenTicket disabled />
      </Specimen>
      <Specimen name="Board/four-columns">
        <Board columns={4}>
          <KitchenTicket />
          <KitchenTicket late />
          <KitchenTicket />
          <KitchenTicket />
          <KitchenTicket />
        </Board>
      </Specimen>
      {/* The kitchen's density set, as a device published as a kitchen display draws it: the
          `kds:` variant reads the class from any ancestor, so this box stands in for the root. */}
      <Specimen name="Board/kitchen-display">
        <div data-device-class="kitchen_display">
          <Board columns={4}>
            <KitchenTicket />
            <KitchenTicket late />
          </Board>
        </div>
      </Specimen>
      {/* The pass's card, on a kitchen display. */}
      <Specimen name="Ticket/with-act">
        <div data-device-class="kitchen_display">
          <Ticket
            heading={<span class="text-lg font-semibold">{TICKET.heading}</span>}
            foot={
              <button type="button" class="mt-2 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink">
                {TICKET.act}
              </button>
            }
          >
            <ul class="mt-1 flex w-full flex-col gap-1">
              <For each={TICKET.dishes}>{(dish) => <li class="kds:text-kds">{dish}</li>}</For>
            </ul>
          </Ticket>
        </div>
      </Specimen>
    </>
  );
}

/** The four kinds and two heights, and the states a press, a disabled act and an act out paint. */
function Buttons(): JSX.Element {
  const none = (): void => undefined;
  // The pressed paint, held on: in use it lasts as long as the finger does.
  const held = (row: HTMLElement) => queueMicrotask(() => row.querySelectorAll("button").forEach((button) => (button.dataset["pressed"] = "")));
  return (
    <>
      <Specimen name="Button/kinds">
        <div class="flex flex-wrap gap-2">
          <Button kind="primary" onClick={none}>{BUTTON_LABELS.primary}</Button>
          <Button onClick={none}>{BUTTON_LABELS.secondary}</Button>
          <Button kind="primary" height="money" onClick={none}>{BUTTON_LABELS.money}</Button>
        </div>
      </Specimen>
      <Specimen name="Button/danger">
        <div class="flex flex-wrap gap-2">
          <Button kind="danger" onClick={none}>{BUTTON_LABELS.danger}</Button>
          <Button kind="danger" disabled onClick={none}>{BUTTON_LABELS.danger}</Button>
        </div>
      </Specimen>
      <Specimen name="Button/quiet">
        <div class="flex flex-wrap gap-2">
          <Button kind="quiet" onClick={none}>{BUTTON_LABELS.quiet}</Button>
          <Button kind="quiet" disabled onClick={none}>{BUTTON_LABELS.quiet}</Button>
          <Button onClick={none}>{BUTTON_LABELS.secondary}</Button>
        </div>
      </Specimen>
      <Specimen name="Button/pressed">
        <div ref={held} class="flex flex-wrap gap-2">
          <Button kind="primary" onClick={none}>{BUTTON_LABELS.primary}</Button>
          <Button onClick={none}>{BUTTON_LABELS.secondary}</Button>
        </div>
      </Specimen>
      <Specimen name="Button/disabled-and-busy">
        <div class="flex flex-wrap gap-2">
          <Button kind="primary" disabled onClick={none}>{BUTTON_LABELS.primary}</Button>
          <Button busy onClick={none}>{BUTTON_LABELS.secondary}</Button>
        </div>
      </Specimen>
    </>
  );
}

/**
 * A sheet's and a dialog's panel: title, a body longer than the panel so it scrolls, footer. The
 * modal around it is the browser's and cannot be photographed in a page; replays open it for real.
 */
function Sheets(): JSX.Element {
  const none = (): void => undefined;
  // A function, not one element: a node drawn in two specimens would be moved into the second.
  const footer = () => (
    <div class="grid grid-cols-2 gap-2">
      <Button onClick={none}>{BUTTON_LABELS.secondary}</Button>
      <Button kind="primary" onClick={none}>{BUTTON_LABELS.primary}</Button>
    </div>
  );
  return (
    <>
      <Specimen name="Sheet/panel">
        <SheetPanel title={SHEET_TEXT.title} titleId="kit-sheet-title" placement="sheet" footer={footer()}>
          <For each={SHEET_TEXT.body}>{(line) => <p class="py-1">{line}</p>}</For>
        </SheetPanel>
      </Specimen>
      <Specimen name="Dialog/panel">
        <SheetPanel title={SHEET_TEXT.approval} titleId="kit-dialog-title" placement="dialog" footer={footer()}>
          <p class="py-1">{SHEET_TEXT.body[0]}</p>
        </SheetPanel>
      </Specimen>
    </>
  );
}

/** The store's reasons, ready to commit, and held while the act cannot be sent. */
function Reasons(): JSX.Element {
  const none = (): void => undefined;
  return (
    <>
      <Specimen name="ReasonList/ready">
        <ReasonList label={SHEET_TEXT.title} reasons={REASONS} onChange={none} />
      </Specimen>
      <Specimen name="ReasonList/held">
        <ReasonList label={SHEET_TEXT.title} reasons={REASONS} onChange={none} disabled />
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

/** The menu's tiles in the grid the screen draws them in, selling and then marking dishes out. */
function Tiles(): JSX.Element {
  return (
    <>
      <Specimen name="MenuTile/selling">
        <MenuGrid>
          <For each={MENU_TILES}>
            {(tile) => <MenuTile label={tile.label} detail={tile.detail} badge={"badge" in tile ? tile.badge : undefined} struck={"struck" in tile} onClick={() => undefined} />}
          </For>
        </MenuGrid>
      </Specimen>
      <Specimen name="MenuTile/marking">
        <MenuGrid>
          <For each={MENU_TILES}>
            {(tile) => <MenuTile label={tile.label} detail={tile.detail} struck={"struck" in tile} pressed={"struck" in tile} onClick={() => undefined} />}
          </For>
        </MenuGrid>
      </Specimen>
    </>
  );
}

/** A region that throws while it draws, in its error state. */
function FailedRegion(): JSX.Element {
  const fails = (): JSX.Element => {
    throw new Error("a specimen region that always fails");
  };
  return (
    <Specimen name="Region/error">
      <Region name="specimen" message={REGION_TEXT.message} retry={REGION_TEXT.retry}>
        {fails()}
      </Region>
    </Specimen>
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

/** The bill's parts, in the order the order screen's bill line adopted them: last on the page. */
function BillParts(): JSX.Element {
  return (
    <>
      <Specimen name="Money/styles">
        <For each={AMOUNTS.rows}>
          {(row) => (
            <p class="flex items-baseline justify-between">
              <span class="font-mono text-xs text-ink-muted">{row.amount.amount_minor}</span>
              <Money amount={row.amount} moneyStyle={AMOUNTS[row.style]} />
            </p>
          )}
        </For>
      </Specimen>
      <Specimen name="Stepper/one-and-many">
        <p class="flex flex-wrap gap-4">
          <Stepper value={STEPPER.one} decreaseLabel={STEPPER.remove} increaseLabel={STEPPER.more} onDecrease={() => undefined} onIncrease={() => undefined} />
          <Stepper value={STEPPER.many} decreaseLabel={STEPPER.fewer} increaseLabel={STEPPER.more} onDecrease={() => undefined} onIncrease={() => undefined} />
        </p>
      </Specimen>
      <Specimen name="ListRow/lines">
        <ul class="flex flex-col gap-2">
          <ListRow end={<Stepper value={STEPPER.one} decreaseLabel={STEPPER.remove} increaseLabel={STEPPER.more} onDecrease={() => undefined} onIncrease={() => undefined} />}>
            <span>{DISHES[0]}</span>
            <Money amount={AMOUNTS.rows[0].amount} moneyStyle={AMOUNTS.vn} />
          </ListRow>
          <ListRow changed end={<Stepper value={STEPPER.many} decreaseLabel={STEPPER.fewer} increaseLabel={STEPPER.more} onDecrease={() => undefined} onIncrease={() => undefined} />}>
            <span>{DISHES[1]}</span>
            <Money amount={AMOUNTS.rows[0].amount} moneyStyle={AMOUNTS.vn} />
          </ListRow>
          <ListRow>
            <span>{DISHES[2]}</span>
          </ListRow>
        </ul>
      </Specimen>
      <Specimen name="RowMenu/closed-and-open">
        <ul class="flex flex-col gap-2">
          <ListRow end={<RowMenu label={ROW_MENU.label} open={false} onOpenChange={() => undefined}>{null}</RowMenu>}>
            <span>{DISHES[0]}</span>
          </ListRow>
          <ListRow
            end={
              <RowMenu label={ROW_MENU.label} open onOpenChange={() => undefined}>
                <For each={ROW_MENU.acts}>{(act) => <Button onClick={() => undefined}>{act}</Button>}</For>
              </RowMenu>
            }
          >
            <span>{DISHES[1]}</span>
          </ListRow>
        </ul>
      </Specimen>
      <Specimen name="BillBar/closed">
        <div data-bill="bar" class="relative h-64 border border-line">
          <BillBar summary={BILL_SUMMARY} open={false} onOpenChange={() => undefined}>
            <Acts />
          </BillBar>
        </div>
      </Specimen>
      <Specimen name="BillBar/open">
        <div data-bill="bar" class="relative h-64 border border-line">
          <BillBar summary={BILL_SUMMARY} open onOpenChange={() => undefined}>
            <ScrollRegion>
              <Lines />
            </ScrollRegion>
            <Acts />
          </BillBar>
        </div>
      </Specimen>
    </>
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

/**
 * The order screen's two panes (ADR-0321 decisions 1 and 5): bounded to a box standing for the
 * screen, the bill's pane the width a package's `bill_width` gives and the menu taking the rest,
 * each scrolling on its own, the bill's acts pinned under its lines. Below a terminal, one column.
 */
function BoundedPanes(): JSX.Element {
  return (
    <Specimen name="SplitPane/bounded">
      <div class="h-64 overflow-y-auto border border-line">
        <SplitPane
          bounded
          startWidth="narrow"
          start={
            <>
              <ScrollRegion>
                <Lines />
              </ScrollRegion>
              <Acts />
            </>
          }
          end={
            <ul class="flex flex-col gap-2 p-2">
              <For each={[...DISHES, ...DISHES]}>{(dish) => <li class={TILE}>{dish}</li>}</For>
            </ul>
          }
        />
      </div>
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
      <Frames />
      <Buttons />
      <Sheets />
      <Specimen name="Nav/role-filtered">
        <NavOn items={NAV_ITEMS} />
      </Specimen>
      <Specimen name="Nav/long-vi">
        <NavOn items={NAV_ITEMS_LONG} />
      </Specimen>
      <Kitchen />
      <Reasons />
      <Tenders />
      <Segments />
      <BoundPad />
      <Tiles />
      <Panes />
      <FailedRegion />
      <BillParts />
      <BoundedPanes />
      <PackageButtons />
      {/* Last, so its height moves no other specimen by part of a pixel. */}
      <Specimen name="Notice/refused">
        <Notice message={REFUSAL} />
      </Specimen>
    </main>
  );
}

/**
 * A package's `action_button`, drawn by the renderer as the till draws it (ADR-0334): the longest
 * label of each catalogue, which wraps and is never cut, and a `variant` this release does not know,
 * which draws as `secondary`. The host offers every act and runs none.
 */
function PackageButtons(): JSX.Element {
  const button = (labelKey: string, variant: string) => ({
    component_id: "action_button",
    properties: { label_key: labelKey, variant, action: { action_id: "ui.screen.open", params: {} } },
  });
  const root = {
    component_id: "stack",
    properties: { direction: "horizontal" },
    children: [...LONGEST_LABELS.map((_, index) => button(`longest.${index}`, "primary")), button("unknown", "future_variant")],
  };
  // By the catalogue's place, not its key: two catalogues' longest strings can share a key.
  const texts = new Map(LONGEST_LABELS.map((label, index) => [`longest.${index}`, label.text]));
  return (
    <Specimen name="PackageButton/longest-labels">
      {PackageTree({
        root: root as never,
        host: { subject: () => ({}), offers: () => true, run: () => undefined },
        // The tree draws only the components that draw from the package alone.
        implementations: BASE as unknown as Implementations,
        words: { label: (key) => texts.get(key) ?? REGION_TEXT.retry, needsUpdate: () => "", failure: () => "" },
        fallback: null,
      })}
    </Specimen>
  );
}
