// The keys of one language at one place: each key's shipped text, the text it shows there and where
// that comes from, and a field to stage HQ's own (ADR-0273). A staged text is checked as it is
// typed — kept arguments, no markup, a sound ICU message — and a key on a screen about tax, an
// invoice or a receipt says that the change is the screen's word only, never the printed one.

import { For, Show } from "solid-js";

import { t } from "../../i18n";
import { Button, TextField } from "../../components/ui";
import { type Row, type TextFault, argumentsOf, isWarned, shownText, textFault } from "../../lib/wording";

function faultText(fault: TextFault, english: string): string {
  switch (fault) {
    case "empty":
      return t("wording.fault.empty");
    case "too_long":
      return t("wording.fault.tooLong", { max: 300 });
    case "markup":
      return t("wording.fault.markup");
    case "not_icu":
      return t("wording.fault.notIcu");
    case "arguments":
      return t("wording.fault.arguments", {
        list: (argumentsOf(english) ?? []).map((name) => `{${name}}`).join(", ") || "—",
      });
  }
}

/** Where the text a key shows comes from, in words. */
function sourceOf(row: Row, placeName: string, inheritedFrom: string): string {
  if (row.staged !== undefined) return t("wording.source.staged");
  if (row.here !== undefined) return t("wording.source.here", { place: placeName });
  if (row.inherited !== undefined) return t("wording.source.inherited", { place: inheritedFrom });
  return t("wording.source.shipped");
}

function WordingRow(props: {
  row: Row;
  placeName: string;
  inheritedFrom: string;
  disabled: boolean;
  onStage: (key: string, text: string | null | undefined) => void;
}) {
  const typed = () => (props.row.staged === undefined ? (props.row.here ?? "") : (props.row.staged ?? ""));
  const fault = () => {
    const staged = props.row.staged;
    return typeof staged === "string" ? textFault(staged, props.row.english) : null;
  };
  return (
    <li class="flex flex-col gap-1 border-b border-line py-3" data-testid="wording-row" data-key={props.row.key}>
      <code class="text-xs text-ink-muted">{props.row.key}</code>
      <p class="text-sm text-ink-muted">
        {t("wording.shipped")}: {props.row.shipped}
      </p>
      <p class="text-sm text-ink">
        {t("wording.shows")}: {shownText(props.row)}{" "}
        <span class="text-xs text-ink-muted">({sourceOf(props.row, props.placeName, props.inheritedFrom)})</span>
      </p>
      <TextField
        label={t("wording.textHere", { place: props.placeName })}
        value={typed()}
        placeholder={props.row.inherited ?? props.row.shipped}
        onInput={(value) => props.onStage(props.row.key, value === (props.row.here ?? "") ? undefined : value === "" ? null : value)}
      />
      <Show when={fault()}>{(found) => <p class="text-sm text-danger">{faultText(found(), props.row.english)}</p>}</Show>
      <Show when={isWarned(props.row.english)}>
        <p class="text-xs text-ink-muted">{t("wording.warnPrinted")}</p>
      </Show>
      <Show when={props.row.here !== undefined && props.row.staged !== null}>
        <div>
          <Button variant="ghost" disabled={props.disabled} onClick={() => props.onStage(props.row.key, null)}>
            {t("wording.revert")}
          </Button>
        </div>
      </Show>
    </li>
  );
}

export function WordingRows(props: {
  rows: readonly Row[];
  limit: number;
  placeName: string;
  inheritedFrom: string;
  disabled: boolean;
  onStage: (key: string, text: string | null | undefined) => void;
}) {
  return (
    <>
      <ul class="flex flex-col" data-testid="wording-rows">
        <For each={props.rows}>
          {(row) => (
            <WordingRow
              row={row}
              placeName={props.placeName}
              inheritedFrom={props.inheritedFrom}
              disabled={props.disabled}
              onStage={props.onStage}
            />
          )}
        </For>
      </ul>
      <Show when={props.rows.length >= props.limit}>
        <p class="mt-2 text-sm text-ink-muted">{t("wording.firstOnly", { count: props.limit })}</p>
      </Show>
      <Show when={props.rows.length === 0}>
        <p class="mt-2 text-sm text-ink-muted">{t("wording.noMatch")}</p>
      </Show>
    </>
  );
}
