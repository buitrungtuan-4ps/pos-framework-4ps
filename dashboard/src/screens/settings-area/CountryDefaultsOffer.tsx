// "N country defaults not set — Fill" in the Store profile group (step 4.9): the settings the
// store's country pack gives a store (ADR-0183) that no scope sets for this one. Derived, not a
// one-shot trigger: counted from what the store runs every time the group is drawn, so a fill a
// locale apply could not finish, or one never made because the store had its country before the
// pack had the setting, is offered until it is done. Fill is the same fill a locale apply makes
// (`fillPackSettings`): only unset values, saved with `publish: false`, then one settings publish.
// After a partial failure what was saved is set, so the count drops to what is left and Fill
// retries only that.

import { createResource, createSignal, Show } from "solid-js";

import type { Country } from "../../api/schemas";
import { toast } from "../../components/Toast";
import { Banner, Button } from "../../components/ui";
import { t } from "../../i18n";
import { mayApplyScope, notePendingChange } from "../../lib/apply-scope";
import {
  fillPackSettings, fillSettings, PACK_CALLS, type PackFillApi, settingName, toastPackOutcome,
} from "../../lib/country-pack";
import { apiMessage } from "../../lib/errors";

export function CountryDefaultsOffer(props: {
  tenant: string;
  store: string;
  /** The pack of the country the store runs, or `undefined` when it runs none or the pack is unknown. */
  country: Country | undefined;
  calls?: PackFillApi;
}) {
  const calls = () => props.calls ?? PACK_CALLS;
  const [failure, setFailure] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const asked = () => {
    const country = props.country;
    return country && country.setting_defaults.length > 0 && mayApplyScope()
      ? { tenant: props.tenant, store: props.store, country }
      : null;
  };
  // A read that fails offers nothing: the offer is a courtesy, never a blocker.
  const [unset, { refetch }] = createResource(asked, async (ask) => {
    try {
      return fillSettings(ask.country.setting_defaults, await calls().effectiveSettings(ask.tenant, ask.store)).filled;
    } catch {
      return [];
    }
  });
  const fill = async (country: Country) => {
    setFailure("");
    setBusy(true);
    try {
      toastPackOutcome({ country, fill: await fillPackSettings(calls(), props.tenant, props.store, country) });
    } catch (caught) {
      setFailure(apiMessage(caught));
      toast.error(apiMessage(caught));
    } finally {
      setBusy(false);
      notePendingChange();
      void refetch();
    }
  };
  const names = () => (unset() ?? []).map(settingName).join(", ");
  return (
    <Show when={(unset()?.length ?? 0) > 0 && props.country}>
      {(country) => (
        <div class="grid gap-2 rounded-token border border-line bg-surface-raised p-3" data-country-defaults>
          <p class="text-sm font-medium text-ink">{t("storeSettings.packOffer", { count: unset()?.length ?? 0 })}</p>
          <p class="text-sm text-ink-muted">
            {t("storeSettings.packOfferHint", { country: country().display_name, settings: names() })}
          </p>
          <Show when={failure()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <div>
            <Button variant="secondary" size="sm" disabled={busy()} onClick={() => void fill(country())} data-step="fillCountryDefaults">
              {t("storeSettings.packOfferFill")}
            </Button>
          </div>
        </div>
      )}
    </Show>
  );
}
