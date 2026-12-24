// The option-group editor (ADR-0291): one drawer body for a new group and a stored one.
//
// A group is its rule (how many a guest must and may pick, how the choices add up, whether each is a
// half, whether it is a kitchen note), its options and the items it is attached to. Everything that
// varies per option or per item lives on the link, which is what this form edits:
//
// - **Options** are rows the operator drags into display order. Each has a price mode — the item's
//   own price, a fixed price, the item's price plus an amount or a percentage, or free — and the
//   price it comes to on the preview channel, so "Large = item + 15 %" reads as the number the till
//   will charge. Each may be preselected and may be taken more than once.
// - **Items** each keep the group's rule or set their own minimum and maximum ("required on the
//   pizza, optional on the pasta"), and may price or preselect any option differently.
//
// A price that takes money off (item + a negative amount or percent) needs its own permission
// (ADR-0301). Without it a stored one is shown read-only, and one typed anew says why Save will stop.
//
// The form holds a draft (`lib/option-groups.ts`); the screen saves it. Nothing here writes.

import { createMemo, createSignal, For, Show } from "solid-js";

import {
  Button,
  CheckboxField,
  ComboboxField,
  MoneyField,
  NumberField,
  SelectField,
  TextField,
} from "../../components/ui";
import { ReorderList } from "../../components/kit";
import { type DraftsQuoteView, type OptionPreviewView, refusalReasonWords } from "../../api/quote";
import { t, tFromServer } from "../../i18n";
import { formatMinor } from "../../lib/format";
import { exponentFor, formatAmount, parseAmount } from "../../state/money";
import {
  type AssignmentDraft,
  bpsFromPercent,
  overrideOf,
  replaceRow,
  withOverride,
  GROUP_PRICING_MODE_LABEL,
  GROUP_PRICING_MODES,
  type GroupDraft,
  type GroupPricingMode,
  MAX_OPTION_QUANTITY,
  moveRow,
  NEGATIVE_OPTION_PRICE_PERMISSION,
  newAssignment,
  newOption,
  OPTION_PRICE_MODE_LABEL,
  OPTION_PRICE_MODES,
  type OptionDraft,
  type OptionPriceMode,
  type OverrideDraft,
  percentFromBps,
  priceFigure,
  type PricingDraft,
  signedAmount,
  storedNegative,
  takesMoneyOff,
} from "../../lib/option-groups";

/** An item as the editor names it. */
export interface EditorItem {
  readonly menuItemId: string;
  readonly name: string;
  readonly keywords: readonly string[];
}

/** The props the screen hands the editor. */
export interface OptionGroupEditorProps {
  readonly draft: GroupDraft;
  readonly onChange: (draft: GroupDraft) => void;
  readonly items: readonly EditorItem[];
  /** The currency typed amounts are in. */
  readonly currency: string;
  /**
   * What the draft comes to on each item it is attached to, priced by POS Cloud through `pos-core`
   * (`POST /admin/catalog/quote/drafts`); `null` while there is none to show.
   */
  readonly preview: DraftsQuoteView | null;
  /**
   * Whether the acting admin may set a price that takes money off (ADR-0301), and the group as
   * stored (`null` for a new one), which such a price is kept from.
   */
  readonly moneyOff: { readonly may: boolean; readonly stored: GroupDraft | null };
}

/** How a row's figure stands for an admin who may not take money off: as stored, typed anew, or free. */
interface MoneyOffGuard {
  /** A stored price that takes money off: shown, not edited. */
  readonly locked: boolean;
  /** A price that takes money off typed anew: Save will stop, and the field says why. */
  readonly refused: boolean;
}

const permissionLabel = () => tFromServer(`permission.${NEGATIVE_OPTION_PRICE_PERMISSION}`, NEGATIVE_OPTION_PRICE_PERMISSION);

