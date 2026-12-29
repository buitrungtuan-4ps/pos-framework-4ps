// "Ngôn ngữ & câu chữ" (ADR-0273): HQ corrects any word of the till or the console, per language
// and key, and marks an AI-drafted language reviewed. The till's texts are written at a place — the
// chain, a brand, a store group or a store — and a store runs, for each key, the most specific
// place's text; the console's are the chain's. An edit is staged here and written only by Áp dụng,
// through the ordinary setting write, which checks it again, publishes it to the stores the place
// reaches and audits it. Taking a text away restores the next place's, else the shipped one.

import { createMemo, createSignal, Show } from "solid-js";

import { api } from "../api/client";
import { countryPlaces, NO_COUNTRY_PLACES } from "../api/country-scope";
import type { Store, StoreCountry, StoreGroup } from "../api/schemas";
import type { Json, SettingScope } from "../api/types";
import { tillCatalogue } from "../api/wording";
import en from "../i18n/en.json";
import ja from "../i18n/ja.json";
import vi from "../i18n/vi.json";
import { LOCALES, type Locale, localeName, t } from "../i18n";
import { Banner, Button, Card, CheckboxField, PageHeader, SelectField, TextField } from "../components/ui";
import { toast } from "../components/Toast";
import { apiMessage } from "../lib/errors";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { countryName } from "../lib/setting-source";
import {
  MAX_TEXTS,
  REVIEWED,
  SETTING,
  type Staged,
  type Inherited,
  type Reach,
  type Surface,
  countTexts,
  inheritedFrom,
  markReviewed,
  rowsOf,
  sharedEnglish,
  stagedKey,
  textFault,
  withStaged,
  writtenAt,
} from "../lib/wording";
import { loadChainWording } from "../state/wording";
import { tenantId } from "../state/session";
import { LanguagesCard } from "./wording/LanguagesCard";
import { WordingRows } from "./wording/WordingRows";
import { chainStores } from "../lib/registry";

const LIMIT = 60;
const CONSOLE: Record<string, Record<string, string>> = { en, vi, ja };

/** What the screen reads: the chain's written settings, its places by name, the till's catalogues. */
async function loadWording(tenant: string) {
  const [values, stores, brands, groups, till, countries] = await Promise.all([
    api.listSettingValues(tenant),
    chainStores(api, tenant),
    api.listBrands(tenant),
    api.listStoreGroups(tenant),
    tillCatalogue(),
    countryPlaces(tenant).catch(() => NO_COUNTRY_PLACES),
  ]);
  const places = new Map<string, string>([[`SETTING_SCOPE_TENANT:${tenant}`, t("settingsHistory.everyStore")]]);
  for (const brand of brands) places.set(`SETTING_SCOPE_BRAND:${brand.brand_id}`, t("settingsHistory.brand", { name: brand.name }));
  for (const group of groups)
    places.set(`SETTING_SCOPE_STORE_GROUP:${group.group_id}`, t("settingsHistory.group", { name: group.name }));
  for (const store of stores) places.set(`SETTING_SCOPE_STORE:${store.store_id}`, t("settingsHistory.store", { name: store.name }));
  for (const code of countries.countries)
    places.set(`SETTING_SCOPE_COUNTRY:${code}`, t("settingsHistory.country", { name: countryName(code) }));
  const reviewed = values.find((value) => value.setting_key === REVIEWED && value.scope === "SETTING_SCOPE_TENANT")?.value;
  return {
    values,
    places,
    stores,
    groups,
    located: countries.located,
    till,
    reviewed: Array.isArray(reviewed) ? reviewed.filter((tag): tag is string => typeof tag === "string") : [],
  };
}

/** `staged` with `both` set to `text`, or taken out when `text` is `undefined`. */
function restaged(staged: Staged, both: string, text: string | null | undefined): Staged {
  const copy = new Map(staged);
  if (text === undefined) copy.delete(both);
  else copy.set(both, text);
  return copy;
}

/** Runs `work` with the screen busy, saying a refusal in its own words. */
async function whileBusy(setBusy: (busy: boolean) => void, work: () => Promise<void>): Promise<void> {
  setBusy(true);
  try {
    await work();
  } catch (caught) {
    toast.error(apiMessage(caught));
  } finally {
    setBusy(false);
  }
}

/** The place a value is written at, from the picker's `scope:id`. */
function placeOf(token: string): { scope: SettingScope; scopeId: string } {
  const [scope, scopeId] = token.split(":");
  return { scope: scope as SettingScope, scopeId: scopeId ?? "" };
}

