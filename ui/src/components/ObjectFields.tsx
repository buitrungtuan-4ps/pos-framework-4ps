// The custom fields a package adds to an existing object, typed at the till (ADR-0194, ADR-0206;
// phase 10 open item O7): an order's, a bill's, a table's or a shift's "Details". The package declares
// the fields; the edge re-checks every value and is the authority. A personal value is typed here, sent
// only with its consent ticked, and never shown again: the edge answers that one is held.

import { For, Show, batch, createEffect, createSignal, on } from "solid-js";

import { ApiError, api } from "../api/client";
import type { CustomDataResponse, CustomField } from "../api/schemas";
import { t, type MessageKey } from "../i18n";
import { drafted, wire, type Drafted } from "../lib/custom-values";
import { ConsentBoxes, FieldInput, refusalKey } from "./FieldInputs";
import { customData } from "../state/custom-data";
import { createScreenRead } from "../state/screen-read";
import { ReadFailed } from "./StoreData";

/** The fields the running package declares on `object`, not retired. */
export function fieldsOn(fields: readonly CustomField[], object: string): CustomField[] {
  return fields.filter((field) => field.object === object && field.deprecated !== true);
}

/** The consents the typed personal values need, each purpose once. */
export function purposesFor(fields: readonly CustomField[], draft: Readonly<Record<string, Drafted>>): string[] {
  const typed = fields.filter((field) => field.personal === true && String(draft[field.custom_field_id] ?? "").trim() !== "");
  return [...new Set(typed.flatMap((field) => (field.consent_purpose_key === undefined ? [] : [field.consent_purpose_key])))];
}

/** The object's Details, typed and saved: what the edge holds, the draft over it, and the save. */
function createDetails(props: { object: string; objectId: string | undefined }) {
  const fields = () => fieldsOn(customData().custom_fields ?? [], props.object);
  // `null` until the edge has said what it holds, so an empty field is never mistaken for one with
  // nothing in it.
  const [held, setHeld] = createSignal<CustomDataResponse["values"] | null>(null);
  const [draft, setDraft] = createSignal<Readonly<Record<string, Drafted>>>({});
  const [consented, setConsented] = createSignal<ReadonlySet<string>>(new Set());
  const [outcome, setOutcome] = createSignal<MessageKey | null>(null);
  const read = createScreenRead(
    () => api.objectCustomFields(props.object, props.objectId ?? ""),
    (answer) => setHeld(answer.values),
    // The edge knows no custom data on this object yet: nothing is held.
    { handled: (error) => error instanceof ApiError && error.reason === "UNKNOWN_OBJECT" && (setHeld([]), true) },
  );
  // Another object (the next bill of a split table) starts empty: nothing typed for the last one.
  createEffect(
    on([() => fields().length > 0, () => props.objectId], ([any, objectId]) => {
      batch(() => (setHeld(null), setDraft({}), setConsented(new Set<string>()), setOutcome(null)));
      if (any && objectId !== undefined) void read.run();
    }),
  );
  const valueOf = (field: CustomField) =>
    draft()[field.custom_field_id] ?? (field.personal === true ? "" : drafted(field, held()?.find((value) => value.custom_field_id === field.custom_field_id)));
  const purposes = () => purposesFor(fields(), draft());
  const save = async () => {
    const [objectId, sent] = [props.objectId, draft()];
    const values = fields().filter((field) => sent[field.custom_field_id] !== undefined).map((field) => wire(field, sent[field.custom_field_id] ?? ""));
    if (objectId === undefined || values.some((value) => value === "invalid")) return setOutcome("records.invalid_value");
    const body = { object: props.object, object_id: objectId, values: values.filter((value) => value !== "invalid"), consented_purpose_keys: purposes() };
    const settled = await api.setCustomFields(body).then((answer) => () => {
      setHeld(answer.values);
      // What was typed while the save was out is kept.
      setDraft((now) => Object.fromEntries(Object.entries(now).filter(([id, value]) => value !== sent[id])));
      setOutcome("details.saved");
    }, (caught: unknown) => () => void setOutcome(refusalKey(caught)));
    if (props.objectId === objectId) batch(settled);
  };
  const enter = (field: CustomField, value: Drafted) => setDraft((was) => ({ ...was, [field.custom_field_id]: value }));
  const tick = (purpose: string, ticked: boolean) => setConsented((was) => new Set(ticked ? [...was, purpose] : [...was].filter((key) => key !== purpose)));
  const ready = () => Object.keys(draft()).length > 0 && purposes().every((purpose) => consented().has(purpose));
  return { fields, held, read, valueOf, purposes, consented, tick, enter, outcome, ready, save };
}

/** The object's Details: its fields, typed and saved. Draws nothing where the package declares none. */
export function ObjectFields(props: { object: string; objectId: string | undefined }) {
  const form = createDetails(props);
  return (
    <Show when={form.fields().length > 0 && props.objectId}>
      <details class="mt-2 rounded-token border border-line px-3 py-2" data-outcome="object-fields">
        <summary class="min-h-touch content-center cursor-pointer font-semibold">{t("details.title")}</summary>
        <ReadFailed read={form.read} />
        <Show when={form.held() !== null}>
          <For each={form.fields()}>{(field) => <FieldInput field={field} value={form.valueOf(field)} onInput={(value) => form.enter(field, value)} />}</For>
          <ConsentBoxes purposes={form.purposes()} given={form.consented()} onTick={form.tick} />
          <Show when={form.outcome()}>{(key) => <p class="mt-2 text-sm" role="status" data-outcome="object-fields-outcome">{t(key())}</p>}</Show>
          <button type="button" class="mt-3 min-h-touch rounded-token bg-primary px-4 font-semibold text-primary-ink disabled:opacity-50" data-step="saveDetails"
            disabled={!form.ready()} onClick={() => void form.save()}>
            {t("records.save")}
          </button>
        </Show>
      </details>
    </Show>
  );
}