/** The guard for `pricing` at a place `storedHere` says the stored group takes money off at. */
const guardFor = (may: boolean, storedHere: boolean, pricing: PricingDraft): MoneyOffGuard => ({
  locked: !may && storedHere,
  refused: !may && !storedHere && takesMoneyOff(pricing),
});

/** What one option comes to on one item, as POS Cloud priced it, or nothing before it has. */
function PriceResult(props: { quoted: OptionPreviewView | undefined; itemName: string }) {
  const money = (value: { currency_code: string; amount_minor: number } | undefined) =>
    value === undefined ? "—" : formatAmount(value);
  return (
    <span class="text-sm tabular-nums" data-preview="option-price">
      <Show when={props.quoted}>
        {(quoted) => (
          <Show
            when={refusalReasonWords(quoted().line.refusal_reason)}
            fallback={
              <Show
                when={quoted().price}
                fallback={<span class="text-ink-muted">{t("optionGroups.notSoldOnChannel")}</span>}
              >
                {/* An expression, not a string returned once: the callback runs once, and a new
                    quote must redraw the figures. */}
                {(price) => (
                  <>
                    {t("preview.onItem", {
                      price: `${price().amount_minor < 0 ? "−" : "+"} ${money({ ...price(), amount_minor: Math.abs(price().amount_minor) })}`,
                      line: money(quoted().line.unit_price),
                      item: props.itemName,
                    })}
                  </>
                )}
              </Show>
            }
          >
            {(why) => <span class="text-danger">{why()}</span>}
          </Show>
        )}
      </Show>
    </span>
  );
}

/**
 * A figure typed as text and emitted parsed. The text is the field's own while the operator types,
 * so a lone "-" on the way to "-5000" is not wiped by a redraw from the parsed `null`.
 */
function FigureText(props: {
  label: string;
  hint: string;
  initial: string;
  parse: (typed: string) => number | null;
  emit: (value: number | null) => void;
  "data-step"?: string;
}) {
  const [text, setText] = createSignal(props.initial);
  return (
    <TextField
      label={props.label}
      value={text()}
      hint={props.hint}
      data-step={props["data-step"]}
      onInput={(typed) => {
        setText(typed);
        props.emit(props.parse(typed));
      }}
    />
  );
}

/** The figure a price mode takes: a money amount (signed for item + amount) or a percentage. */
function PriceFigure(props: {
  pricing: PricingDraft;
  currency: string;
  setOptionAmount: (pricing: PricingDraft) => void;
  guard: MoneyOffGuard;
}) {
  const signedText = (amount: number | null) =>
    amount === null
      ? ""
      : `${amount < 0 ? "-" : ""}${formatMinor(Math.abs(amount), exponentFor(props.currency))}`;
  return (
    <Show
      when={!props.guard.locked}
      fallback={
        <p class="text-sm text-ink" data-locked="negative-price">
          {priceFigure(props.pricing.mode) === "percent"
            ? `${percentFromBps(props.pricing.bps ?? 0)} %`
            : `${signedText(props.pricing.amount)} ${props.currency}`}
          <span class="block text-ink-muted">{t("optionGroups.negativeLocked", { permission: permissionLabel() })}</span>
        </p>
      }
    >
      <Show when={props.pricing.mode === "OPTION_PRICE_MODE_FIXED"}>
        <MoneyField
          label={t("optionGroups.price")}
          value={props.pricing.amount}
          currencyCode={props.currency}
          onChange={(amount) => props.setOptionAmount({ ...props.pricing, amount })}
          data-step="setOptionAmount"
        />
      </Show>
      <Show when={props.pricing.mode === "OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT"}>
        <FigureText
          label={t("optionGroups.amount")}
          hint={t("optionGroups.amountHint", { currency: props.currency })}
          initial={signedText(props.pricing.amount)}
          parse={(typed) => signedAmount(typed, (text) => parseAmount(text, props.currency))}
          emit={(amount) => props.setOptionAmount({ ...props.pricing, amount })}
        />
      </Show>
      <Show when={priceFigure(props.pricing.mode) === "percent"}>
        <FigureText
          label={t("optionGroups.percent")}
          hint={t("optionGroups.percentHint")}
          initial={props.pricing.bps === null ? "" : percentFromBps(props.pricing.bps)}
          parse={bpsFromPercent}
          emit={(bps) => props.setOptionAmount({ ...props.pricing, bps })}
        />
      </Show>
      <Show when={props.guard.refused}>
        <p class="text-sm text-danger" role="alert" data-refused="negative-price">
          {t("optionGroups.negativeRefused", { permission: permissionLabel() })}
        </p>
      </Show>
    </Show>
  );
}

