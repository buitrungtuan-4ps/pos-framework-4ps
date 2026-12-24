// A new release, in one panel (UX Phase 5, ux-hq #9): the one way to push configuration to many
// stores. Its target is a store group or a picked list of stores; its content is any of the
// thirteen nodes a release carries (`lib/release-nodes.ts`); its moment is now, each store's own
// clock, or one instant. **Hẹn giờ** writes the draft and schedules it in one go, and a refusal of
// the schedule leaves the draft in the list to fix. **Lưu bản nháp** keeps it to finish later.
//
// No customer or employee identifier passes through here: names of releases, groups and stores.

import { createSignal, For, Show } from "solid-js";

import { api } from "../../api/client";
import type { ReleaseReport } from "../../api/schemas";
import { t, type MessageKey } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { type ReleaseContent, releaseNodes } from "../../lib/release-nodes";
import {
  Banner,
  Button,
  Card,
  ComboboxField,
  MultiComboboxField,
  TextField,
} from "../../components/ui";
import { toast } from "../../components/Toast";
import { ContentFields } from "./ContentFields";

type Option = { value: string; label: string; keywords?: string[] };
type Target = "group" | "stores";
type When = "now" | "local" | "instant";

const TARGETS: readonly { key: Target; label: MessageKey }[] = [
  { key: "group", label: "releases.targetGroup" },
  { key: "stores", label: "releases.stores" },
];

const WHENS: readonly { key: When; label: MessageKey }[] = [
  { key: "now", label: "releases.whenNow" },
  { key: "local", label: "releases.whenLocal" },
  { key: "instant", label: "releases.whenInstant" },
];

/** A row of choices, one pressed. */
function Choice<K extends string>(props: {
  label: string;
  choices: readonly { key: K; label: MessageKey }[];
  value: K;
  onChange: (key: K) => void;
}) {
  return (
    <div
      role="radiogroup"
      aria-label={props.label}
      class="flex flex-col gap-1"
    >
      <span class="text-sm font-medium text-ink">{props.label}</span>
      <div class="flex flex-wrap gap-2">
        <For each={props.choices}>
          {(choice) => (
            <button
              type="button"
              role="radio"
              aria-checked={props.value === choice.key}
              class={`min-h-touch rounded-token border px-3 text-sm ${
                props.value === choice.key
                  ? "border-accent bg-accent text-on-accent"
                  : "border-line text-ink"
              }`}
              onClick={() => props.onChange(choice.key)}
            >
              {t(choice.label)}
            </button>
          )}
        </For>
      </div>
    </div>
  );
}

type Moment = {
  wallClockDate?: string;
  wallClockTime?: string;
  instantAtMs?: number;
};

/** The moment as the cloud takes it, or the refusal key. */
function momentOf(
  when: When,
  wallDate: string,
  wallTime: string,
  instantAt: string,
): Moment | MessageKey {
  if (when === "local") {
    return wallDate
      ? { wallClockDate: wallDate, wallClockTime: wallTime }
      : "releases.dateRequired";
  }
  if (when === "instant") {
    const instantMs = new Date(instantAt).getTime();
    return instantAt && !Number.isNaN(instantMs)
      ? { instantAtMs: instantMs }
      : "releases.instantInvalid";
  }
  // Now: the cloud applies a pair whose instant has come at its next pass.
  return { instantAtMs: Date.now() };
}

/**
 * Writes the draft and, when `schedule` is set, schedules it: the report, `null` for a draft only,
 * or the refusal key for what the form lacks. The copied values are read before anything is written.
 */
async function writeRelease(
  tenant: string,
  capabilityKeys: readonly string[],
  schedule: boolean,
  input: {
    name: string;
    group: string;
    stores: string[];
    content: ReleaseContent;
    moment: Moment | MessageKey;
  },
): Promise<{ report: ReleaseReport | null } | { refusal: MessageKey }> {
  const label = input.name.trim();
  const at = input.moment;
  if (!label) {
    return { refusal: "releases.nameRequired" };
  }
  if (typeof at === "string") {
    return { refusal: at };
  }
  if (schedule && !input.group && input.stores.length === 0) {
    return { refusal: "releases.targetRequired" };
  }
  const carried = schedule
    ? await releaseNodes(input.content, tenant, capabilityKeys)
    : null;
  if (carried && "refusal" in carried) {
    return carried;
  }
  const created = await api.createRelease(tenant, label, {
    targetGroupId: input.group || undefined,
    ...at,
  });
  if (!carried) {
    toast.ok(t("releases.drafted", { name: created.name }));
    return { report: null };
  }
  const scheduled = await api.scheduleRelease(
    tenant,
    created.release_id,
    carried.nodes,
    input.stores.length > 0 ? input.stores : undefined,
  );
  toast.ok(
    t("releases.scheduled", {
      name: scheduled.release.name,
      pairs: String(scheduled.pairs.length),
    }),
  );
  return { report: scheduled };
}

/** Where the release goes: a store group, or a picked list of stores. */
function TargetFields(props: {
  target: Target;
  setTarget: (target: Target) => void;
  group: string;
  setGroup: (group: string) => void;
  stores: string[];
  setStores: (stores: string[]) => void;
  groupOptions: readonly Option[];
  storeOptions: readonly Option[];
}) {
  return (
    <>
      <Choice
        label={t("releases.target")}
        choices={TARGETS}
        value={props.target}
        onChange={(next) => props.setTarget(next)}
      />
      <Show
        when={props.target === "group"}
        fallback={
          <MultiComboboxField
            label={t("releases.stores")}
            values={props.stores}
            options={props.storeOptions}
            onChange={(next) => props.setStores(next)}
            searchLabel={t("releases.searchStores")}
            emptyLabel={t("picker.noMatch")}
            removeLabel={t("picker.remove")}
            hint={t("releases.storesHint")}
          />
        }
      >
        <ComboboxField
          data-step="setGroup"
          label={t("releases.targetGroup")}
          value={props.group}
          options={props.groupOptions}
          onChange={(group) => props.setGroup(group)}
          placeholder={t("releases.pickAGroup")}
          searchLabel={t("releases.searchGroups")}
          emptyLabel={t("picker.noMatch")}
          hint={t("releases.targetGroupHint")}
        />
      </Show>
    </>
  );
}

