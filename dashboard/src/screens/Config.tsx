// The config-tree editor (ADR-0033, ADR-0060) — the missing half of config delivery: publish one
// level of a store's tree, and the store pulls it (ADR-0039). Left: the current effective (composed,
// validated) config for the tenant/store in context. Right: author one level as JSON and publish;
// the server composes + validates and either appends a new version or rejects with the violations,
// keeping the last good version current. Above them, the capability form
// (`config/CapabilityCard.tsx`), which also says why it offers the flags it does.

import { createSignal, For, Show } from "solid-js";

import { api } from "../api/client";
import { CONFIG_LEVELS, type ConfigLevel } from "../api/queries";
import type { Json } from "../api/types";
import { type MessageKey, t } from "../i18n";

// The level names are user-visible, so each maps to a static i18n key (a template-literal key would
// not be a MessageKey and would defeat the type check).
const LEVEL_KEY: Record<ConfigLevel, MessageKey> = {
  tenant: "config.level.tenant",
  brand: "config.level.brand",
  store: "config.level.store",
  device: "config.level.device",
};
import { formatInstant } from "../lib/format";
import { RequireContext } from "../lib/scoped";
import { createAdminResource, failureOf } from "../lib/resource";
import { usePublishedNodes } from "../lib/published";
import { actingAdmin, storeId, tenantId } from "../state/session";
import {
  Banner,
  Button,
  Card,
  CheckboxField,
  PageHeader,
  SelectField,
  StatusBadge,
  TextArea,
} from "../components/ui";
import { ConfirmDialog, EmptyState } from "../components/kit";
import { CapabilityCard } from "./config/CapabilityCard";
import { formFlagsOf } from "../lib/capability-form";
import { toast } from "../components/Toast";
import { apiMessage, isStale } from "../lib/errors";
import type {
  CapabilityCatalogue,
  ConfigVersion,
} from "../api/schemas";

/**
 * The whole effective tree, raw (ux-hq #5): ~9,000 px of JSON, ULIDs and wire tokens an owner has
 * no use for, which used to sit open on the screen. Folded under the same words every table's
 * identifiers sit under.
 */
function FoldedTree(props: { document: Json | null }) {
  return (
    <details data-testid="effective-json">
      <summary class="cursor-pointer select-none text-sm font-medium text-ink-muted">
        {t("common.technicalDetails")}
      </summary>
      <pre class="mt-2 max-h-96 overflow-auto rounded-token border border-line bg-surface-raised p-3 text-xs text-ink">
        {JSON.stringify(props.document, null, 2)}
      </pre>
    </details>
  );
}

