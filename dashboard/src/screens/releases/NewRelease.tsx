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
import { releaseNodes } from "../../lib/release-nodes";
import { Banner, Button, Card, ComboboxField, MultiComboboxField, TextField } from "../../components/ui";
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
    <div role="radiogroup" aria-label={props.label} class="flex flex-col gap-1">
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
  const [target, setTarget] = createSignal<Target>(
    props.initialGroup || props.groups.length > 0 ? "group" : "stores",
  );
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

  /** The moment as the cloud takes it, or the refusal key. */
  const moment = ():
    | { wallClockDate?: string; wallClockTime?: string; instantAtMs?: number }
    | MessageKey => {
    if (when() === "local") {
      return wallDate() ? { wallClockDate: wallDate(), wallClockTime: wallTime() } : "releases.dateRequired";
    }
    if (when() === "instant") {
      const instantMs = new Date(instantAt()).getTime();
      return instantAt() && !Number.isNaN(instantMs) ? { instantAtMs: instantMs } : "releases.instantInvalid";
    }
    // Now: the cloud applies a pair whose instant has come at its next pass.
    return { instantAtMs: Date.now() };
  };

  /** Writes the draft, and schedules it when `schedule` is set. */
  const submit = async (schedule: boolean) => {
    setRefusal("");
    const label = name().trim();
    const at = moment();
    const group = target() === "group" ? targetGroup() : "";
    const stores = target() === "stores" ? pickedStores() : [];
    const missing: MessageKey | null = !label
      ? "releases.nameRequired"
      : typeof at === "string"
        ? at
        : schedule && !group && stores.length === 0
          ? "releases.targetRequired"
          : null;
    if (missing) {
      setRefusal(t(missing));
      return;
    }
    setBusy(true);
    try {
      const carried = schedule
        ? await releaseNodes(
            { nodes: nodes(), menuId: menuId(), sourceStore: sourceStore() },
            props.tenant,
            props.capabilityKeys,
          )
        : null;
      if (carried && "refusal" in carried) {
        setRefusal(t(carried.refusal));
        return;
      }
      const created = await api.createRelease(props.tenant, label, {
        targetGroupId: group || undefined,
        ...(at as Exclude<typeof at, MessageKey>),
      });
      if (!carried) {
        toast.ok(t("releases.drafted", { name: created.name }));
        props.onDone(null);
        return;
      }
      const scheduled = await api.scheduleRelease(
        props.tenant,
        created.release_id,
        carried.nodes,
        stores.length > 0 ? stores : undefined,
      );
      toast.ok(
        t("releases.scheduled", {
          name: scheduled.release.name,
          pairs: String(scheduled.pairs.length),
        }),
      );
      props.onDone(scheduled);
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
        <TextField
          label={t("releases.name")}
          value={name()}
          onInput={setName}
          hint={t("releases.nameHint")}
        />
        <Choice label={t("releases.target")} choices={TARGETS} value={target()} onChange={setTarget} />
        <Show
          when={target() === "group"}
          fallback={
            <MultiComboboxField
              label={t("releases.stores")}
              values={pickedStores()}
              options={props.stores}
              onChange={setPickedStores}
              searchLabel={t("releases.searchStores")}
              emptyLabel={t("picker.noMatch")}
              removeLabel={t("picker.remove")}
              hint={t("releases.storesHint")}
            />
          }
        >
          <ComboboxField
            data-step="setTargetGroup"
            label={t("releases.targetGroup")}
            value={targetGroup()}
            options={props.groups}
            onChange={(group) => setTargetGroup(group)}
            placeholder={t("releases.pickAGroup")}
            searchLabel={t("releases.searchGroups")}
            emptyLabel={t("picker.noMatch")}
            hint={t("releases.targetGroupHint")}
          />
        </Show>
        <ContentFields
          nodes={nodes()}
          setNodes={setNodes}
          menuId={menuId()}
          setMenuId={setMenuId}
          sourceStore={sourceStore()}
          setSourceStore={setSourceStore}
          menus={props.menus}
          stores={props.stores}
        />
        <Choice label={t("releases.moment")} choices={WHENS} value={when()} onChange={setWhen} />
        <Show when={when() === "local"}>
          <TextField
            label={t("releases.wallDate")}
            value={wallDate()}
            onInput={setWallDate}
            type="date"
            hint={t("releases.wallDateHint")}
          />
          <TextField
            label={t("releases.wallTime")}
            value={wallTime()}
            onInput={setWallTime}
            type="time"
            hint={t("releases.wallTimeHint")}
          />
        </Show>
        <Show when={when() === "instant"}>
          <TextField
            label={t("releases.instant")}
            value={instantAt()}
            onInput={setInstantAt}
            type="datetime-local"
            hint={t("releases.instantHint")}
          />
        </Show>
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
