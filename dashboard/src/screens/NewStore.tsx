// The guided new-store wizard (ADR-0065, WS-C). Onboarding from zero without a ULID or a curl: name
// the store (optionally under a brand) → create it in the registry → optionally issue a scoped API
// key (shown once) → a handoff summary pointing at the next steps (activation, configuration). The
// key is optional because an activated machine syncs with its device credential (ADR-0143); it is
// for a box set up by hand. Composes the registry + API-key routes; tenant comes from the picker.
//
// A store it creates is given the owner's new-store values as soon as it exists
// ([ADR-0160](../../../docs/adr/0160-everything-a-store-runs-differently-is-published-configuration.md)
// decision 1) — refusing to sell while no shift is open, and a drawer for each till among them, which
// the closing step says what the store's devices need for. That call is the wizard's only write
// after the store itself, and it is deliberately not part of creating it: a failure says so and
// points at Shared settings, where the same values can be given again, but it neither undoes the
// store nor holds the operator on the first step.

import { createSignal, For, Show } from "solid-js";
import { useNavigate } from "@solidjs/router";

import { api } from "../api/client";
import { type MessageKey, t, tFromServer } from "../i18n";
import { tenantId } from "../state/session";
import { screenHref, STORE_PARAM } from "../state/screens";
import {
  Banner,
  Button,
  Card,
  PageHeader,
  SelectField,
  TextField,
} from "../components/ui";
import { apiMessage } from "../lib/errors";
import { countryName } from "../lib/setting-source";
import { applyVnPreset, copyFromStore, stageCopy, type TemplateReport } from "../lib/store-template";
import { pendingNodeName } from "../components/PendingBar";
import { stage } from "../lib/staged";
import type { Brand, Country, Store } from "../api/schemas";

// Scopes offered for the store's key, each mapped to a static i18n key (a template-literal key would
// not be a MessageKey and would defeat the type check).
//
// `read_config` and `relay_orders` are pre-selected together because a store box needs **both** or it
// is half-connected in a way that is hard to see: with only `read_config` it pulls its configuration
// happily while the order relay retries a `403` forever, so cloud-placed orders never reach the
// kitchen and the only symptom is a log line. That pairing is why the relay scope is offered here at
// all — it was missing from this list, which meant no operator could grant it from the console
// (roadmap-v3 E6).
const STEP_KEYS: readonly MessageKey[] = ["wizard.step1", "wizard.stepDone"];

/** The setting whose new-store value has a store keep a drawer for each till (ADR-0167). */
const DRAWER_MODEL = "shift.drawer_model";

/** Where giving the new store the owner's new-store values stands. */
type Presets =
  | { readonly state: "applying" }
  | {
      readonly state: "applied";
      /** The settings written, by key. */
      readonly applied: readonly string[];
      /** Whether the store's publish went through; the values are saved either way. */
      readonly published: boolean;
    }
  | { readonly state: "failed"; readonly message: string };

/**
 * Shared settings, opened on `store`.
 *
 * The screen is tenant-scoped, so `screenHref` gives it no `?store=`; it opens on the store in
 * context, and this link makes that the store the wizard just created rather than whatever store
 * was in context before the wizard ran — the same reason {@link NextSteps}' links carry it.
 */
function settingsHref(tenant: string, store: string): string {
  return `${screenHref("settings", tenant, "")}?${STORE_PARAM}=${encodeURIComponent(store)}`;
}

/**
 * What became of the new store's new-store values, in a line or two.
 *
 * Exported for `tests/new-store-presets.test.tsx`, which pins the half that matters most: a failure
 * says the store exists and where to finish the job, and does not read as the store having failed.
 */
export function PresetsNote(props: { presets: Presets; tenant: string; store: string }) {
  const titles = (keys: readonly string[]) =>
    keys.map((key) => tFromServer(`settings.item.${key}.title`, key)).join(", ");
  return (
    <div class="flex flex-col gap-1">
      <Show when={props.presets.state === "applying"}>
        <p role="status" class="text-sm text-ink-muted">
          {t("wizard.presetsApplying")}
        </p>
      </Show>
      <Show when={props.presets.state === "applied" ? props.presets : null}>
        {(applied) => (
          <Show
            when={applied().published}
            fallback={<Banner tone="danger" message={t("wizard.presetsUnpublished")} />}
          >
            <p role="status" class="text-sm text-ink-muted">
              {t("wizard.presetsApplied", {
                count: applied().applied.length,
                list: titles(applied().applied),
              })}
            </p>
          </Show>
        )}
      </Show>
      <Show when={props.presets.state === "failed" ? props.presets : null}>
        {(failed) => (
          <Banner tone="danger" message={t("wizard.presetsFailed", { reason: failed().message })} />
        )}
      </Show>
      <Show
        when={
          props.presets.state === "failed" ||
          (props.presets.state === "applied" && !props.presets.published)
        }
      >
        <a class="text-sm text-accent underline" href={settingsHref(props.tenant, props.store)}>
          {t("wizard.presetsRetry")}
        </a>
      </Show>
    </div>
  );
}

