// A cell of a grid typed over what was read (`lib/typed-grid.ts`): the input and, where somebody
// else saved another text in it meanwhile, that text under it, tied to the input for a screen reader.

import { createUniqueId, Show } from "solid-js";

import { t } from "../i18n";
import { CellField } from "./ui";

export function GridCell(props: {
  label: string;
  value: string;
  onInput: (value: string, input: HTMLInputElement) => void;
  /** What somebody else saved here, when it is not what is typed. `""` is a cell they emptied. */
  theirs: string | undefined;
  /** The id of the text that says what is wrong with the cell, while it is shown. */
  errorId?: string;
  placeholder?: string;
  class?: string;
}) {
  const noteId = createUniqueId();
  return (
    <>
      <CellField
        label={props.label}
        class={props.class}
        placeholder={props.placeholder}
        value={props.value}
        onInput={props.onInput}
        errorId={props.errorId}
        describedBy={props.theirs === undefined ? undefined : noteId}
      />
      <Show when={props.theirs !== undefined}>
        <p id={noteId} class="mt-1 max-w-40 text-xs text-danger">
          {props.theirs === "" ? t("grid.theyEmptied") : t("grid.theySaved", { value: props.theirs ?? "" })}
        </p>
      </Show>
    </>
  );
}
