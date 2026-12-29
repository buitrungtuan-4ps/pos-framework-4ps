// A package's custom records (ADR-0194, ADR-0206): its object types, each one's records, and the form
// that enters or changes one.
//
// The edge re-checks every value against the running package and is the authority; this form only
// offers what the package declares. A personal value is entered here and never shown again: after a
// save the field is empty, the record says that a value is held, and showing it takes
// `data.personal.read`, one subject at a time, every read audited by the edge. A personal value is
// sent only with its consent ticked, and the consent's wording is the tenant's label for its purpose.
//
// A record's slip prints what the store's receipt template says (ADR-0207 decisions 4 and 5). Its
// personal value prints only where the template marks the slip as the person's copy, and the edge
// decides when: on the slip of the save just made, or for someone holding `data.personal.read`.

import { For, Show, createEffect, createSignal, on } from "solid-js";

import { ApiError, api } from "../api/client";
import type { CustomDataResponse, CustomField, ObjectType, ValueRequest } from "../api/schemas";
import { ConsentBoxes, FieldInput, refusalKey } from "../components/FieldInputs";
import { ReadFailed } from "../components/StoreData";
import { Button } from "../../../packages/ui-kit/src/Button";
import { t, type MessageKey } from "../i18n";
import { drafted, wire, type Drafted } from "../lib/custom-values";
import { printOutcomeKey } from "../lib/print";
import { RegionsContext, type Regions } from "../../../packages/package-renderer/src/regions";
import { packageLabel } from "../package/words";
import { NO_ACTS, PackageScreen } from "../package/screen";
import { KitFrame } from "../package/screen-frame";
import { customData } from "../state/custom-data";
import { can, holdsOwn } from "../state/permissions";
import { createPrint } from "../state/print-writes";
import { createScreenRead } from "../state/screen-read";

/** Prints a record's slip at this till's receipt printer, and says what came of the paper. */
function SlipButton(props: { customRecordId: string }) {
  const [error, setError] = createSignal<string | null>(null);
  const [outcome, setOutcome] = createSignal<string | null>(null);
  const print = createPrint(setError);
  const printSlip = () =>
    void print.run("data.custom_record.print", () => api.printRecordSlip(props.customRecordId), (answer) =>
      setOutcome(answer.slip_print),
    );
  return (
    <Show when={can("data.record.write")}>
      <Button class="mt-3" disabled={print.printing()} data-step="printSlip" onClick={() => printSlip()}>
        {t(print.printing() ? "common.sending" : "records.print_slip")}
      </Button>
      <Show when={outcome()}>
        {(printed) => (
          <p class="mt-1 text-sm text-ink-muted" role="status" data-outcome="record-slip">
            {t(printOutcomeKey(printed(), "records.slip_printed"))}
          </p>
        )}
      </Show>
      <Show when={error()}>
        {(message) => (
          <p class="mt-1 text-sm text-danger" role="alert" data-outcome="record-slip-refused">
            {message()}
          </p>
        )}
      </Show>
    </Show>
  );
}

type FormProps = {
  kind: ObjectType;
  record: CustomDataResponse | null;
  onSaved: (saved: CustomDataResponse) => void;
  /** A save the edge did not answer: the list is read again, to show whether it was made. */
  onUnanswered: () => void;
  onCancel: () => void;
};