/** The five price modes as one row of buttons, so choosing a mode is one tap. */
function ModePicker(props: {
  mode: OptionPriceMode | null;
  label: string;
  /** Offered first on an override: keep the option's own pricing. */
  keepLabel?: string;
  /** A stored price that takes money off, for an admin who may not change it. */
  disabled?: boolean;
  setOptionMode: (mode: OptionPriceMode | null) => void;
}) {
  const choice = (selected: boolean) =>
    `rounded-token border px-2 py-1 text-sm ${
      selected ? "border-accent bg-accent text-primary-ink" : "border-line bg-surface-raised text-ink"
    }`;
  return (
    <div role="radiogroup" aria-label={props.label} class="flex flex-wrap gap-1">
      <Show when={props.keepLabel}>
        {(keep) => (
          <button
            type="button"
            role="radio"
            aria-checked={props.mode === null}
            disabled={props.disabled}
            class={choice(props.mode === null)}
            onClick={() => props.setOptionMode(null)}
          >
            {keep()}
          </button>
        )}
      </Show>
      <For each={OPTION_PRICE_MODES}>
        {(mode) => (
          <button
            type="button"
            role="radio"
            aria-checked={props.mode === mode}
            disabled={props.disabled}
            class={choice(props.mode === mode)}
            data-step="setOptionMode"
            data-step-value={mode}
            onClick={() => props.setOptionMode(mode)}
          >
            {t(OPTION_PRICE_MODE_LABEL[mode])}
          </button>
        )}
      </For>
    </div>
  );
}

/** "Required: pick 1 to 2" or "Optional: pick up to 3". */
const ruleText = (min: number | null, max: number | null) =>
  t((min ?? 0) >= 1 ? "optionGroups.ruleRequired" : "optionGroups.ruleOptional", {
    min: min ?? 0,
    max: max ?? 0,
  });

/** The group's own rule and flags. */
function GroupRuleFields(props: { draft: GroupDraft; set: (patch: Partial<GroupDraft>) => void }) {
  return (
    <>
      <TextField
        label={t("catalog.name")}
        value={props.draft.name}
        onInput={(name) => props.set({ name })}
        placeholder={t("catalog.groupNamePlaceholder")}
      />
      <div class="grid grid-cols-2 gap-4">
        <NumberField
          label={t("catalog.groupMin")}
          value={props.draft.minSelect}
          onChange={(minSelect) => props.set({ minSelect })}
          min={0}
        />
        <NumberField
          label={t("catalog.groupMax")}
          value={props.draft.maxSelect}
          onChange={(maxSelect) => props.set({ maxSelect })}
          min={0}
        />
      </div>
      <p class="text-sm text-ink-muted">{ruleText(props.draft.minSelect, props.draft.maxSelect)}</p>
      <SelectField
        label={t("optionGroups.pricingMode")}
        value={props.draft.pricingMode}
        options={GROUP_PRICING_MODES.map((mode) => ({ value: mode, label: t(GROUP_PRICING_MODE_LABEL[mode]) }))}
        onChange={(mode) => props.set({ pricingMode: mode as GroupPricingMode })}
        hint={t("optionGroups.pricingModeHint")}
      />
      <CheckboxField
        label={t("optionGroups.split")}
        hint={t("optionGroups.splitHint")}
        checked={props.draft.split}
        onChange={(split) => props.set({ split })}
      />
      <CheckboxField
        label={t("optionGroups.kitchenOnly")}
        hint={t("optionGroups.kitchenOnlyHint")}
        checked={props.draft.kitchenOnly}
        onChange={(kitchenOnly) => props.set({ kitchenOnly })}
      />
    </>
  );
}

