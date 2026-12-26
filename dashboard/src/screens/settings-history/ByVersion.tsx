// The settings history by version (UI standard v2 step 4.4, ADR-0323 decision 5): the store's
// config versions, newest first, each opening onto the settings it changed there, who saved each
// one, and the audit log from that version on. `lib/settings-versions.ts` says how each is read.

import { A } from "@solidjs/router";
import { createSignal, For, Match, Show, Switch } from "solid-js";

import { api } from "../../api/client";
import type { ConfigVersion, SettingDefinition } from "../../api/schemas";
import { t } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { formatInstant } from "../../lib/format";
import { createAdminResource, failureOf } from "../../lib/resource";
import { RequireContext } from "../../lib/scoped";
import type { SettingChange } from "../../lib/settings-history";
import { type VersionChange, auditHref, auditWindow, authorOf, versionChanges } from "../../lib/settings-versions";
import { storeId, tenantId } from "../../state/session";
import { Banner, Button, Skeleton, StatusBadge } from "../../components/ui";
import { EmptyState } from "../../components/kit";
import { FOCUS_RING } from "../settings-area/GroupList";
import { titleOf, valueWords } from "./words";

/** What opening a version has read so far. */
type Opened =
  | { readonly state: "closed" }
  | { readonly state: "loading" }
  | { readonly state: "failed"; readonly message: string }
  | { readonly state: "loaded"; readonly changes: readonly VersionChange[] };

/** The store's versions and the register they are compared over. */
async function loadVersions(tenant: string, store: string) {
  if (!store) {
    return null;
  }
  const [versions, catalogue] = await Promise.all([api.configVersions(tenant, store), api.settingsCatalogue()]);
  return { versions, catalogue };
}

/** One setting the version changed, in words, with who most likely saved it. */
function ChangeLine(props: { change: VersionChange; author: SettingChange | undefined }) {
  return (
    <li class="text-sm" data-version-change={props.change.key}>
      {t("settingsHistory.versions.change", {
        setting: titleOf(props.change.key),
        before: valueWords(props.change.before),
        after: valueWords(props.change.after),
      })}
      <Show when={props.author}>
        {(author) => (
          <span class="block text-xs text-ink-muted">
            {t("settingsHistory.versions.savedBy", { who: author().actorEmail, when: formatInstant(author().atMs) })}
          </span>
        )}
      </Show>
    </li>
  );
}

function VersionRow(props: {
  version: ConfigVersion;
  previous: ConfigVersion | undefined;
  /** When the next version was made, or `undefined` for the newest. */
  nextAtMs: number | undefined;
  auditLink: string;
  catalogue: readonly SettingDefinition[];
  writes: readonly SettingChange[];
}) {
  const [opened, setOpened] = createSignal<Opened>({ state: "closed" });
  const open = async () => {
    if (opened().state !== "closed") {
      setOpened({ state: "closed" });
      return;
    }
    setOpened({ state: "loading" });
    try {
      const [after, before] = await Promise.all([
        api.configVersionEffective(tenantId(), storeId(), props.version.version_id),
        props.previous ? api.configVersionEffective(tenantId(), storeId(), props.previous.version_id) : null,
      ]);
      setOpened({ state: "loaded", changes: versionChanges(props.catalogue, before, after) });
    } catch (caught) {
      setOpened({ state: "failed", message: apiMessage(caught) });
    }
  };
  const loaded = () => {
    const now = opened();
    return now.state === "loaded" ? now.changes : null;
  };
  const failure = () => {
    const now = opened();
    return now.state === "failed" ? now.message : "";
  };
  return (
    <li class="rounded-token border border-line p-3" data-version-row={props.version.version_id}>
      <div class="flex flex-wrap items-center gap-2">
        <span class="text-sm font-medium text-ink">{formatInstant(props.version.at_ms)}</span>
        <Show when={props.version.current}>
          <StatusBadge tone="active" label={t("settingsHistory.versions.current")} />
        </Show>
      </div>
      <div class="mt-2 flex flex-wrap items-center gap-3">
        <Button variant="secondary" onClick={() => void open()} aria-expanded={opened().state !== "closed"}>
          {t("settingsHistory.versions.open")}
        </Button>
        <A href={props.auditLink} class={`text-sm text-accent underline ${FOCUS_RING}`} data-version-audit>
          {t("settingsHistory.inAudit")}
        </A>
      </div>
      <Switch>
        <Match when={opened().state === "loading"}>
          <Skeleton label={t("common.loading")} rows={2} />
        </Match>
        <Match when={failure()}>{(message) => <Banner tone="danger" message={message()} />}</Match>
        <Match when={loaded()}>
          {(changes) => (
            <Show
              when={changes().length > 0}
              fallback={<p class="mt-2 text-sm text-ink-muted">{t("settingsHistory.versions.noSettings")}</p>}
            >
              <ul class="mt-2 flex flex-col gap-1" data-version-changes>
                <For each={changes()}>
                  {(change) => (
                    <ChangeLine change={change} author={authorOf(props.writes, change, props.nextAtMs, storeId())} />
                  )}
                </For>
              </ul>
            </Show>
          )}
        </Match>
      </Switch>
    </li>
  );
}

/** The store in context's config versions, each with what it changed in the settings. */
export function ByVersion(props: { writes: readonly SettingChange[] }) {
  const read = createAdminResource(loadVersions, { scope: "store" });
  const versions = () => read.value()?.versions ?? [];
  return (
    <RequireContext need="store">
      <p class="mt-4 max-w-measure text-sm text-ink-muted">{t("settingsHistory.versions.intro")}</p>
      <Show when={failureOf(read)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      <Show when={read.value()} fallback={<Show when={!failureOf(read)}><Skeleton label={t("common.loading")} rows={4} /></Show>}>
        {(loaded) => (
          <Show when={versions().length > 0} fallback={<EmptyState title={t("settingsHistory.versions.empty")} />}>
            <ol class="mt-4 flex flex-col gap-2" data-testid="settings-versions">
              <For each={versions()}>
                {(version, index) => (
                  <VersionRow
                    version={version}
                    previous={versions()[index() + 1]}
                    nextAtMs={versions()[index() - 1]?.at_ms}
                    auditLink={auditHref({ tenantId: tenantId(), ...auditWindow(versions(), index()) })}
                    catalogue={loaded().catalogue}
                    writes={props.writes}
                  />
                )}
              </For>
            </ol>
          </Show>
        )}
      </Show>
    </RequireContext>
  );
}