/**
 * The step a store with a drawer for each till needs before it takes cash: a terminal for each till
 * (pilot run 2, N5). A device takes cash only once it is bound to one, and a new store has none, so
 * the step is a link, as the other two are, and not the one an operator misses. Devices is
 * tenant-scoped, so `screenHref` carries no store; its Terminals card follows the store in context,
 * which this makes the new one, as Shared settings' link does.
 */
function TerminalsStep(props: { tenant: string; store: string }) {
  return (
    <li>
      <a
        class="text-accent underline"
        href={`${screenHref("devices", props.tenant, "")}?${STORE_PARAM}=${encodeURIComponent(props.store)}`}
      >
        {t("wizard.nextTerminals")}
      </a>
    </li>
  );
}

/**
 * The two steps that remain once the wizard has finished, as links rather than as two screen names
 * in prose — and, where the new-store values gave the store a drawer for each till (`applied`, the
 * settings they wrote), what its devices need before it takes cash: a device bound to no till takes
 * none, and a drawer at a printer nobody marked does not open (ADR-0167).
 *
 * The closing banner used to read "Next: activate the store's devices (Activation) and publish its
 * configuration (Configuration)". That is the right advice, addressed to somebody who already knows
 * where those two screens live and can find this store in the top bar again — which is nobody who
 * needed a wizard. Both links carry the store that was just created rather than the ambient
 * context, which at this point is still whatever store the operator had chosen before they opened
 * the wizard.
 *
 * Exported so `tests/wizard-next-steps.test.tsx` can assert both links exist and both are scoped:
 * the defect was silent, because prose naming a screen renders exactly as well as a link to it.
 */
export function NextSteps(props: {
  tenant: string;
  store: string;
  applied?: readonly string[];
  /** The country chosen in the wizard, carried to Store settings to fill its fields from. */
  country?: string;
}) {
  return (
    <div class="flex flex-col gap-2 border-t border-line pt-4">
      <span class="text-sm font-medium text-ink">{t("wizard.nextTitle")}</span>
      <p class="text-sm text-ink-muted">{t("wizard.doneHint")}</p>
      <ul class="flex list-inside list-disc flex-col gap-1 text-sm">
        <li>
          <a
            class="text-accent underline"
            href={screenHref("activation", props.tenant, props.store)}
          >
            {t("wizard.nextActivation")}
          </a>
        </li>
        <li>
          {/* Store settings, not Configuration: the four publishes a shop needs (locale, tax, menu,
              roster) start there, and Configuration is the one screen among them a new store does
              not need. Same reasoning as the get-started's publish step (`lib/get-started.ts`). */}
          <a
            class="text-accent underline"
            href={`${screenHref("storeSettings", props.tenant, props.store)}${
              props.country ? `&country=${encodeURIComponent(props.country)}` : ""
            }`}
          >
            {t("wizard.nextConfig")}
          </a>
        </li>
        <Show when={props.applied?.includes(DRAWER_MODEL)}>
          <TerminalsStep tenant={props.tenant} store={props.store} />
        </Show>
        {/* The key and the setup files are a technician's job, on their own screen (UX Phase 2). */}
        <li>
          <a
            data-nav="storeTechnician"
            class="text-accent underline"
            href={screenHref("storeTechnician", props.tenant, props.store)}
          >
            {t("wizard.nextTechnician")}
          </a>
        </li>
      </ul>
      {/* The order matters and nothing else says it: a menu published over a missing tax node boots
          a store that cannot close a bill (ADR-0122 §7). */}
      <p class="text-sm text-ink-muted">{t("wizard.publishOrder")}</p>
      <Show when={props.applied?.includes(DRAWER_MODEL)}>
        <p class="text-sm text-ink-muted">{t("wizard.nextDrawers")}</p>
      </Show>
    </div>
  );
}