/** The form's state and acts: what is typed, which fields changed, the consents ticked, and saving. */
function createRecordForm(props: FormProps) {
  const fields = () => props.kind.fields.filter((field) => field.deprecated !== true);
  const valueOf = (field: CustomField) =>
    field.personal === true ? "" : drafted(field, props.record?.values.find((value) => value.custom_field_id === field.custom_field_id));
  const [draft, setDraft] = createSignal<Readonly<Record<string, Drafted>>>(
    Object.fromEntries(fields().map((field) => [field.custom_field_id, valueOf(field)])),
  );
  const [changed, setChanged] = createSignal<ReadonlySet<string>>(new Set());
  const [consented, setConsented] = createSignal<ReadonlySet<string>>(new Set());
  const [shown, setShown] = createSignal<Readonly<Record<string, string>> | null>(null);
  const [error, setError] = createSignal<MessageKey | null>(null);
  const [saving, setSaving] = createSignal(false);

  const enter = (field: CustomField, value: Drafted) => {
    setDraft((held) => ({ ...held, [field.custom_field_id]: value }));
    setChanged((held) => new Set([...held, field.custom_field_id]));
  };
  const purposes = () => [
    ...new Set(
      fields()
        .filter((field) => field.personal === true && String(draft()[field.custom_field_id] ?? "").trim() !== "")
        .flatMap((field) => (field.consent_purpose_key === undefined ? [] : [field.consent_purpose_key])),
    ),
  ];
  const tick = (purpose: string, ticked: boolean) =>
    setConsented((held) => new Set(ticked ? [...held, purpose] : [...held].filter((key) => key !== purpose)));

  const showPersonal = async () => {
    const subjectId = props.record?.subject_id;
    if (subjectId !== undefined) {
      await api.subject(subjectId).then((subject) => setShown(subject.fields), (caught: unknown) => setError(refusalKey(caught)));
    }
  };

  const valuesToSend = (): ValueRequest[] | null => {
    const sent = fields().filter((field) => props.record === null || changed().has(field.custom_field_id));
    const values = sent.map((field) => wire(field, draft()[field.custom_field_id] ?? ""));
    return values.every((value) => value !== "invalid") ? (values as ValueRequest[]) : null;
  };

  const saveRecord = async () => {
    const values = valuesToSend();
    if (values === null) {
      setError("records.invalid_value");
      return;
    }
    setError(null);
    setSaving(true);
    const body = { object_type_id: props.kind.object_type_id, values, consented_purpose_keys: purposes() };
    const recordId = props.record?.custom_record_id;
    try {
      props.onSaved(await (recordId === undefined ? api.createCustomRecord(body) : api.changeCustomRecord(recordId, body)));
    } catch (caught) {
      setError(refusalKey(caught));
      if (!(caught instanceof ApiError)) props.onUnanswered();
    } finally {
      setSaving(false);
    }
  };

  return { fields, draft, enter, purposes, consented, tick, shown, showPersonal, error, saving, saveRecord };
}

/** The form that enters a new record of `kind`, or changes `record`. */
function RecordForm(props: FormProps) {
  const form = createRecordForm(props);
  const held = () => props.record?.subject_id !== undefined;
  return (
    <div class="mt-4 rounded-token border border-line bg-surface p-4" data-outcome="record-form">
      <For each={form.fields()}>
        {(field) => (
          <>
            <FieldInput field={field} value={form.draft()[field.custom_field_id] ?? ""} onInput={(value) => form.enter(field, value)} />
            <Show when={field.personal === true && held()}>
              <p class="mt-1 text-sm text-ink-muted" data-outcome="personal-held">
                {form.shown()?.[field.custom_field_id] ?? t("records.personal_held")}
              </p>
            </Show>
          </>
        )}
      </For>
      <Show when={held() && form.shown() === null && holdsOwn("data.personal.read")}>
        <Button class="mt-3" data-step="showPersonal" onClick={() => void form.showPersonal()}>
          {t("records.show_personal")}
        </Button>
      </Show>
      <Show when={props.record?.custom_record_id}>{(recordId) => <SlipButton customRecordId={recordId()} />}</Show>
      <ConsentBoxes purposes={form.purposes()} given={form.consented()} onTick={form.tick} />
      <Show when={form.error()}>
        {(key) => (
          <p class="mt-3 text-danger" role="alert" data-outcome="record-refused">
            {t(key())}
          </p>
        )}
      </Show>
      <div class="mt-4 grid grid-cols-2 gap-2">
        <Button
          kind="primary"
          disabled={form.saving() || form.purposes().some((purpose) => !form.consented().has(purpose))}
          data-step="saveRecord"
          onClick={() => void form.saveRecord()}
        >
          {t("records.save")}
        </Button>
        <Button onClick={() => props.onCancel()}>{t("common.cancel")}</Button>
      </div>
    </div>
  );
}

/** One record in a list: its non-personal values in the type's order, labelled from the grid. */
function summary(kind: ObjectType, record: CustomDataResponse): string {
  const entryLabel = (entryId: string) =>
    packageLabel((customData().lists ?? []).flatMap((list) => list.entries).find((entry) => entry.list_entry_id === entryId)?.label_key);
  const text = (field: CustomField): string => {
    const value = record.values.find((held) => held.custom_field_id === field.custom_field_id);
    if (value?.list_entry_id !== undefined) {
      return entryLabel(value.list_entry_id);
    }
    if (value?.boolean !== undefined) {
      return value.boolean ? packageLabel(field.label_key) : "";
    }
    return value === undefined ? "" : String(drafted(field, value));
  };
  return kind.fields
    .filter((field) => field.personal !== true)
    .map(text)
    .filter((shown) => shown !== "")
    .join(" · ");
}

