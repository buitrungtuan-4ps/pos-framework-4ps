// One setting's editor in the Settings area (`GroupDetail.tsx`, `lib/settings-edit.ts`): a switch,
// a select over a choice's values or a bounded whole number, and, once a value differs from the one
// shown, **Lưu**, which saves the value at the place the bar names without publishing it (ADR-0323 decisions 1 and 5). A value that needs a
// recorded confirmation is confirmed here, at the save (decision 4, ADR-0169).

import { createEffect, createSignal, Match, on, Show, Switch } from "solid-js";

import type { SettingDefinition } from "../../api/schemas";
import { Button, NumberField, SelectField, SwitchField } from "../../components/ui";
import { awaitingConfirmation, ConfirmNotice, confirmation, createTick } from "../../components/SettingConfirmation";
import { t } from "../../i18n";
import type { SettingValue } from "../../lib/pending-settings";
import { boundsOf, takesValue } from "../../lib/settings-edit";
import { sameValue, valueText } from "../../lib/settings-area";
import { useUnsaved } from "../../lib/unsaved";
import { createLowering, LoweringNotice } from "./lowering";

export function SettingEditor(props: {
  setting: SettingDefinition;
  /** The value the editor starts from (`startingValue`). */
  start: SettingValue;
  /** Where the value is saved, in words: "every store", a brand, a store. */
  target: string;
  /** The same place, by id: a value typed for one place is never aimed at another (ADR-0323 decision 6). */
  place: string;
  busy: boolean;
  /** Whether the value was saved: a refused one stays as typed. */
  save: (value: SettingValue, confirmed: readonly [] | readonly [true]) => Promise<boolean>;
}) {
  const [draft, setDraft] = createSignal<SettingValue | undefined>(undefined);
  createEffect(on(() => props.place, () => setDraft(undefined), { defer: true }));
  const [ticked, setTicked] = createTick(draft);
  const shown = () => (draft() === undefined ? props.start : draft());
  const changed = () => draft() !== undefined && takesValue(props.setting, draft()) && !sameValue(draft(), props.start);
  useUnsaved(changed);
  const typedNumber = () => (changed() && typeof draft() === "number" ? (draft() as number) : null);
  const lowering = createLowering(() => props.setting, () => props.place, typedNumber);
  const waits = () => awaitingConfirmation(props.setting, draft() ?? undefined, ticked()) || lowering.waits();
  const setSettingValue = (value: SettingValue) => setDraft(() => value);
  const saveSetting = async () => {
    const value = draft();
    if (value === undefined || !changed() || waits()) {
      return;
    }
    if (await props.save(value, lowering.read() ? lowering.confirmed() : confirmation(props.setting, value, ticked()))) {
      setDraft(undefined);
    }
  };
  const label = () => t("settings.valueFor", { target: props.target });
  const bounds = () => boundsOf(props.setting);
  return (
    <div class="mt-3 flex max-w-md flex-col gap-2 border-t border-line pt-3">
      <Switch>
        <Match when={props.setting.kind === "SETTING_KIND_BOOL"}>
          <SwitchField
            label={label()}
            checked={shown() === true}
            onChange={setSettingValue}
            onLabel={t("settings.on")}
            offLabel={t("settings.off")}
            disabled={props.busy}
          />
        </Match>
        <Match when={props.setting.kind === "SETTING_KIND_CHOICE"}>
          <SelectField
            label={label()}
            value={typeof shown() === "string" ? (shown() as string) : ""}
            options={(props.setting.values ?? []).map((value) => ({ value, label: valueText(value) }))}
            onChange={setSettingValue}
            disabled={props.busy}
          />
        </Match>
        <Match when={props.setting.kind === "SETTING_KIND_INT"}>
          <NumberField
            data-step="setSettingValue"
            label={label()}
            value={typeof shown() === "number" ? (shown() as number) : null}
            onChange={setSettingValue}
            min={bounds()?.min}
            max={bounds()?.max}
            step={1}
            disabled={props.busy}
            hint={bounds() ? t("settings.range", { min: valueText(bounds()?.min ?? 0), max: valueText(bounds()?.max ?? 0) }) : undefined}
          />
        </Match>
      </Switch>
      <ConfirmNotice
        setting={props.setting}
        picked={draft() ?? undefined}
        changed={changed()}
        ticked={ticked()}
        onTick={setTicked}
        covers={props.target}
        disabled={props.busy}
      />
      <Show when={props.setting.confirm?.lowered}>
        <LoweringNotice setting={props.setting} lowering={lowering} disabled={props.busy} />
      </Show>
      <Show when={draft() !== undefined && draft() !== null && !takesValue(props.setting, draft())}>
        <p class="text-sm text-danger">{t("settings.refused.value")}</p>
      </Show>
      {/* Lưu appears once a value differs from the one shown, so the row being changed is the one that offers it. */}
      <Show when={changed()}>
        <div>
          <Button
            data-step="saveSetting"
            disabled={props.busy || waits()}
            onClick={() => void saveSetting()}
          >
            {t("settings.area.save")}
          </Button>
        </div>
      </Show>
    </div>
  );
}
