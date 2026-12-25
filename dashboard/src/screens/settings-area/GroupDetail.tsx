// One group of the Settings area, read-only (`SettingsArea.tsx`): each setting's title, key and help,
// what the store in context runs, whether it is at its default and whether a settings publish there
// would change it, and a link to where it is changed today. Saving as authored is step 4.2.

import { A } from "@solidjs/router";
import { For, Show } from "solid-js";

import type { EffectiveSetting, SettingDefinition } from "../../api/schemas";
import { StatusBadge } from "../../components/ui";
import { t, tFromServer } from "../../i18n";
import { formatCount } from "../../lib/format";
import { settingLabel } from "../../lib/settings-area";
import { FOCUS_RING, type GroupRow } from "./GroupList";

type Value = EffectiveSetting["value"];

/** A value in words: a token by its label, a switch as on or off, a number as a count. */
export function valueText(value: Value): string {
  if (typeof value === "boolean") {
    return value ? t("settings.on") : t("settings.off");
  }
  if (typeof value === "number") {
    return formatCount(value);
  }
  if (typeof value === "string") {
    return tFromServer(`settings.value.${value}`, value);
  }
  return value === null ? t("settings.notSet") : t("settings.area.structured");
}

export function GroupDetail(props: {
  row: GroupRow;
  runs: ReadonlyMap<string, Value>;
  nonDefault: ReadonlySet<string>;
  pending: ReadonlySet<string> | null;
  /** The way back to the list, on a page of its own; absent beside the list. */
  backHref: string | undefined;
  /** Where the register's settings are changed today: Shared settings. */
  editHref: string;
}) {
  return (
    <section aria-labelledby="settings-area-group" class="flex flex-col gap-3" data-settings-detail={props.row.group.prefix}>
      <Show when={props.backHref}>
        {(href) => (
          <A href={href()} data-settings-back class={`inline-flex min-h-touch items-center self-start text-accent underline ${FOCUS_RING}`}>
            {t("settings.area.back")}
          </A>
        )}
      </Show>
      <h2 id="settings-area-group" class="text-lg font-semibold text-ink">
        {props.row.label}
      </h2>
      <ul class="flex flex-col gap-3">
        <For each={props.row.matches}>
          {(setting) => (
            <SettingRow
              setting={setting}
              runs={props.runs}
              nonDefault={props.nonDefault.has(setting.setting_key)}
              pending={props.pending?.has(setting.setting_key) ?? false}
              editHref={props.editHref}
            />
          )}
        </For>
      </ul>
    </section>
  );
}

function SettingRow(props: {
  setting: SettingDefinition;
  runs: ReadonlyMap<string, Value>;
  nonDefault: boolean;
  pending: boolean;
  editHref: string;
}) {
  const help = () => tFromServer(`settings.item.${props.setting.setting_key}.help`, "");
  const runs = () => props.runs.get(props.setting.setting_key);
  return (
    <li class="rounded-token border border-line bg-surface p-4" data-setting={props.setting.setting_key}>
      <div class="flex flex-wrap items-start justify-between gap-2">
        <div>
          <p class="font-medium text-ink">{settingLabel(props.setting)}</p>
          <p class="font-mono text-xs text-ink-muted">{props.setting.setting_key}</p>
        </div>
        <span class="flex flex-wrap gap-2">
          <Show when={props.nonDefault}>
            <StatusBadge tone="neutral" label={t("settings.area.notDefault")} />
          </Show>
          <Show when={props.pending}>
            <StatusBadge tone="active" label={t("settings.area.notApplied")} />
          </Show>
        </span>
      </div>
      <Show when={help()}>
        <p class="mt-2 max-w-measure text-sm text-ink-muted">{help()}</p>
      </Show>
      <p class="mt-2 text-sm text-ink">{t("settings.defaultIs", { value: valueText(props.setting.default) })}</p>
      <Show when={props.runs.has(props.setting.setting_key)}>
        <p class="text-sm text-ink">{t("settings.area.runs", { value: valueText(runs() ?? null) })}</p>
      </Show>
      <A href={props.editHref} class={`mt-2 inline-flex min-h-touch items-center text-accent underline ${FOCUS_RING}`}>
        {t("settings.area.edit")}
      </A>
    </li>
  );
}
