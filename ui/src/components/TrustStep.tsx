import { For, Show } from "solid-js";

import { t } from "../i18n";
import { rootDownloadUrl } from "../lib/store-lan-tls";

// "Trust this store" (ADR-0281 decision 3), drawn on the pairing screen before the code: the root's
// fingerprint to compare with POS Console → Devices, the two downloads, each platform's steps, and
// the ways on. What happens on each button is the pairing screen's; this only draws. Ids for the
// replay harness, as for the pairing screen's code entry.
export function TrustStep(props: {
  fingerprint: string | null;
  required: boolean;
  error: string | null;
  onCheck: (managed: boolean) => void;
}) {
  return (
    <div id="pair-trust">
      <p class="font-semibold">{t("pair.trust.title")}</p>
      <p class="mt-1 text-ink-muted">{t("pair.trust.hint")}</p>
      <p class="mt-3 text-ink-muted">{t("pair.trust.fingerprint")}</p>
      <p id="pair-trust-fingerprint" class="mt-1 break-all rounded-token border border-line bg-surface p-3 font-mono text-sm">
        {props.fingerprint ?? t("pair.trust.fingerprint_missing")}
      </p>
      <p class="mt-1 text-ink-muted">{t("pair.trust.compare")}</p>
      <div class="mt-3 grid gap-3 tablet:grid-cols-2">
        <section class="rounded-token border border-line bg-surface p-3">
          <p class="font-semibold">{t("pair.trust.android")}</p>
          <a id="pair-trust-android" class="mt-2 inline-block underline" href={rootDownloadUrl("der")} download="pos-store-lan-root.crt">
            {t("pair.trust.download_certificate")}
          </a>
          <ol class="mt-2 list-decimal ps-5 text-ink-muted">
            <For each={["pair.trust.android_1", "pair.trust.android_2", "pair.trust.android_3"] as const}>{(key) => <li>{t(key)}</li>}</For>
          </ol>
        </section>
        <section class="rounded-token border border-line bg-surface p-3">
          <p class="font-semibold">{t("pair.trust.ios")}</p>
          <a id="pair-trust-ios" class="mt-2 inline-block underline" href={rootDownloadUrl("mobileconfig")}>
            {t("pair.trust.download_profile")}
          </a>
          <ol class="mt-2 list-decimal ps-5 text-ink-muted">
            <For each={["pair.trust.ios_1", "pair.trust.ios_2", "pair.trust.ios_3"] as const}>{(key) => <li>{t(key)}</li>}</For>
          </ol>
        </section>
      </div>
      <Show when={props.error}>
        {(message) => (
          <p class="mt-3 rounded-token border border-danger px-3 py-2 text-danger" role="alert">
            {message()}
          </p>
        )}
      </Show>
      <button
        id="pair-trust-check"
        type="button"
        class="mt-3 min-h-touch w-full rounded-token bg-primary font-semibold text-primary-ink"
        onClick={() => props.onCheck(false)}
      >
        {t("pair.trust.installed")}
      </button>
      <button
        id="pair-trust-managed"
        type="button"
        class="mt-3 min-h-touch w-full rounded-token border border-line font-semibold"
        onClick={() => props.onCheck(true)}
      >
        {t("pair.trust.managed")}
      </button>
      <p class="mt-1 text-ink-muted">{t(props.required ? "pair.trust.managed_hint_required" : "pair.trust.managed_hint")}</p>
    </div>
  );
}
