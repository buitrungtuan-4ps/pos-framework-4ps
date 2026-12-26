// The capability form (§10; ADR-0071): one switch per flag the catalogue offers, the presets, the
// inter-flag rules previewed as a toggle breaks one, and what a write would change. Which flags it
// offers, and why, is `lib/capability-form.ts`'s. Config's raw editor publishes it; the Settings
// area's Features group (step 4.3; ADR-0331 decision 8) saves it as the store's draft of
// `capabilities` instead.

import { createEffect, createSignal, For, on, Show } from "solid-js";

import type { CapabilityCatalogue, CapabilityFlag, CapabilityPreset } from "../../api/schemas";
import type { Json } from "../../api/types";
import { PublishBar } from "../../components/kit";
import { toast } from "../../components/Toast";
import { Banner, Button, Card, CheckboxField, StatusBadge } from "../../components/ui";
import { type MessageKey, t } from "../../i18n";
import {
  clearsPayFirst,
  type FlagChange,
  flagChanges,
  type Flags,
  formFlagsOf,
  presetFlags,
  presetOffered,
  seedFlags,
  sentFlags,
  unusedFlagsOn,
  violatedRules,
} from "../../lib/capability-form";
import { capabilityHelp, capabilityRule, capabilityTitle } from "../../lib/capability-words";
import { apiMessage } from "../../lib/errors";
import { describePublish, previewNode } from "../../lib/publish-copy";
import { createSeededForm } from "../../lib/seeded-form";
import { storeId, tenantId } from "../../state/session";
import { MovedToSettings } from "../settings-area/NodeGroup";

// The three §10 presets the catalogue serves, each to a static i18n label (a template-literal key
// would not be a MessageKey). An id the map does not cover falls back to its raw server id.
const PRESET_KEY: Record<string, MessageKey> = {
  full_service: "config.capabilities.preset.full_service",
  counter: "config.capabilities.preset.counter",
  retail: "config.capabilities.preset.retail",
};

export type CapabilityCardProps = {
  readonly catalogue: CapabilityCatalogue;
  /** The store's effective (composed) config: what the switches diff against. */
  readonly effective: Json | null;
  /** The flags a saved draft holds, which the switches open on in place of the effective ones. */
  readonly seed?: Flags | null;
  readonly publishedAtMs: number | null;
  /** Another write of the screen is running. */
  readonly busy: boolean;
  /** In the Settings area: the button saves a draft, and the card does not link to itself. */
  readonly draft?: boolean;
  /** Publishes or saves the flags; answers the line said on success, and throws on a refusal. */
  readonly onSubmit: (flags: Record<string, boolean>) => Promise<string>;
};

/** One switch, with its help line and whether it is on by default. */
function FlagSwitch(props: { flag: CapabilityFlag; on: boolean; onChange: (on: boolean) => void }) {
  return (
    <CheckboxField
      label={capabilityTitle(props.flag.key)}
      checked={props.on}
      onChange={props.onChange}
      class="rounded-token border border-line px-3 py-2"
      caption={
        <span class="flex flex-col gap-1">
          <span class="flex flex-wrap items-center gap-2">
            <span class="text-sm font-medium text-ink">{capabilityTitle(props.flag.key)}</span>
            <Show when={props.flag.default_on}>
              <StatusBadge tone="active" label={t("config.capabilities.default")} />
            </Show>
          </span>
          <span class="text-xs text-ink-muted">{capabilityHelp(props.flag)}</span>
        </span>
      }
    />
  );
}

/** What a write changes, switch by switch: the diff before a publish or a save. */
function ChangeList(props: { changes: readonly FlagChange[] }) {
  const word = (on: boolean) => (on ? t("config.capabilities.on") : t("config.capabilities.off"));
  return (
    <div>
      <span class="mb-1 block text-sm font-medium text-ink">{t("config.capabilities.changes")}</span>
      <Show
        when={props.changes.length > 0}
        fallback={<p class="text-sm text-ink-muted">{t("config.capabilities.noChanges")}</p>}
      >
        <ul class="flex flex-col gap-1">
          <For each={props.changes}>
            {(change) => (
              <li class="flex flex-wrap items-center gap-2 text-sm text-ink">
                <span class="text-ink">{capabilityTitle(change.key)}</span>
                <span class="text-ink-muted">
                  {word(change.before)}
                  {" → "}
                  {word(change.after)}
                </span>
              </li>
            )}
          </For>
        </ul>
      </Show>
    </div>
  );
}

/** The muted line about flags no release reads that the store has on, or pay-first turning off. */
function UnusedLine(props: { unused: readonly string[]; clearsPayFirst: boolean }) {
  return (
    <Show when={props.unused.length > 0 || props.clearsPayFirst}>
      <p class="text-sm text-ink-muted">
        {[
          ...(props.unused.length > 0
            ? [t("config.capabilities.setButUnused", { keys: props.unused.map(capabilityTitle).join(", ") })]
            : []),
          ...(props.clearsPayFirst ? [t("config.capabilities.payFirstCleared")] : []),
        ].join(" ")}
      </p>
    </Show>
  );
}