/** The choice that means the "Pizza 4P's VN" preset rather than a store to copy from. */
const PRESET_VN = "preset:vn";

/** Where filling the new store from its template stands. */
type Templated =
  | { readonly state: "filling" }
  | { readonly state: "filled"; readonly report: TemplateReport }
  | { readonly state: "failed"; readonly message: string };

/** Fills the new store from the preset or a store; never thrown, the store exists either way. */
async function fillFromTemplate(choice: string, store: string, done: (state: Templated) => void) {
  if (!choice) {
    return;
  }
  done({ state: "filling" });
  try {
    const report =
      choice === PRESET_VN
        ? await applyVnPreset(api, tenantId(), store)
        : {
            ...(await copyFromStore(api, tenantId(), choice, store)),
            // What a write would apply at once is staged for Áp dụng instead (ADR-0262 decision 6).
            staged: await stageCopy(api, tenantId(), choice, store, stage),
          };
    done({ state: "filled", report });
  } catch (caught) {
    done({ state: "failed", message: apiMessage(caught) });
  }
}

/**
 * What the template filled in, then what it staged for the bar, named kind by kind, so the count
 * and the kinds always agree (UX Phase 4: it said "3 mục" beside four kinds whenever the source
 * named no menu). A preset stages nothing and says nothing about the bar.
 */
function templateMessage(report: TemplateReport): string {
  const { staged, ...filled } = report;
  const kinds = staged.map(pendingNodeName).join(", ");
  return [
    t("wizard.templateFilled", { ...filled }),
    ...(staged.length > 0 ? [t("wizard.templateStaged", { staged: staged.length, kinds })] : []),
    t("wizard.templateNotApplied"),
  ].join(" ");
}

/** What the template wrote, and that it is not applied yet. */
function TemplateNote(props: { state: Templated }) {
  return (
    <Show
      when={props.state.state === "filled" ? props.state.report : null}
      fallback={
        <Banner
          tone={props.state.state === "failed" ? "danger" : "ok"}
          message={props.state.state === "failed" ? t("wizard.templateFailed", { reason: props.state.message }) : t("wizard.templateFilling")}
        />
      }
    >
      {(report) => <Banner tone="ok" message={templateMessage(report())} />}
    </Show>
  );
}

/** The wizard's starting setup: nothing, the Pizza 4P's VN preset, or another store to copy. */
function TemplateField(props: { value: string; onChange: (choice: string) => void; stores: readonly Store[] }) {
  return (
    <>
    {/* ADR-0262 decision 6: a preset or another store fills the new store's authoring;
        nothing is applied until HQ applies it from the pending-changes bar. */}
    <SelectField
      label={t("wizard.copyFrom")}
      value={props.value}
      options={[
        { value: PRESET_VN, label: t("wizard.presetVn") },
        ...props.stores.map((row) => ({ value: row.store_id, label: t("wizard.copyStore", { name: row.name }) })),
      ]}
      onChange={props.onChange}
      placeholder={t("wizard.copyNone")}
      hint={t("wizard.copyHint")}
    />
    </>
  );
}