/** One option row: its price mode, the figure it takes, what it comes to, preselection, quantity. */
function OptionRow(props: {
  option: OptionDraft;
  name: string;
  quoted: OptionPreviewView | undefined;
  quotedOn: string;
  currency: string;
  guard: MoneyOffGuard;
  update: (patch: Partial<OptionDraft>) => void;
  remove: () => void;
}) {
  return (
    <div class="flex flex-col gap-2 py-1" data-option-row={props.option.menuItemId}>
      <div class="flex flex-wrap items-center justify-between gap-2">
        <span class="font-medium text-ink">{props.name}</span>
        <PriceResult quoted={props.quoted} itemName={props.quotedOn} />
      </div>
      <ModePicker
        label={t("optionGroups.priceMode")}
        mode={props.option.mode}
        disabled={props.guard.locked}
        setOptionMode={(mode) =>
          props.update({ mode: mode ?? "OPTION_PRICE_MODE_INHERIT", amount: null, bps: null })
        }
      />
      <PriceFigure
        pricing={props.option}
        currency={props.currency}
        guard={props.guard}
        setOptionAmount={(pricing) => props.update({ amount: pricing.amount, bps: pricing.bps })}
      />
      <div class="flex flex-wrap items-end gap-4">
        <CheckboxField
          label={t("optionGroups.preselected")}
          checked={props.option.preselected}
          onChange={(preselected) => props.update({ preselected })}
        />
        <NumberField
          label={t("optionGroups.maxQuantity")}
          value={props.option.maxQuantity}
          onChange={(maxQuantity) => props.update({ maxQuantity: maxQuantity ?? 1 })}
          min={1}
          max={MAX_OPTION_QUANTITY}
        />
        <Button variant="danger-ghost" size="sm" onClick={() => props.remove()}>
          {t("optionGroups.remove")}
        </Button>
      </div>
    </div>
  );
}

/** One option's override on one item: its own price mode and preselection, or the option's. */
function OverrideRow(props: {
  option: OptionDraft;
  over: OverrideDraft;
  name: string;
  quoted: OptionPreviewView | undefined;
  itemName: string;
  currency: string;
  guard: MoneyOffGuard;
  update: (patch: Partial<OverrideDraft>) => void;
}) {
  return (
    <div class="flex flex-col gap-2 border-t border-line pt-2">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <span class="text-sm text-ink">{props.name}</span>
        <PriceResult quoted={props.quoted} itemName={props.itemName} />
      </div>
      <ModePicker
        label={t("optionGroups.priceMode")}
        mode={props.over.mode}
        keepLabel={t("optionGroups.keepOption")}
        disabled={props.guard.locked}
        setOptionMode={(mode) => props.update({ mode, amount: null, bps: null })}
      />
      <Show when={props.over.mode}>
        {(mode) => (
          <PriceFigure
            pricing={{ mode: mode(), amount: props.over.amount, bps: props.over.bps }}
            currency={props.currency}
            guard={props.guard}
            setOptionAmount={(pricing) => props.update({ amount: pricing.amount, bps: pricing.bps })}
          />
        )}
      </Show>
      <SelectField
        label={t("optionGroups.preselected")}
        value={props.over.preselected === null ? "" : String(props.over.preselected)}
        options={[
          { value: "", label: t("optionGroups.keepOption") },
          { value: "true", label: t("optionGroups.preselectedYes") },
          { value: "false", label: t("optionGroups.preselectedNo") },
        ]}
        onChange={(value) => props.update({ preselected: value === "" ? null : value === "true" })}
      />
    </div>
  );
}