/** When the release applies: as soon as it is scheduled, each store's own clock, or one moment. */
function MomentFields(props: {
  when: When;
  setWhen: (when: When) => void;
  wallDate: string;
  setWallDate: (value: string) => void;
  wallTime: string;
  setWallTime: (value: string) => void;
  instantAt: string;
  setInstantAt: (value: string) => void;
}) {
  return (
    <>
      <Choice
        label={t("releases.moment")}
        choices={WHENS}
        value={props.when}
        onChange={(next) => props.setWhen(next)}
      />
      <Show when={props.when === "local"}>
        <TextField
          label={t("releases.wallDate")}
          value={props.wallDate}
          onInput={(value) => props.setWallDate(value)}
          type="date"
          hint={t("releases.wallDateHint")}
        />
        <TextField
          label={t("releases.wallTime")}
          value={props.wallTime}
          onInput={(value) => props.setWallTime(value)}
          type="time"
          hint={t("releases.wallTimeHint")}
        />
      </Show>
      <Show when={props.when === "instant"}>
        <TextField
          label={t("releases.instant")}
          value={props.instantAt}
          onInput={(value) => props.setInstantAt(value)}
          type="datetime-local"
          hint={t("releases.instantHint")}
        />
      </Show>
    </>
  );
}

export function NewRelease(props: {
  tenant: string;
  groups: readonly Option[];
  stores: readonly Option[];
  menus: readonly Option[];
  capabilityKeys: readonly string[];
  /** A group the screen was opened for (`?group=`), and a node to pre-tick (`?node=`). */
  initialGroup: string;
  initialNode: string;
  onDone: (report: ReleaseReport | null) => void;
  onCancel: () => void;
}) {
  const [name, setName] = createSignal("");
  // A group first, whether or not the groups have arrived yet: a picker that appears once they do
  // must not be swapped for another under the operator's hand.
  const [target, setTarget] = createSignal<Target>("group");
  const [targetGroup, setTargetGroup] = createSignal(props.initialGroup);
  const [pickedStores, setPickedStores] = createSignal<string[]>([]);
  const [nodes, setNodes] = createSignal<string[]>(props.initialNode ? [props.initialNode] : []);
  const [menuId, setMenuId] = createSignal("");
  const [sourceStore, setSourceStore] = createSignal("");
  const [when, setWhen] = createSignal<When>("now");
  const [wallDate, setWallDate] = createSignal("");
  const [wallTime, setWallTime] = createSignal("04:00");
  const [instantAt, setInstantAt] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [refusal, setRefusal] = createSignal("");

  /** Writes the draft, and schedules it when `schedule` is set. */
  const submit = async (schedule: boolean) => {
    setRefusal("");
    setBusy(true);
    const content = { nodes: nodes(), menuId: menuId(), sourceStore: sourceStore() };
    const moment = momentOf(when(), wallDate(), wallTime(), instantAt());
    const group = target() === "group" ? targetGroup() : "";
    const stores = target() === "stores" ? pickedStores() : [];
    try {
      const done = await writeRelease(props.tenant, props.capabilityKeys, schedule, {
        name: name(), group, stores, content, moment,
      });
      if ("refusal" in done) {
        setRefusal(t(done.refusal));
      } else {
        props.onDone(done.report);
      }
    } catch (caught) {
      setRefusal(apiMessage(caught));
    } finally {
      setBusy(false);
    }
  };
  const scheduleNew = () => void submit(true);
  const saveDraft = () => void submit(false);

  return (
    <Card title={t("releases.draftTitle")}>
      <div class="flex flex-col gap-4">
        <TextField label={t("releases.name")} value={name()} onInput={setName} hint={t("releases.nameHint")} />
        <TargetFields
          target={target()} setTarget={setTarget} group={targetGroup()} setGroup={setTargetGroup}
          stores={pickedStores()} setStores={setPickedStores}
          groupOptions={props.groups} storeOptions={props.stores}
        />
        <ContentFields
          nodes={nodes()} setNodes={setNodes} menuId={menuId()} setMenuId={setMenuId}
          sourceStore={sourceStore()} setSourceStore={setSourceStore}
          menus={props.menus} stores={props.stores}
        />
        <MomentFields
          when={when()} setWhen={setWhen} wallDate={wallDate()} setWallDate={setWallDate}
          wallTime={wallTime()} setWallTime={setWallTime}
          instantAt={instantAt()} setInstantAt={setInstantAt}
        />
        <Show when={refusal()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
        <div class="flex flex-wrap gap-2">
          <Button data-step="scheduleNew" disabled={busy()} onClick={scheduleNew}>
            {t("releases.scheduleNow")}
          </Button>
          <Button variant="secondary" disabled={busy()} onClick={saveDraft}>
            {t("releases.saveDraft")}
          </Button>
          <Button variant="ghost" disabled={busy()} onClick={() => props.onCancel()}>
            {t("action.cancel")}
          </Button>
        </div>
      </div>
    </Card>
  );
}
