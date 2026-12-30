// The inputs of a package's custom fields (ADR-0194, ADR-0206), which the records screen and an object's
// own fields (`./ObjectFields.tsx`) share. Apart from the screen, so the till loads the screen only when
// it is opened.

import { For, Show, type JSX } from "solid-js";

import type { CustomField } from "../api/schemas";
import { t, type MessageKey } from "../i18n";
import type { Drafted } from "../lib/custom-values";
import { packageLabel } from "../package/words";
import { customData } from "../state/custom-data";
import { isRefusal } from "../state/money-act";

const INPUT = "mt-1 block min-h-touch w-full rounded-token border border-line bg-surface px-3";

/**
 * Why a save or a read was refused, as the operator reads it. No answer is not a refusal (nor is the
 * edge's own time limit, `isRefusal`): the edge may have saved it, so saying "could not be saved" had a reservation entered twice.
 */
export function refusalKey(caught: unknown): MessageKey {
  if (!isRefusal(caught)) {
    return "records.unconfirmed";
  }
  const reason = caught.reason;
  if (reason === "CUSTOM_ENTRY_REFUSED") {
    return "records.refused_entry";
  }
  return reason === "PERMISSION_DENIED" ? "records.refused_permission" : "records.save_failed";
}

/** The current entries of the list a `choice` field draws from. */
function entriesOf(field: CustomField) {
  const list = (customData().lists ?? []).find((held) => held.custom_list_id === field.custom_list_id);
  return (list?.entries ?? []).filter((entry) => entry.deprecated !== true);
}

type InputProps = { id: string; field: CustomField; value: Drafted; onInput: (value: Drafted) => void };

function ChoiceInput(props: InputProps) {
  return (
    <select id={props.id} class={INPUT} value={String(props.value)} onChange={(event) => props.onInput(event.currentTarget.value)}>
      <option value="">{t("records.none_chosen")}</option>
      <For each={entriesOf(props.field)}>
        {(entry) => <option value={entry.list_entry_id}>{packageLabel(entry.label_key)}</option>}
      </For>
    </select>
  );
}

function TypedInput(props: InputProps) {
  const date = () => props.field.field_type === "CUSTOM_FIELD_TYPE_DATE";
  return (
    <input
      id={props.id}
      type={date() ? "date" : "text"}
      inputMode={date() ? undefined : "decimal"}
      autocomplete="off"
      class={INPUT}
      value={String(props.value)}
      onInput={(event) => props.onInput(event.currentTarget.value)}
    />
  );
}

const INPUTS: Readonly<Record<string, (props: InputProps) => JSX.Element>> = {
  CUSTOM_FIELD_TYPE_BOOL: (props) => (
    <input
      id={props.id}
      type="checkbox"
      class="ms-3 h-6 w-6 align-middle"
      checked={props.value === true}
      onChange={(event) => props.onInput(event.currentTarget.checked)}
    />
  ),
  CUSTOM_FIELD_TYPE_CHOICE: ChoiceInput,
  CUSTOM_FIELD_TYPE_TEXT: (props) => (
    <textarea
      id={props.id}
      class="mt-1 block w-full rounded-token border border-line bg-surface p-3"
      maxLength={1024}
      autocomplete="off"
      value={String(props.value)}
      onInput={(event) => props.onInput(event.currentTarget.value)}
    />
  ),
};

/** One field's label and input, in the form its type takes. */
export function FieldInput(props: { field: CustomField; value: Drafted; onInput: (value: Drafted) => void }) {
  const id = () => `field-${props.field.custom_field_id}`;
  const Input = INPUTS[props.field.field_type] ?? TypedInput;
  return (
    <label class="mt-3 block text-sm" for={id()}>
      <span class="font-semibold">{packageLabel(props.field.label_key)}</span>
      <Show when={props.field.required === true}>
        <span class="text-ink-muted"> {t("records.required")}</span>
      </Show>
      <Input id={id()} field={props.field} value={props.value} onInput={props.onInput} />
    </label>
  );
}

/** The consents the personal values typed need, one box each, labelled with the tenant's purpose. */
export function ConsentBoxes(props: { purposes: string[]; given: ReadonlySet<string>; onTick: (purpose: string, ticked: boolean) => void }) {
  return (
    <For each={props.purposes}>
      {(purpose) => (
        <label class="mt-3 flex min-h-touch items-center gap-3 text-sm">
          <input
            type="checkbox"
            class="h-6 w-6"
            checked={props.given.has(purpose)}
            onChange={(event) => props.onTick(purpose, event.currentTarget.checked)}
          />
          <span>{t("records.consent", { purpose: packageLabel(purpose) })}</span>
        </label>
      )}
    </For>
  );
}
