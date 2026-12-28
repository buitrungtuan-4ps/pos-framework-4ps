// One group of the Settings area (`SettingsArea.tsx`): each setting's title, key and help, its
// default, where its saved value comes from, what the store in context runs, and whether it is at
// its default. A setting a settings publish at the store would change says "changed, not applied",
// old → new, with a one-tap revert (ADR-0323 decision 5). For an owner or an admin a setting of one
// field has its editor here (`SettingEditor.tsx`), which saves without publishing; a list or a
// template, and every setting for any other role, links to Shared settings.

import { A } from "@solidjs/router";
import { For, Show } from "solid-js";

import type { SettingDefinition } from "../../api/schemas";
import { type ReviewNames, slotTitle } from "../../components/pending/SettingsReview";
import { Button, StatusBadge } from "../../components/ui";
import { t, tFromServer } from "../../i18n";
import { settingLabel, valueText } from "../../lib/settings-area";
import { editableInArea, startingValue } from "../../lib/settings-edit";
import type { AreaRead } from "../SettingsArea";
import type { AreaEdit } from "./edit";
import { FOCUS_RING, type GroupRow } from "./GroupList";
import { SettingEditor } from "./SettingEditor";

export function GroupDetail(props: {
  row: GroupRow;
  read: AreaRead;
  /** The area's editing, for an owner or an admin; `null` for a role that reads only. */
  edit: AreaEdit | null;
  names: ReviewNames;
  /** The way back to the list, on a page of its own; absent beside the list. */
  backHref: string | undefined;
  /** Where a list or a template is changed: Shared settings. */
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
      <Show when={props.edit === null}>
        <p class="max-w-measure text-sm text-ink-muted">{t("settings.area.readOnlyHere")}</p>
      </Show>
      <Show when={props.edit !== null && props.edit.place() === null}>
        <p class="max-w-measure text-sm text-ink-muted">{t("settings.chooseInBar")}</p>
      </Show>
      <ul class="flex flex-col gap-3">
        {/* By key: every read brings new objects, and a row drawn again would lose what is typed in it. */}
        <For each={props.row.matches.map((setting) => setting.setting_key)}>
          {(key) => (
            <Show when={props.row.matches.find((setting) => setting.setting_key === key)}>
              {(setting) => <SettingRow setting={setting()} read={props.read} edit={props.edit} names={props.names} editHref={props.editHref} />}
            </Show>
          )}
        </For>
      </ul>
    </section>
  );
}

function SettingRow(props: { setting: SettingDefinition; read: AreaRead; edit: AreaEdit | null; names: ReviewNames; editHref: string }) {
  const key = () => props.setting.setting_key;
  const help = () => tFromServer(`settings.item.${key()}.help`, "");
  const change = () => props.read.changes.get(key());
  const saved = () => props.read.saved.get(key());
  const pending = () => change() !== undefined || (props.read.pending?.has(key()) ?? false);
  const settable = () => {
    const at = props.edit?.place();
    return at !== null && at !== undefined && props.setting.scopes.includes(at.scope);
  };
  return (
    <li class="rounded-token border border-line bg-surface p-4" data-setting={key()}>
      <div class="flex flex-wrap items-start justify-between gap-2">
        <div>
          <p class="font-medium text-ink">{settingLabel(props.setting)}</p>
          <p class="font-mono text-xs text-ink-muted">{key()}</p>
        </div>
        <span class="flex flex-wrap gap-2">
          <Show when={props.read.nonDefault.has(key())}>
            <StatusBadge tone="neutral" label={t("settings.area.notDefault")} />
          </Show>
          <Show when={pending()}>
            <StatusBadge tone="active" label={t("settings.area.notApplied")} />
          </Show>
        </span>
      </div>
      <Show when={help()}>
        <p class="mt-2 max-w-measure text-sm text-ink-muted">{help()}</p>
      </Show>
      <p class="mt-2 text-sm text-ink">{t("settings.defaultIs", { value: valueText(props.setting.default) })}</p>
      <Show when={saved()?.scope ? saved() : undefined}>
        {(row) => (
          <p class="text-sm text-ink">
            {t("settings.area.saved", {
              slot: slotTitle({ scope: row().scope ?? "", scopeId: row().scope_id ?? "" }, props.names),
              value: valueText(row().value),
            })}
          </p>
        )}
      </Show>
      <Show
        when={change()}
        fallback={
          <Show when={props.read.runs.has(key())}>
            <p class="text-sm text-ink">{t("settings.area.runs", { value: valueText(props.read.runs.get(key()) ?? null) })}</p>
          </Show>
        }
      >
        {(changed) => (
          <div class="mt-1 flex flex-wrap items-center gap-2" data-setting-change>
            <p class="text-sm font-medium text-ink">
              {t("settings.area.change", { before: valueText(changed().before), after: valueText(changed().after) })}
            </p>
            <Show when={props.edit}>
              {(edit) => (
                <Button variant="secondary" size="sm" disabled={edit().busy()} data-revert onClick={() => edit().revert(changed())}>
                  {t("settings.area.revert")}
                </Button>
              )}
            </Show>
          </div>
        )}
      </Show>
      <Show
        when={props.edit !== null && settable() && editableInArea(props.setting) ? props.edit : null}
        fallback={
          <Show when={props.edit !== null && props.edit.place() !== null && !settable()} fallback={<EditLink href={props.editHref} />}>
            <p class="mt-2 text-sm text-ink-muted">{t("settings.notAtScope")}</p>
          </Show>
        }
      >
        {(edit) => (
          <SettingEditor
            setting={props.setting}
            start={startingValue(props.setting, edit().place() ?? { scope: "SETTING_SCOPE_TENANT", scopeId: "" }, props.read.written, saved())}
            target={edit().target()}
            place={`${edit().place()?.scope ?? ""}:${edit().place()?.scopeId ?? ""}`}
            busy={edit().busy()}
            save={(value, confirmed) => edit().save(props.setting, value, confirmed)}
          />
        )}
      </Show>
    </li>
  );
}

function EditLink(props: { href: string }) {
  return (
    <A href={props.href} class={`mt-2 inline-flex min-h-touch items-center text-accent underline ${FOCUS_RING}`}>
      {t("settings.area.edit")}
    </A>
  );
}