/** One item the group is on: its own min and max, and its overrides of each option. */
function AssignmentRow(props: {
  assignment: AssignmentDraft;
  draft: GroupDraft;
  nameOf: (id: string) => string;
  quotedOption: (itemId: string, optionId: string) => OptionPreviewView | undefined;
  currency: string;
  guardOf: (optionId: string, pricing: PricingDraft | null) => MoneyOffGuard;
  update: (assignment: AssignmentDraft) => void;
  remove: () => void;
}) {
  const set = (patch: Partial<AssignmentDraft>) => props.update({ ...props.assignment, ...patch });
  return (
    <div class="flex flex-col gap-2 rounded-token border border-line p-2" data-assignment-row={props.assignment.menuItemId}>
      <div class="flex flex-wrap items-center justify-between gap-2">
        <span class="font-medium text-ink">{props.nameOf(props.assignment.menuItemId)}</span>
        <span class="text-sm text-ink-muted">
          {ruleText(
            props.assignment.minSelect ?? props.draft.minSelect,
            props.assignment.maxSelect ?? props.draft.maxSelect,
          )}
        </span>
      </div>
      <div class="grid grid-cols-2 gap-4">
        <NumberField
          label={t("optionGroups.itemMin")}
          value={props.assignment.minSelect}
          placeholder={String(props.draft.minSelect ?? 0)}
          hint={t("optionGroups.itemRuleHint")}
          onChange={(minSelect) => set({ minSelect })}
          min={0}
        />
        <NumberField
          label={t("optionGroups.itemMax")}
          value={props.assignment.maxSelect}
          placeholder={String(props.draft.maxSelect ?? 0)}
          onChange={(maxSelect) => set({ maxSelect })}
          min={0}
        />
      </div>
      <Show when={props.draft.options.length > 0}>
        <details>
          <summary class="cursor-pointer text-sm text-ink">{t("optionGroups.overrides")}</summary>
          <div class="mt-2 flex flex-col gap-3">
            <For each={props.draft.options}>
              {(option) => (
                <OverrideRow
                  option={option}
                  over={overrideOf(props.assignment, option.menuItemId)}
                  name={props.nameOf(option.menuItemId)}
                  quoted={props.quotedOption(props.assignment.menuItemId, option.menuItemId)}
                  itemName={props.nameOf(props.assignment.menuItemId)}
                  currency={props.currency}
                  guard={(() => {
                    const over = overrideOf(props.assignment, option.menuItemId);
                    return props.guardOf(
                      option.menuItemId,
                      over.mode === null ? null : { mode: over.mode, amount: over.amount, bps: over.bps },
                    );
                  })()}
                  update={(patch) => props.update(withOverride(props.assignment, option.menuItemId, patch))}
                />
              )}
            </For>
          </div>
        </details>
      </Show>
      <div>
        <Button variant="danger-ghost" size="sm" onClick={() => props.remove()}>
          {t("optionGroups.detach")}
        </Button>
      </div>
    </div>
  );
}