/** The broader places `token` inherits from: none for the chain, the chain for a brand or a group,
 * and for a store the chain, its brand and its active store groups. */
function reachOf(token: string, tenant: string, read: PlacesRead): Reach | null {
  const { scope, scopeId } = placeOf(token);
  if (scope === "SETTING_SCOPE_TENANT") return null;
  if (scope !== "SETTING_SCOPE_STORE") return { tenantId: tenant };
  const same = (id: string) => id.toUpperCase() === scopeId.toUpperCase();
  const store = read.stores.find((row) => same(row.store_id));
  const groupIds = read.groups.filter((group) => group.status === "active" && group.store_ids.some(same)).map((group) => group.group_id);
  const countryCode = read.located.find((entry) => same(entry.store_id))?.country_code ?? null;
  return { tenantId: tenant, brandId: store?.brand_id ?? null, groupIds, countryCode };
}

/** What [`reachOf`] reads: the tenant's stores, groups and each store's published country. */
interface PlacesRead {
  readonly stores: readonly Store[];
  readonly groups: readonly StoreGroup[];
  readonly located: readonly StoreCountry[];
}

/** What `token` inherits of `settingKey` and does not override, merged as the cloud merges it. */
function inheritedAt(
  token: string,
  tenant: string,
  read: Awaited<ReturnType<typeof loadWording>> | null | undefined,
  settingKey: string,
): Inherited {
  const from = reachOf(token, tenant, read ?? { stores: [], groups: [], located: [] });
  return from === null ? {} : inheritedFrom(read?.values ?? [], settingKey, from);
}

/** What the editor lists: whose words, the language, the place, and a search. */
function EditorFilters(props: {
  surface: Surface;
  onSurface: (value: Surface) => void;
  language: string;
  onLanguage: (value: string) => void;
  place: string;
  places: ReadonlyMap<string, string>;
  onPlace: (value: string) => void;
  query: string;
  onQuery: (value: string) => void;
  onlyChanged: boolean;
  onOnlyChanged: (value: boolean) => void;
}) {
  return (
    <div class="grid gap-3 md:grid-cols-2" data-testid="wording-editor">
      <SelectField
        label={t("wording.surface")}
        value={props.surface}
        options={[
          { value: "till", label: t("wording.surface.till") },
          { value: "console", label: t("wording.surface.console") },
        ]}
        onChange={(value) => props.onSurface(value as Surface)}
      />
      <SelectField
        label={t("locale.label")}
        value={props.language}
        options={LOCALES.map((code) => ({ value: code, label: localeName(code) }))}
        onChange={props.onLanguage}
      />
      <Show when={props.surface === "till"} fallback={<p class="text-sm text-ink-muted">{t("wording.consoleIsChain")}</p>}>
        <SelectField
          label={t("wording.place")}
          value={props.place}
          options={[...props.places].map(([value, label]) => ({ value, label }))}
          onChange={props.onPlace}
          hint={t("wording.placeHint")}
        />
      </Show>
      <TextField label={t("wording.search")} value={props.query} onInput={props.onQuery} placeholder={t("wording.searchHint")} />
      <CheckboxField label={t("wording.onlyChanged")} checked={props.onlyChanged} onChange={props.onOnlyChanged} />
    </div>
  );
}

/** Áp dụng and Bỏ, under what would stop the write. */
function ApplyBar(props: { count: number; tooMany: boolean; blocked: boolean; onApply: () => void; onDiscard: () => void }) {
  return (
    <>
      <Show when={props.tooMany}>
        <Banner tone="danger" message={t("wording.tooMany", { max: MAX_TEXTS })} />
      </Show>
      <div class="mt-4 flex flex-wrap items-center gap-2">
        <Button onClick={() => props.onApply()} disabled={props.blocked || props.count === 0 || props.tooMany}>
          {t("wording.apply", { count: props.count })}
        </Button>
        <Button variant="ghost" onClick={() => props.onDiscard()} disabled={props.blocked || props.count === 0}>
          {t("wording.discard")}
        </Button>
      </div>
    </>
  );
}

