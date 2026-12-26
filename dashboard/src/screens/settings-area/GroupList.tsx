// The Settings area's list of groups: each a link to its page, with its counts said in words, so a
// count is never carried by colour alone (`SettingsArea.tsx`).

import { A } from "@solidjs/router";
import { For, Show } from "solid-js";

import type { SettingDefinition } from "../../api/schemas";
import { StatusBadge } from "../../components/ui";
import { t } from "../../i18n";
import type { GroupCounts, SettingGroup } from "../../lib/settings-area";

/** One group as the list draws it, with the settings the search finds in it. */
export type GroupRow = {
  readonly group: SettingGroup;
  readonly label: string;
  readonly counts: GroupCounts;
  readonly matches: readonly SettingDefinition[];
};

/** The focus token's ring, on the kit's links. */
export const FOCUS_RING = "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus";

/** A group's link in a list: the register's groups and the node groups draw alike. */
export const GROUP_LINK = `flex min-h-touch flex-col gap-1 px-4 py-3 text-ink transition-colors hover:bg-surface-raised aria-[current=page]:bg-surface-raised ${FOCUS_RING}`;

export function GroupList(props: {
  rows: readonly GroupRow[];
  current: string | undefined;
  searching: boolean;
  hrefOf: (prefix: string) => string;
}) {
  return (
    <nav aria-label={t("settings.area.groups")}>
      <ul class="flex flex-col divide-y divide-line rounded-token border border-line bg-surface" data-settings-groups>
        <For each={props.rows}>
          {(row) => (
            <li>
              <A
                href={props.hrefOf(row.group.prefix)}
                data-settings-group={row.group.prefix}
                aria-current={props.current === row.group.prefix ? "page" : undefined}
                class={GROUP_LINK}
              >
                <span class="font-medium">{row.label}</span>
                <span class="flex flex-wrap gap-2 text-sm text-ink-muted">
                  <Show
                    when={props.searching}
                    fallback={<span>{t("settings.area.settingCount", { count: row.group.settings.length })}</span>}
                  >
                    <span>{t("settings.area.matches", { count: row.matches.length })}</span>
                  </Show>
                  <Show when={row.counts.nonDefault > 0}>
                    <StatusBadge tone="neutral" label={t("settings.area.nonDefault", { count: row.counts.nonDefault })} />
                  </Show>
                  <Show when={(row.counts.pending ?? 0) > 0}>
                    <StatusBadge tone="active" label={t("settings.area.pending", { count: row.counts.pending ?? 0 })} />
                  </Show>
                </span>
              </A>
            </li>
          )}
        </For>
      </ul>
    </nav>
  );
}