export function OptionGroupEditor(props: OptionGroupEditorProps) {
  const nameOf = createMemo(() => {
    const names = new Map(props.items.map((item) => [item.menuItemId, item.name]));
    return (id: string) => names.get(id) ?? id;
  });
  const pickable = (taken: readonly string[]) =>
    props.items
      .filter((item) => !taken.includes(item.menuItemId))
      .map((item) => ({ value: item.menuItemId, label: item.name, keywords: [...item.keywords] }));
  // Each option's price is shown on the first item the group is on; each item's own on its row.
  const quotedOption = (itemId: string, optionId: string) =>
    props.preview?.items
      .find((item) => item.menu_item_id === itemId)
      ?.options.find((option) => option.menu_item_id === optionId);
  const firstItem = () => props.draft.assignments[0]?.menuItemId ?? "";
  const set = (patch: Partial<GroupDraft>) => props.onChange({ ...props.draft, ...patch });
  const options = () => props.draft.options;
  const assignments = () => props.draft.assignments;
  const optionGuard = (option: OptionDraft) =>
    guardFor(props.moneyOff.may, storedNegative(props.moneyOff.stored, option.menuItemId), option);
  const overrideGuard = (assignmentId: string) => (optionId: string, pricing: PricingDraft | null) =>
    pricing === null
      ? { locked: false, refused: false }
      : guardFor(props.moneyOff.may, storedNegative(props.moneyOff.stored, optionId, assignmentId), pricing);

  return (
    <div class="flex flex-col gap-5">
      <GroupRuleFields draft={props.draft} set={set} />
      <section class="flex flex-col gap-2" aria-label={t("optionGroups.options")}>
        <h3 class="text-sm font-semibold text-ink">{t("optionGroups.options")}</h3>
        <p class="text-sm text-ink-muted">{t("optionGroups.optionsHint")}</p>
        {/* Rows are keyed by item id, not by the row object, so typing into a row (which makes a new
            object) does not remount it and take the operator's focus away. */}
        <ReorderList
          items={options().map((option) => option.menuItemId)}
          itemKey={(id) => id}
          onReorder={(from, to) => set({ options: moveRow(options(), from, to) })}
          upLabel={(id) => t("optionGroups.moveUp", { name: nameOf()(id) })}
          downLabel={(id) => t("optionGroups.moveDown", { name: nameOf()(id) })}
          renderItem={(id) => (
            <Show when={options().find((row) => row.menuItemId === id)}>
              {(option) => (
                <OptionRow
                  option={option()}
                  name={nameOf()(id)}
                  quoted={quotedOption(firstItem(), id)}
                  quotedOn={nameOf()(firstItem())}
                  currency={props.currency}
                  guard={optionGuard(option())}
                  update={(patch) => set({ options: replaceRow(options(), id, patch) })}
                  remove={() => set({ options: options().filter((row) => row.menuItemId !== id) })}
                />
              )}
            </Show>
          )}
        />
        <ComboboxField
          label={t("optionGroups.addOption")}
          value=""
          options={pickable(options().map((option) => option.menuItemId))}
          onChange={(id) => id && set({ options: [...options(), newOption(id)] })}
          placeholder={t("optionGroups.addOptionPlaceholder")}
          searchLabel={t("catalog.searchItems")}
          emptyLabel={t("picker.noMatch")}
        />
      </section>
      <section class="flex flex-col gap-2" aria-label={t("optionGroups.assignments")}>
        <h3 class="text-sm font-semibold text-ink">{t("optionGroups.assignments")}</h3>
        <p class="text-sm text-ink-muted">{t("optionGroups.assignmentsHint")}</p>
        <For each={assignments().map((assignment) => assignment.menuItemId)}>
          {(id) => (
            <Show when={assignments().find((row) => row.menuItemId === id)}>
              {(assignment) => (
                <AssignmentRow
                  assignment={assignment()}
                  draft={props.draft}
                  nameOf={nameOf()}
                  quotedOption={quotedOption}
                  currency={props.currency}
                  guardOf={overrideGuard(id)}
                  update={(next) => set({ assignments: replaceRow(assignments(), id, next) })}
                  remove={() => set({ assignments: assignments().filter((row) => row.menuItemId !== id) })}
                />
              )}
            </Show>
          )}
        </For>
        <ComboboxField
          label={t("optionGroups.attach")}
          value=""
          options={pickable(assignments().map((assignment) => assignment.menuItemId))}
          onChange={(id) => id && set({ assignments: [...assignments(), newAssignment(id)] })}
          placeholder={t("optionGroups.attachPlaceholder")}
          searchLabel={t("catalog.searchItems")}
          emptyLabel={t("picker.noMatch")}
        />
      </section>
    </div>
  );
}
