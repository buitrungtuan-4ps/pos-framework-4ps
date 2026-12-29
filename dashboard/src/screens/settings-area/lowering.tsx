// Lowering a number that deletes something for good (ADR-0374 decision 3): how long a store keeps its
// events. The catalogue marks such a setting `confirm.lowered`. While a number is typed the cloud counts
// the stores that would then keep less than they do now; the count is said in words with the notice to
// confirm, and Save waits for both. A number that lowers nothing asks nothing.

import { createEffect, createMemo, createSignal, on, Show } from "solid-js";

import { requestJson } from "../../api/client";
import type { SettingDefinition, SettingLowering } from "../../api/schemas";
import { createTick } from "../../components/SettingConfirmation";
import { Banner, CheckboxField } from "../../components/ui";
import { t, tFromServer } from "../../i18n";
import { LOADING, type Panel, panelOf } from "../../lib/panel";
import { tenantId } from "../../state/session";

/** How many stores writing `value` at `place` (`scope:id`) would lower the setting at. */
function countLowered(setting: SettingDefinition, place: string, value: number): Promise<number> {
  const at = place.indexOf(":");
  const query = new URLSearchParams({
    tenant_id: tenantId(),
    setting_key: setting.setting_key,
    scope: place.slice(0, at),
    scope_id: place.slice(at + 1),
    value: String(value),
  });
  return requestJson<SettingLowering>("GET", `/admin/settings/lowering?${query.toString()}`).then((read) => read.stores);
}

export type Lowering = {
  /** The count for the number typed, or `null` while nothing that could lower is typed. */
  readonly read: () => Panel<number> | null;
  readonly ticked: () => boolean;
  readonly setTicked: (ticked: boolean) => void;
  /** Whether Save waits: the count is not known, or the notice is not ticked. */
  readonly waits: () => boolean;
  /** What the write carries: the confirmation, for a lowering somebody ticked. */
  readonly confirmed: () => readonly [] | readonly [true];
};

/** The lowering of `setting` at `place` that typing `typed` would be; `typed` is `null` while nothing is changed. */
export function createLowering(setting: () => SettingDefinition, place: () => string, typed: () => number | null): Lowering {
  const [read, setRead] = createSignal<Panel<number> | null>(null);
  const [ticked, setTicked] = createTick(typed);
  const asked = createMemo(() => {
    const value = typed();
    return setting().confirm?.lowered === true && value !== null ? `${place()} ${value}` : null;
  });
  createEffect(
    on(asked, (now) => {
      setRead(null);
      const value = typed();
      if (now === null || value === null) return;
      setRead(LOADING);
      // Once typing pauses; an answer for an earlier number is dropped.
      setTimeout(() => {
        if (asked() !== now) return;
        void panelOf(countLowered(setting(), place(), value), (panel) => asked() === now && setRead(panel));
      }, 300);
    }),
  );
  const stores = () => {
    const panel = read();
    return panel?.state === "ready" ? panel.value : null;
  };
  return {
    read,
    ticked,
    setTicked,
    waits: () => asked() !== null && (stores() === null || (stores() !== 0 && !ticked())),
    confirmed: () => (ticked() && (stores() ?? 0) > 0 ? [true] : []),
  };
}

/** What the number typed would do, in words, and the notice to tick when it lowers it anywhere. */
export function LoweringNotice(props: { setting: SettingDefinition; lowering: Lowering; disabled: boolean }) {
  const panel = () => props.lowering.read();
  const stores = () => {
    const now = panel();
    return now?.state === "ready" ? now.value : null;
  };
  const failure = () => {
    const now = panel();
    return now?.state === "failed" ? now.message : "";
  };
  const notice = () => props.setting.confirm?.notice ?? "";
  return (
    <>
      <p role="status" class="text-sm text-ink" data-lowering>
        <Show when={panel()?.state === "loading"}>{t("settings.lowering.counting")}</Show>
        <Show when={stores() !== null}>{t("settings.lowering.stores", { count: stores() ?? 0 })}</Show>
      </p>
      <Show when={failure()}>{(reason) => <Banner tone="danger" message={reason()} />}</Show>
      <Show when={(stores() ?? 0) > 0}>
        <CheckboxField
          label={tFromServer(notice(), notice())}
          checked={props.lowering.ticked()}
          onChange={(on) => props.lowering.setTicked(on)}
          disabled={props.disabled}
          hint={t("settings.lowering.recorded")}
        />
      </Show>
    </>
  );
}