/** The presets the form offers; one sets every switch. */
function PresetButtons(props: {
  catalogue: CapabilityCatalogue;
  disabled: boolean;
  applyPreset: (preset: CapabilityPreset) => void;
}) {
  return (
    <div class="flex flex-wrap items-center gap-2">
      <span class="text-sm text-ink-muted">{t("config.capabilities.presets")}</span>
      <For each={props.catalogue.presets.filter((preset) => presetOffered(props.catalogue, preset))}>
        {(preset) => {
          const key = PRESET_KEY[preset.id];
          return (
            <Button data-step="applyPreset" variant="secondary" disabled={props.disabled} onClick={() => props.applyPreset(preset)}>
              {key ? t(key) : preset.id}
            </Button>
          );
        }}
      </For>
    </div>
  );
}

/** The line said after a write. A new baseline (another store, a publish, a saved draft) retires it. */
function createOutcome(baseline: () => unknown) {
  const [error, setError] = createSignal("");
  const [ok, setOk] = createSignal("");
  const clear = () => {
    setError("");
    setOk("");
  };
  createEffect(on(baseline, clear, { defer: true }));
  return { error, ok, setError, setOk, clear };
}

export function CapabilityCard(props: CapabilityCardProps) {
  const outcome = createOutcome(() => [props.catalogue, props.effective, props.seed]);
  const [busy, setBusy] = createSignal(false);
  // Seeded from every read (a store change, a publish, a saved draft), so the switches show the live
  // baseline rather than what the last store happened to have on, until someone flips one: a read
  // landing after that does not flip it back (`lib/seeded-form.ts`).
  const form = createSeededForm(() => seedFlags(props.catalogue, props.effective, props.seed));
  const flags = form.value;
  const sent = () => sentFlags(props.catalogue, props.effective, flags());
  const violated = () => violatedRules(props.catalogue, flags());
  const setForm = (next: Flags) => {
    form.set(next);
    outcome.clear();
  };
  // Publishes in Config, saves a draft in the Settings area: whichever `onSubmit` does.
  const submit = async () => {
    outcome.clear();
    setBusy(true);
    try {
      const message = await props.onSubmit(sent());
      // Written: the next read seeds the switches with what was just written.
      form.saved();
      outcome.setOk(message);
      toast.ok(message);
    } catch (caught) {
      const message = apiMessage(caught);
      outcome.setError(message);
      toast.error(message);
    } finally {
      setBusy(false);
    }
  };
  // The publish bar's name for it, which the flow declarations (`scripts/step-tasks.mjs`) count.
  const publishCapabilities = submit;
  return (
    <Card title={t("config.capabilities.title")} actions={
        <PresetButtons
          catalogue={props.catalogue}
          disabled={busy() || props.busy}
          applyPreset={(preset) => setForm(presetFlags(props.catalogue, preset))}
        />
      }>
      <div class="flex flex-col gap-4" data-capability-form>
        <p class="text-sm text-ink-muted">{t("config.capabilities.hint")}</p>
        <p class="text-sm text-ink-muted">{t("config.capabilities.qrElsewhere")}</p>
        <Show when={!props.draft}>
          <MovedToSettings group="capabilities" />
        </Show>
        <div class="grid gap-3 sm:grid-cols-2">
          <For each={formFlagsOf(props.catalogue)}>
            {(flag) => (
              <FlagSwitch
                flag={flag}
                on={flags()[flag.key] ?? flag.default_on}
                onChange={(on) => setForm({ ...flags(), [flag.key]: on })}
              />
            )}
          </For>
        </div>
        <UnusedLine
          unused={unusedFlagsOn(props.catalogue, props.effective, flags())}
          clearsPayFirst={clearsPayFirst(props.catalogue, props.effective, flags())}
        />
        <Show when={violated().length > 0}>
          <Banner tone="danger" message={t("config.capabilities.conflicts")} />
          <ul class="ml-4 list-disc text-sm text-danger">
            <For each={violated()}>{(rule) => <li>{capabilityRule(rule)}</li>}</For>
          </ul>
        </Show>
        <ChangeList changes={flagChanges(props.catalogue, props.effective, flags())} />
        <Show when={outcome.error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
        <Show when={outcome.ok()}>{(message) => <Banner tone="ok" message={message()} />}</Show>
        <Show
          when={props.draft}
          fallback={
            <PublishBar
              label={t("config.capabilities.title")}
              publishedAtMs={props.publishedAtMs}
              describe={describePublish}
              publishLabel={t("config.capabilities.publish")}
              busy={busy() || props.busy}
              disabled={violated().length > 0}
              disabledReason={t("config.capabilities.conflicts")}
              preview={previewNode("capabilities", tenantId(), storeId(), { flags: sent() })}
              staged={{ node: "capabilities", args: () => ({ flags: sent() }) }}
              onPublish={() => void publishCapabilities()}
              data-step="publishCapabilities"
              data-outcome="capabilities-published"
            />
          }
        >
          <Button
            class="self-start"
            disabled={busy() || violated().length > 0}
            onClick={() => void submit()}
            data-step="saveDraft-capabilities"
          >
            {t("settings.nodes.saveDraft")}
          </Button>
        </Show>
      </div>
    </Card>
  );
}