export function Config() {

  // Whether this admin's role carries `console.reports.revenue`. Prices are T2, so the server strips
  // the priced nodes — the menu price book and the campaign amounts — from the effective document for
  // a role without it (production-readiness S8). Mirrored here only to *say so*: an operator who sees
  // a document with no `menu` key must not have to work out whether the store has no menu published
  // or whether their role hid it. The server is the authority; this never unlocks anything.
  const readsPrices = () => {
    const role = actingAdmin()?.role;
    return role === "owner" || role === "admin";
  };
  // Whether this admin's role carries `console.people.read`. A staff member's name and code are T1,
  // so the server takes both out of each member of the `permissions` node for a role without it
  // (ADR-0158). Mirrored for the same reason as prices: to say so, not to unlock anything.
  const readsStaff = () => {
    const role = actingAdmin()?.role;
    return role === "owner" || role === "admin";
  };
  const [level, setLevel] = createSignal<ConfigLevel>("store");
  const [document, setDocument] = createSignal("{\n}\n");
  const [error, setError] = createSignal("");
  const [ok, setOk] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [viewing, setViewing] = createSignal<string | null>(null);
  const [viewingDoc, setViewingDoc] = createSignal<Json | null>(null);
  const [compare, setCompare] = createSignal(false);
  const [rollbackTo, setRollbackTo] = createSignal<string | null>(null);

  // The §10 catalogue is static platform data, so it is read once per session rather than on every
  // re-read of the tree. Kept in a plain variable because nothing renders from it directly — it is
  // handed back inside the resource's value, which is what the screen reads.
  let catalogueCache: CapabilityCatalogue | null = null;

  /**
   * What this screen opens on: the store's effective (composed) config and its version history.
   *
   * One resource, because the two are read together and the second is a precondition for writing
   * the first — a screen that had the document but not the version it was read at could offer a
   * publish it has no safe way to make.
   *
   * The catalogue rides along but tolerates its own failure. It is static data, and a screen that
   * refused to draw the effective document because a *labels* read failed would be worse than one
   * whose toggles are missing while the JSON editor still works.
   */
  const read = createAdminResource(
    async (tenant, store) => {
      if (!store) {
        return null;
      }
      const [effective, versions] = await Promise.all([
        api.effectiveConfig(tenant, store),
        api.configVersions(tenant, store),
      ]);
      if (catalogueCache === null) {
        try {
          catalogueCache = await api.capabilityCatalogue();
        } catch {
          // Non-fatal: the toggles stay unseeded, the rest of the screen is unaffected.
        }
      }
      return { effective, versions, catalogue: catalogueCache };
    },
    { scope: "tenant" },
  );

  const effective = () => read.value()?.effective ?? null;
  const versions = (): ConfigVersion[] => read.value()?.versions ?? [];
  const catalogue = () => read.value()?.catalogue ?? null;

  /**
   * When the capability flags last reached this store.
   *
   * Capability flags are published as **top-level keys**, one node per flag, not as a single
   * `capabilities` node — so the honest answer is the newest of them. A flag the operator has never
   * touched contributes nothing, which is right: it has never been published.
   */
  const published = usePublishedNodes();
  const capabilitiesPublishedAtMs = (): number | null => {
    const cat = catalogue();
    const keys = new Set((cat ? formFlagsOf(cat) : []).map((flag) => flag.key));
    let newest: number | null = null;
    for (const row of published.nodes()) {
      if (keys.has(row.node) && row.at_ms !== null && (newest === null || row.at_ms > newest)) {
        newest = row.at_ms;
      }
    }
    return newest;
  };

  /** Publishes the capability form's flags, and re-reads the tree it diffs against. */
  const publishCapabilities = async (flags: Record<string, boolean>): Promise<string> => {
    setBusy(true);
    try {
      const result = await api.publishCapabilities(tenantId(), storeId(), flags);
      await reload();
      return t("config.capabilities.published", { version: result.config_version_id });
    } finally {
      setBusy(false);
    }
  };

  // The precondition the two authored writes carry (ADR-0095): the version this screen last read the
  // tree at, or `null` for a store that has never been published to. A read that failed leaves the
  // list empty, so this reads `null` and the server refuses the write — the safe way round, because
  // the alternative is publishing over a version we never saw.
  const currentVersion = () => versions().find((version) => version.current)?.version_id ?? null;

  // A `412` means somebody published while this editor was open (ADR-0095). Reload and say so rather
  // than offering a retry: retrying would re-apply the overwrite the refusal exists to prevent, and
  // the operator needs to read what changed before deciding again.
  const fail = async (caught: unknown) => {
    if (isStale(caught)) {
      const message = t("config.stale");
      setError(message);
      toast.error(message);
      await reload();
      return;
    }
    const message = apiMessage(caught);
    setError(message);
    toast.error(message);
  };

  /**
   * Re-read the tree, and drop whatever version was being viewed.
   *
   * What a write calls when it succeeds. The viewed version is cleared because it is a snapshot of
   * a history the write just added to, and leaving it on screen beside a fresh document is how a
   * diff comes to compare two things that are no longer adjacent.
   */
  const reload = async () => {
    setError("");
    setOk("");
    setViewing(null);
    setViewingDoc(null);
    await Promise.all([read.refetch(), published.refresh()]);
  };

  const viewVersion = async (versionId: string) => {
    setError("");
    try {
      setViewingDoc(await api.configVersionEffective(tenantId(), storeId(), versionId));
      setViewing(versionId);
    } catch (caught) {
      const message = apiMessage(caught);
      setError(message);
      toast.error(message);
    }
  };

  const rollback = async () => {
    const versionId = rollbackTo();
    setRollbackTo(null);
    if (versionId === null) {
      return;
    }
    setBusy(true);
    try {
      const result = await api.rollbackConfig(
        tenantId(),
        storeId(),
        versionId,
        currentVersion(),
      );
      toast.ok(t("config.rolledBack", { version: result.config_version_id }));
      await reload();
    } catch (caught) {
      await fail(caught);
    } finally {
      setBusy(false);
    }
  };

  const versionTime = (version: ConfigVersion) => formatInstant(version.at_ms);

  // A crude but honest line diff for stable-key config JSON: pretty-print both and mark each line of
  // `doc` that differs from `other` at the same index. Enough to show what a version changed.
  const diffLines = (doc: Json | null, other: Json | null) => {
    const otherLines = JSON.stringify(other, null, 2).split("\n");
    return JSON.stringify(doc, null, 2)
      .split("\n")
      .map((line, index) => ({ line, changed: line !== (otherLines[index] ?? "") }));
  };

  // Load on open and whenever the tenant/store changes — never with an empty context (F0).


  const publish = async () => {
    setError("");
    setOk("");
    let parsed: Json;
    try {
      parsed = JSON.parse(document()) as Json;
    } catch {
      setError(t("config.invalidJson"));
      return;
    }
    setBusy(true);
    try {
      const result = await api.publishConfig(
        tenantId(),
        storeId(),
        level(),
        parsed,
        currentVersion(),
      );
      setOk(t("config.published", { version: result.config_version_id }));
      await reload();
    } catch (caught) {
      await fail(caught);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <PageHeader title={t("config.title")} description={t("config.description")} />
      <RequireContext need="store">
        <Show when={catalogue()}>
          {(cat) => (
            <div class="mb-6">
              <CapabilityCard
                catalogue={cat()}
                effective={effective()}
                publishedAtMs={capabilitiesPublishedAtMs()}
                busy={busy()}
                onSubmit={publishCapabilities}
              />
            </div>
          )}
        </Show>

        <div class="grid gap-6 lg:grid-cols-2">
          <Card title={t("config.effective")}>
            <Show when={failureOf(read)}>
              {(message) => <Banner tone="danger" message={message()} />}
            </Show>
            <Show
              when={read.value() !== null}
              fallback={<p class="text-sm text-ink-muted">{t("config.loadHint")}</p>}
            >
              <Show
                when={effective() !== null}
                fallback={<p class="text-sm text-ink-muted">{t("config.effectiveEmpty")}</p>}
              >
                <Show when={!readsPrices()}>
                  <p class="mb-2 text-sm text-ink-muted">{t("config.pricesHidden")}</p>
                </Show>
                <Show when={!readsStaff()}>
                  <p class="mb-2 text-sm text-ink-muted">{t("config.staffHidden")}</p>
                </Show>
                <FoldedTree document={effective()} />
              </Show>
            </Show>
          </Card>

          {/* Folded away: replacing a whole layer from pasted JSON is the sharpest tool on this
              screen, and it sat as an open card beside the capability form — on the screen the
              get-started used to send a brand-new store to. Still here, one click away. */}
          <details class="rounded-token border border-line bg-surface shadow-raised">
            <summary class="cursor-pointer select-none px-4 py-3 text-sm font-medium text-ink-muted">
              {t("config.advanced")}
            </summary>
            <div class="border-t border-line p-4">
              <p class="mb-3 text-sm text-ink-muted">{t("config.advancedHint")}</p>
              <div class="flex flex-col gap-4">
                <SelectField
                  label={t("config.level")}
                  value={level()}
                  options={CONFIG_LEVELS.map((name) => ({ value: name, label: t(LEVEL_KEY[name]) }))}
                  onChange={(value) => setLevel(value as ConfigLevel)}
                />
                <TextArea
                  label={t("config.document")}
                  value={document()}
                  onInput={setDocument}
                  rows={14}
                />
                <Show when={error()}>
                  {(message) => <Banner tone="danger" message={message()} />}
                </Show>
                <Show when={ok()}>{(message) => <Banner tone="ok" message={message()} />}</Show>
                <Button disabled={busy()} onClick={() => void publish()}>
                  {t("action.publish")}
                </Button>
              </div>
            </div>
          </details>
        </div>

        <div class="mt-6">
          <Card title={t("config.history")}>
            <Show
              when={versions().length > 0}
              fallback={<EmptyState title={t("config.noVersions")} description={t("config.noVersionsHint")} />}
            >
              <ul class="flex flex-col gap-2">
                <For each={versions()}>
                  {(version) => (
                    <li class="flex flex-wrap items-center justify-between gap-2 rounded-token border border-line px-3 py-2">
                      <div class="flex flex-wrap items-center gap-2">
                        <span class="text-sm text-ink">{versionTime(version)}</span>
                        <Show when={version.current}>
                          <StatusBadge tone="active" label={t("config.current")} />
                        </Show>
                      </div>
                      <div class="flex flex-wrap items-center gap-2">
                        <Button
                          variant="secondary"
                          onClick={() => {
                            setCompare(false);
                            void viewVersion(version.version_id);
                          }}
                        >
                          {t("config.view")}
                        </Button>
                        <Show when={!version.current}>
                          <Button
                            variant="secondary"
                            disabled={busy()}
                            onClick={() => setRollbackTo(version.version_id)}
                          >
                            {t("config.rollback")}
                          </Button>
                        </Show>
                      </div>
                    </li>
                  )}
                </For>
              </ul>

              <Show when={viewing()}>
                {(versionId) => (
                  <div class="mt-4">
                    <div class="mb-2 flex flex-wrap items-center justify-between gap-2">
                      <span class="text-sm font-medium text-ink">
                        {t("config.viewingVersion", { version: versionId() })}
                      </span>
                      <CheckboxField
                        label={t("config.compareCurrent")}
                        checked={compare()}
                        onChange={setCompare}
                      />
                    </div>
                    <Show
                      when={compare()}
                      fallback={
                        <pre class="max-h-96 overflow-auto rounded-token border border-line bg-surface-raised p-3 text-xs text-ink">
                          {JSON.stringify(viewingDoc(), null, 2)}
                        </pre>
                      }
                    >
                      <div class="grid gap-3 lg:grid-cols-2">
                        <div>
                          <span class="mb-1 block text-xs font-medium text-ink-muted">
                            {t("config.thisVersion")}
                          </span>
                          <pre class="max-h-96 overflow-auto rounded-token border border-line bg-surface-raised p-3 text-xs text-ink">
                            <For each={diffLines(viewingDoc(), effective())}>
                              {(row) => (
                                <div class={row.changed ? "bg-danger/15 text-ink" : "text-ink"}>
                                  {row.line || " "}
                                </div>
                              )}
                            </For>
                          </pre>
                        </div>
                        <div>
                          <span class="mb-1 block text-xs font-medium text-ink-muted">
                            {t("config.currentVersion")}
                          </span>
                          <pre class="max-h-96 overflow-auto rounded-token border border-line bg-surface-raised p-3 text-xs text-ink">
                            <For each={diffLines(effective(), viewingDoc())}>
                              {(row) => (
                                <div class={row.changed ? "bg-accent/15 text-ink" : "text-ink"}>
                                  {row.line || " "}
                                </div>
                              )}
                            </For>
                          </pre>
                        </div>
                      </div>
                    </Show>
                  </div>
                )}
              </Show>
            </Show>
          </Card>
        </div>
      </RequireContext>

      <ConfirmDialog
        open={rollbackTo() !== null}
        title={t("config.rollbackConfirmTitle")}
        message={t("config.rollbackConfirmBody")}
        confirmLabel={t("config.rollback")}
        cancelLabel={t("action.cancel")}
        closeLabel={t("action.close")}
        busy={busy()}
        onConfirm={() => void rollback()}
        onCancel={() => setRollbackTo(null)}
      />
    </div>
  );
}
