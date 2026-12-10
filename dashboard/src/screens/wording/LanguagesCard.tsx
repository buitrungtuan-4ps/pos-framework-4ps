// The languages the console and the till speak, each with whether its catalogue is an AI draft
// and HQ's "Đánh dấu đã duyệt" (ADR-0273 decisions 1 and 3). Marking a language reviewed writes
// the chain's `wording.reviewed_languages`, so both language pickers stop labelling it.

import { For, Show } from "solid-js";

import { AI_DRAFTED, LOCALES, localeName, t } from "../../i18n";
import { Button, Card, StatusBadge } from "../../components/ui";
import { showsAiLabel } from "../../lib/wording";

export function LanguagesCard(props: {
  reviewed: readonly string[];
  busy: boolean;
  canWrite: boolean;
  onMarkReviewed: (code: string) => void;
}) {
  return (
    <Card title={t("wording.languagesTitle")}>
      <p class="text-sm text-ink-muted">{t("wording.languagesHint")}</p>
      <ul class="mt-3 flex flex-col gap-2" data-testid="wording-languages">
        <For each={LOCALES}>
          {(code) => (
            <li class="flex flex-wrap items-center gap-2">
              <span class="min-w-32 font-medium text-ink">{localeName(code)}</span>
              <Show
                when={showsAiLabel(code, AI_DRAFTED, props.reviewed)}
                fallback={
                  <Show when={AI_DRAFTED.includes(code)}>
                    <StatusBadge label={t("wording.reviewed")} tone="active" />
                  </Show>
                }
              >
                <StatusBadge label={t("language.ai_draft")} tone="neutral" />
                <Show when={props.canWrite}>
                  <Button variant="secondary" disabled={props.busy} onClick={() => props.onMarkReviewed(code)}>
                    {t("wording.markReviewed")}
                  </Button>
                </Show>
              </Show>
            </li>
          )}
        </For>
      </ul>
    </Card>
  );
}