/** The object types, one pressed. */
function KindTabs(props: { shown: ObjectType; onChoose: (objectTypeId: string) => void }) {
  return (
    <div class="flex flex-wrap gap-2" role="group" aria-label={t("nav.records")}>
      <For each={customData().object_types ?? []}>
        {(each) => (
          <button
            type="button"
            aria-pressed={each.object_type_id === props.shown.object_type_id}
            class="min-h-touch rounded-token border border-line px-3 aria-pressed:bg-primary aria-pressed:text-primary-ink"
            onClick={() => props.onChoose(each.object_type_id)}
          >
            {packageLabel(each.label_key)}
          </button>
        )}
      </For>
    </div>
  );
}

function RecordsBody() {
  const [kindId, setKindId] = createSignal<string | null>(null);
  const kind = () => {
    const kinds = customData().object_types ?? [];
    return kinds.find((held) => held.object_type_id === kindId()) ?? kinds[0];
  };
  const [records, setRecords] = createSignal<CustomDataResponse[] | null>(null);
  const [editing, setEditing] = createSignal<CustomDataResponse | "new" | null>(null);
  const [saved, setSaved] = createSignal<CustomDataResponse | null>(null);
  const read = createScreenRead(async () => {
    const shown = kind();
    return shown === undefined ? [] : (await api.customRecords(shown.object_type_id)).records;
  }, setRecords);
  // Another type's records are not this one's: the list is empty until its own read lands.
  createEffect(on(() => kind()?.object_type_id, () => (setRecords(null), setSaved(null), void read.run())));

  const newRecord = () => (setSaved(null), setEditing("new"));
  const chooseRecord = (record: CustomDataResponse) => (setSaved(null), setEditing(record));
  const onSaved = (record: CustomDataResponse) => {
    setRecords((held) => [record, ...(held ?? []).filter((other) => other.custom_record_id !== record.custom_record_id)]);
    setEditing(null);
    setSaved(record);
  };

  return (
    <Show when={kind()} fallback={<p class="text-ink-muted">{t("records.none_declared")}</p>}>
      {(shown) => (
        <>
          <KindTabs shown={shown()} onChoose={(id) => (setKindId(id), setEditing(null))} />
          <Show when={can("data.record.write") && shown().deprecated !== true && editing() === null}>
            <Button kind="primary" class="mt-4 w-full" data-step="newRecord" onClick={() => newRecord()}>
              {t("records.new", { kind: packageLabel(shown().label_key) })}
            </Button>
          </Show>
          <Show when={saved()} keyed>
            {(record) => (
              <>
                <p class="mt-3 text-sm" role="status" data-outcome="record-saved">
                  {t("records.saved")}
                </p>
                <Show when={record.custom_record_id}>{(recordId) => <SlipButton customRecordId={recordId()} />}</Show>
              </>
            )}
          </Show>
          <Show when={editing()} keyed>
            {(form) => <RecordForm kind={shown()} record={form === "new" ? null : form} onSaved={onSaved} onUnanswered={() => void read.run()} onCancel={() => setEditing(null)} />}
          </Show>
          <ReadFailed read={read} />
          <ul class="mt-4 divide-y divide-line">
            <For each={records() ?? []}>
              {(record) => (
                <li>
                  <button type="button" class="min-h-touch w-full px-2 py-3 text-start" data-step="chooseRecord" onClick={() => chooseRecord(record)}>
                    {summary(shown(), record) || t("records.no_values")}
                  </button>
                </li>
              )}
            </For>
          </ul>
        </>
      )}
    </Show>
  );
}

export function Records() {
  // The region the default package's `records` screen arranges (`../package/regions.tsx`).
  const regions: Regions = { records_body: () => <RecordsBody /> };
  // On the kit's frame (`../package/screen-frame.tsx`): the title pinned, the records scrolling under it.
  return (
    <KitFrame.Provider value={true}>
      <RegionsContext.Provider value={regions}>
        <PackageScreen screenId="records" host={NO_ACTS} />
      </RegionsContext.Provider>
    </KitFrame.Provider>
  );
}
