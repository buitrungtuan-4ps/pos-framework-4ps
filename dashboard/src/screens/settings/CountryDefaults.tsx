// On the Country scope of Shared settings: write the country's pack values for the tenant, after a
// preview of what would be written and which stores it reaches
// ([ADR-0318](../../../../docs/adr/0318-a-setting-may-be-written-for-a-country-the-stores-published-country.md)
// decision 8). A value written at a country changes every store already open there, so it is never
// done without that preview.

import { createSignal, Show } from "solid-js";

import { applyCountryDefaults } from "../../api/country-scope";
import type { CountryDefaultsReport } from "../../api/schemas";
import { t, tFromServer } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { countryName } from "../../lib/setting-source";
import { Button } from "../../components/ui";
import { ConfirmDialog } from "../../components/kit";
import { toast } from "../../components/Toast";

/** The country chosen, and how the screen writes: `apply` runs the real write through its report. */
export interface CountryDefaultsProps {
    readonly tenant: string;
    readonly country: string;
    readonly busy: boolean;
    readonly apply: () => void;
}

/** The action, its one-line hint and, once previewed, its confirmation. */
export function CountryDefaults(props: CountryDefaultsProps) {
    const [preview, setPreview] = createSignal<CountryDefaultsReport | null>(
        null,
    );
    const [reading, setReading] = createSignal(false);
    const name = () => countryName(props.country);
    const open = () => {
        setReading(true);
        applyCountryDefaults(props.tenant, props.country, true)
            .then(setPreview, (caught: unknown) =>
                toast.error(apiMessage(caught)),
            )
            .finally(() => setReading(false));
    };
    const list = () =>
        (preview()?.applied ?? [])
            .map((key) => tFromServer(`settings.item.${key}.title`, key))
            .join("; ");
    return (
        <div class="flex flex-col gap-1 border-t border-line pt-3">
            <div>
                <Button
                    variant="secondary"
                    disabled={props.busy || reading()}
                    onClick={open}
                >
                    {t("settings.countryDefaults", { country: name() })}
                </Button>
            </div>
            <p class="text-sm text-ink-muted">
                {t("settings.countryDefaultsHint")}
            </p>
            <Show when={preview()}>
                {(shown) => (
                    <ConfirmDialog
                        open
                        title={t("settings.countryDefaultsConfirmTitle", {
                            country: name(),
                        })}
                        message={
                            shown().applied.length === 0
                                ? t("settings.countryDefaultsNone", {
                                      country: name(),
                                  })
                                : t("settings.countryDefaultsConfirmBody", {
                                      country: name(),
                                      count: shown().reached_store_ids.length,
                                      list: list(),
                                  })
                        }
                        confirmLabel={t("settings.countryDefaultsApply")}
                        cancelLabel={t("action.cancel")}
                        closeLabel={t("action.close")}
                        busy={props.busy}
                        onConfirm={() => {
                            const anything = shown().applied.length > 0;
                            setPreview(null);
                            if (anything) props.apply();
                        }}
                        onCancel={() => setPreview(null)}
                    />
                )}
            </Show>
        </div>
    );
}
