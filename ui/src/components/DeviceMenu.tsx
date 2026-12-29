// The device menu: this device's own preferences, the language, the theme and the text size, behind
// one button.
//
// They used to be two buttons in the status bar on every screen, about 200 px of a terminal's
// header spent on something a till sets once (step 0.9 of the UI plan, `docs/ui-ux.md` §1). Now
// one button opens a row under the bar that holds both, on every device class and before anyone
// has signed in, since the first person to sign in may want them. A disclosure, not an overlay: the
// row pushes the screen down while it is open rather than covering it, so nothing it opens over can
// be tapped through by mistake.
//
// The open state is the module's, because the button sits in the bar and the row under it, and
// the two are siblings rather than parent and child.

import { Show, createEffect, createSignal } from "solid-js";

import { Button } from "../../../packages/ui-kit/src/Button";
import {
  type MessageKey,
  dismissLanguageUnavailable,
  isAiDrafted,
  isReviewed,
  languageLoading,
  languageUnavailable,
  locale,
  localeName,
  nextLocale,
  setLocale,
  t,
} from "../i18n";
import { type TextScale, nextTextScale, setTextScale, textScale } from "../lib/text-scale";
import { chooseTheme, drawnDark } from "../lib/theme";

// What the text size button says: the step it switches to, as the theme button names the theme it
// switches to.
const TEXT_SCALE_LABELS: Readonly<Record<TextScale, MessageKey>> = {
  standard: "status.text_standard",
  large: "status.text_large",
  largest: "status.text_largest",
};

const [open, setOpen] = createSignal(false);

const control =
  "min-h-touch shrink-0 whitespace-nowrap rounded-token border border-line px-3 text-ink focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus";

/** The bar's button that opens and closes the device menu. */
export function DeviceMenuButton() {
  return (
    <button
      type="button"
      class={`${control} inline-flex min-w-touch items-center justify-center`}
      aria-label={t("status.device_menu")}
      aria-expanded={open()}
      aria-controls="device-menu"
      data-outcome="device-menu-button"
      onClick={() => setOpen(!open())}
    >
      <svg class="size-5" viewBox="0 0 20 20" fill="none" aria-hidden="true">
        <path
          d="M10 12.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5ZM16.2 11.6l1.3 1-1.6 2.8-1.6-.6a6 6 0 0 1-1.6.9L12.5 17.5h-3.2l-.3-1.8a6 6 0 0 1-1.6-.9l-1.6.6-1.6-2.8 1.3-1a6 6 0 0 1 0-1.8l-1.3-1 1.6-2.8 1.6.6a6 6 0 0 1 1.6-.9l.3-1.8h3.2l.3 1.8a6 6 0 0 1 1.6.9l1.6-.6 1.6 2.8-1.3 1a6 6 0 0 1 0 1.8Z"
          stroke="currentColor"
          stroke-width="1.5"
          stroke-linejoin="round"
        />
      </svg>
    </button>
  );
}

/**
 * The device's own text size (step 3.9): a display preference kept on this device, not a store
 * setting (`../lib/text-scale.ts` says why). It names the step it switches to.
 */
function TextScaleButton() {
  return (
    <button
      type="button"
      class={control}
      data-text-scale={textScale()}
      onClick={() => setTextScale(nextTextScale(textScale()))}
    >
      {t(TEXT_SCALE_LABELS[nextTextScale(textScale())])}
    </button>
  );
}

/**
 * The language button. It names the language it switches to, in that language (ADR-0273 decision
 * 1). While a catalogue not yet fetched loads it says so and takes no second tap; the load is
 * bounded (`LANGUAGE_LOAD_WITHIN_MS`), and one that fails leaves the language and a notice.
 */
function LanguageButton() {
  const shown = () => (languageLoading() === null ? localeName(nextLocale(locale())) : t("language.loading"));
  return (
    <button
      type="button"
      class={control}
      // The words on the button are in its name, so saying them to a voice control presses it (WCAG 2.5.3).
      aria-label={`${t("status.language")}: ${shown()}`}
      aria-busy={languageLoading() !== null}
      disabled={languageLoading() !== null}
      data-outcome="language-button"
      onClick={() => void setLocale(nextLocale(locale()))}
    >
      {shown()}
    </button>
  );
}

/** The row the button opens, under the status bar: the language, the theme and the text size. */
export function DeviceMenuPanel() {
  // Read each time the row opens: a kitchen board draws dark whatever the device chose.
  const [dark, setDark] = createSignal(false);
  createEffect(() => void (open() && setDark(drawnDark())));
  const cycleTheme = () => {
    chooseTheme(dark() ? "light" : "dark");
    setDark(!dark());
  };
  return (
    <Show when={open()}>
      <section
        id="device-menu"
        class="flex flex-wrap items-center gap-2 border-b border-line bg-surface px-4 py-2 text-sm"
        aria-label={t("status.device_menu")}
        data-outcome="device-menu"
      >
        {/* Beside an AI-drafted language while it is shown, the menu says so (ADR-0273). */}
        <LanguageButton />
        <Show when={isAiDrafted(locale()) && !isReviewed(locale())}>
          <span
            class="shrink-0 whitespace-nowrap rounded-token border border-line px-2 text-xs text-ink-muted"
            title={t("language.ai_draft")}
            data-testid="ai-draft-label"
          >
            {t("language.ai_draft_short")}
          </span>
        </Show>
        <button
          type="button"
          class={control}
          onClick={cycleTheme}
        >
          {t(dark() ? "status.theme_light" : "status.theme_dark")}
        </button>
        <TextScaleButton />
      </section>
    </Show>
  );
}

/**
 * Says that a language could not be loaded and the till kept the one it shows (step 6.1): a store
 * offline before the catalogue was fetched, or an OTA that replaced the files under a running page.
 * Above every screen, because the till may have meant to start in that language. OK clears it, and
 * so does the next language shown.
 */
export function LanguageNotice() {
  return (
    <Show when={languageUnavailable()}>
      {(code) => (
        <div
          role="status"
          class="flex flex-wrap items-center gap-3 border-b border-line border-s-4 border-s-awaiting bg-surface-raised px-4 py-2"
          data-outcome="language-unavailable"
        >
          <p class="min-w-0 flex-1 text-sm font-semibold text-ink">
            {t("language.unavailable", { language: localeName(code()) })}
          </p>
          <Button onClick={dismissLanguageUnavailable}>{t("common.dismiss")}</Button>
        </div>
      )}
    </Show>
  );
}