export function NewStore() {
  const navigate = useNavigate();

  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  const [brands, setBrands] = createSignal<Brand[]>([]);
  const [countries, setCountries] = createSignal<Country[]>([]);
  const [name, setName] = createSignal("");
  const [brandId, setBrandId] = createSignal("");
  const [country, setCountry] = createSignal("");
  const [stores, setStores] = createSignal<Store[]>([]);
  // "" for none, `PRESET_VN` for the Pizza 4P's VN preset, or the id of a store to copy from.
  const [template, setTemplate] = createSignal("");
  const [templated, setTemplated] = createSignal<Templated | null>(null);
  const [created, setCreated] = createSignal<Store | null>(null);
  const [presets, setPresets] = createSignal<Presets | null>(null);
  const step = () => (created() === null ? 1 : 2);

  const fail = (caught: unknown) => setError(apiMessage(caught));

  // The tenant's brands and the countries a store may trade in, so step 1's pickers are populated.
  // The reference country (ZZ) is a template for pack authors, not a place, so it is not offered.
  if (tenantId()) {
    void api.listBrands(tenantId()).then(setBrands, fail);
    void api.listStores(tenantId()).then((list) => setStores(list.filter((row) => row.status === "active")), fail);
    void api
      .listCountries()
      .then((list) => setCountries(list.filter((row) => row.code !== "ZZ")), fail);
  }

  // The settings the new-store values wrote, for the closing step to say what they ask of the store.
  const appliedPresets = () => {
    const state = presets();
    return state !== null && state.state === "applied" ? state.applied : [];
  };

  // The owner's new-store values for the store just created. Never thrown: whatever happens here,
  // the store exists and the wizard carries on, so the outcome is a note rather than a refusal.
  const applyPresets = async (store: string) => {
    setPresets({ state: "applying" });
    try {
      const report = await api.applySettingPresets(tenantId(), store);
      setPresets({
        state: "applied",
        applied: report.applied,
        published: report.stores.every((row) => row.outcome !== "SETTING_PUBLISH_FAILED"),
      });
    } catch (caught) {
      setPresets({ state: "failed", message: apiMessage(caught) });
    }
  };

  const createStore = async () => {
    // Idempotency (F0): the wizard mints the store exactly once.
    if (created()) {
      return;
    }
    const storeName = name().trim();
    if (!storeName) {
      setError(t("stores.nameRequired"));
      return;
    }
    setError("");
    setBusy(true);
    try {
      const store = await api.createStore(tenantId(), storeName, brandId() || undefined);
      setCreated(store);
      // Not awaited: the wizard moves on while the store is given its values.
      void applyPresets(store.store_id);
      void fillFromTemplate(template(), store.store_id, setTemplated);
    } catch (caught) {
      fail(caught);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <PageHeader title={t("wizard.title")} description={t("wizard.description")} />
      <Show
        when={tenantId()}
        fallback={<Banner tone="danger" message={t("context.tenantRequired")} />}
      >
        <ol class="mb-6 flex flex-wrap gap-2" aria-label={t("wizard.title")}>
          <For each={STEP_KEYS}>
            {(key, index) => (
              <li
                class={`rounded-token border px-3 py-1 text-sm ${
                  step() === index() + 1
                    ? "border-accent bg-accent text-accent-ink"
                    : step() > index() + 1
                      ? "border-line bg-surface-raised text-ink-muted"
                      : "border-line text-ink-muted"
                }`}
                aria-current={step() === index() + 1 ? "step" : undefined}
              >
                {index() + 1}. {t(key)}
              </li>
            )}
          </For>
        </ol>

        <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>

        {/* Step 1 — what HQ knows: the name, the brand, the country (UX Phase 2). */}
        <Show when={step() === 1}>
          <Card title={t("wizard.step1")}>
            <div class="flex flex-col gap-4">
              <p class="text-sm text-ink-muted">{t("wizard.step1Hint")}</p>
              <TextField
                label={t("stores.name")}
                value={name()}
                onInput={setName}
                placeholder={t("stores.namePlaceholder")}
              />
              <SelectField
                label={t("stores.brand")}
                value={brandId()}
                options={brands().map((brand) => ({ value: brand.brand_id, label: brand.name }))}
                onChange={setBrandId}
                placeholder={t("stores.noBrand")}
              />
              <SelectField
                label={t("wizard.country")}
                value={country()}
                options={countries().map((row) => ({ value: row.code, label: countryName(row.code) }))}
                onChange={setCountry}
                placeholder={t("wizard.countryChoose")}
                hint={t("wizard.countryHint")}
              />
              <TemplateField value={template()} onChange={setTemplate} stores={stores()} />
              <div>
                <Button data-step="createStore" disabled={busy()} onClick={() => void createStore()}>
                  {t("wizard.create")}
                </Button>
              </div>
            </div>
          </Card>
        </Show>

        {/* Step 2 — done: what was created, and what comes next, in order. */}
        <Show when={created()}>
          {(store) => (
            <Card title={t("wizard.doneTitle")}>
              <div class="flex flex-col gap-4">
                <Banner tone="ok" message={t("wizard.created")} />
                <Show when={templated()}>{(state) => <TemplateNote state={state()} />}</Show>
                <Show when={presets()}>
                  {(state) => <PresetsNote presets={state()} tenant={tenantId()} store={store().store_id} />}
                </Show>
                <NextSteps
                  tenant={tenantId()}
                  store={store().store_id}
                  applied={appliedPresets()}
                  country={country()}
                />
                <div>
                  <Button onClick={() => navigate(screenHref("stores", tenantId(), ""), { replace: true })}>
                    {t("wizard.finish")}
                  </Button>
                </div>
              </div>
            </Card>
          )}
        </Show>
      </Show>
    </div>
  );
}