export function Wording() {
  const read = createAdminResource(loadWording, { scope: "tenant" });
  const [surface, setSurface] = createSignal<Surface>("till");
  const [language, setLanguage] = createSignal<string>("ja");
  const [place, setPlace] = createSignal("");
  const [query, setQuery] = createSignal("");
  const [onlyChanged, setOnlyChanged] = createSignal(false);
  const [staged, setStaged] = createSignal<Staged>(new Map());
  const [busy, setBusy] = createSignal(false);

  const chain = () => `SETTING_SCOPE_TENANT:${tenantId()}`;
  // The console's texts are the chain's alone; the till's may be written at any place.
  const at = () => (surface() === "console" || place() === "" ? chain() : place());
  const placeName = () => read.value()?.places.get(at()) ?? "";
  const values = () => read.value()?.values ?? [];
  const written = () => writtenAt(values(), SETTING[surface()], placeOf(at()));
  const inherited = () => inheritedAt(at(), tenantId(), read.value(), SETTING[surface()]);
  const english = (): Record<string, string> => (surface() === "till" ? (read.value()?.till.en ?? {}) : en);
  const shared = createMemo(() => sharedEnglish(english()));
  const catalogue = () => (surface() === "till" ? (read.value()?.till[language()] ?? {}) : (CONSOLE[language()] ?? {}));
  const rows = createMemo(() =>
    rowsOf({
      language: language(),
      english: english(),
      catalogue: catalogue(),
      here: written(),
      inherited: inherited(),
      shared: shared(),
      staged: staged(),
      query: query(),
      onlyChanged: onlyChanged(),
      limit: LIMIT,
    }),
  );
  const next = () => withStaged(written(), staged());
  const faulty = () =>
    [...staged()].some(([both, text]) => typeof text === "string" && textFault(text, english()[both.slice(both.indexOf(":") + 1)] ?? "") !== null);

  const stage = (key: string, text: string | null | undefined) => setStaged(restaged(staged(), stagedKey(language(), key), text));
  // The same correction for every key sharing the English text: one override per key, staged together.
  const stageAll = (keys: readonly string[], text: string) =>
    setStaged(keys.reduce((into, key) => restaged(into, stagedKey(language(), key), text), staged()));

  const run = (work: () => Promise<void>) => whileBusy(setBusy, work);

  const apply = () =>
    run(async () => {
      const { scope, scopeId } = placeOf(at());
      const value = next();
      if (countTexts(value) === 0) await api.clearSetting(tenantId(), SETTING[surface()], scope, scopeId);
      else await api.putSetting(tenantId(), SETTING[surface()], scope, scopeId, value as Json);
      toast.ok(t("wording.applied", { count: staged().size, where: placeName() }));
      setStaged(new Map());
      await read.refetch();
      if (surface() === "console") await loadChainWording(tenantId());
    });

  const markReviewedNow = (code: string) =>
    run(async () => {
      await api.putSetting(tenantId(), REVIEWED, "SETTING_SCOPE_TENANT", tenantId(), markReviewed(read.value()?.reviewed ?? [], code));
      toast.ok(t("wording.markedReviewed", { language: localeName(code as Locale) }));
      await read.refetch();
      await loadChainWording(tenantId());
    });

  return (
    <div>
      <PageHeader title={t("nav.wording")} description={t("wording.description")} />
      <RequireContext need="tenant">
        <Show when={failureOf(read)}>{(message) => <Banner tone="danger" message={message()} />}</Show>
        <LanguagesCard reviewed={read.value()?.reviewed ?? []} busy={busy()} canWrite onMarkReviewed={(code) => void markReviewedNow(code)} />
        <Card title={t("wording.editTitle")}>
          <EditorFilters
            surface={surface()}
            onSurface={(value) => (setSurface(value), setStaged(new Map()))}
            language={language()}
            onLanguage={setLanguage}
            place={at()}
            places={read.value()?.places ?? new Map<string, string>()}
            onPlace={(value) => (setPlace(value), setStaged(new Map()))}
            query={query()}
            onQuery={setQuery}
            onlyChanged={onlyChanged()}
            onOnlyChanged={setOnlyChanged}
          />
          <WordingRows
            rows={rows()}
            limit={LIMIT}
            placeName={placeName()}
            nameOf={(token) => read.value()?.places.get(token) ?? token}
            disabled={busy()}
            onStage={stage}
            onStageAll={stageAll}
          />
          <ApplyBar
            count={staged().size}
            tooMany={countTexts(next()) > MAX_TEXTS}
            blocked={busy() || faulty()}
            onApply={() => void apply()}
            onDiscard={() => setStaged(new Map())}
          />
        </Card>
      </RequireContext>
    </div>
  );
}
