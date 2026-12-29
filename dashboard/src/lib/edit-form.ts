// A form over one row that somebody else may change while it is open (ADR-0094).
//
// A refused save used to reload the list and leave the form on the row it had opened, version and
// all, so "check and try again" was refused every time until the form was closed and typed again.
// The form now moves onto the row as it is: a field nobody typed in follows it, a field that was
// typed in keeps what was typed, and the refusal names both, so the next Save is a decision about
// what the other person wrote rather than a blind overwrite of it.

import { t, type MessageKey } from "../i18n";
import type { EntityCrud } from "./entity-crud";

/** One field of a form over a `T`. */
export type FormField<T> = {
  /** Puts what `row` holds in the form. */
  readonly take: (row: T) => void;
  /** Moves the field from `opened` to `now`: `null` when nobody else changed it. */
  readonly move: (opened: T, now: T) => { readonly kept: boolean; readonly said: string } | null;
  /** What the form holds, to tell whether anything was typed. */
  readonly typed: () => unknown;
};

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** The longest text a message repeats; a longer one, or one of several lines, is only named. */
const SAID_MAX = 80;

/** A short text, a number or a switch as it reads; anything else is named without its value. */
export const plain = (value: unknown): string => {
  if (typeof value === "boolean") {
    return t(value ? "settings.on" : "settings.off");
  }
  const text = typeof value === "string" || typeof value === "number" ? String(value) : "";
  return text.length > SAID_MAX || text.includes("\n") ? "" : text;
};

/** A field named `label` (a key, or the words themselves for a name the server gave), held by a signal, read from a row by `of` and said to the operator by `words`. */
export function formField<T, V>(
  label: MessageKey | (() => string),
  typed: () => V,
  set: (value: V) => void,
  of: (row: T) => V,
  words: (value: V) => string = plain,
): FormField<T> {
  return {
    take: (row) => set(of(row)),
    typed,
    move: (opened, now) => {
      const theirs = of(now);
      if (same(of(opened), theirs) || same(typed(), theirs)) {
        return null;
      }
      const kept = !same(typed(), of(opened));
      if (!kept) {
        set(theirs);
      }
      const value = words(theirs);
      const field = typeof label === "function" ? label() : t(label);
      return { kept, said: value === "" ? field : t("form.changedTo", { field, value }) };
    },
  };
}

/** Moves every field from `opened` to `now`, and says what somebody else changed; `""` for nothing. */
export function moveForm<T>(fields: readonly FormField<T>[], opened: T, now: T): string {
  const moved = fields.map((field) => field.move(opened, now)).filter((change) => change !== null);
  const said = (kept: boolean) => moved.filter((change) => change.kept === kept).map((change) => change.said).join(", ");
  const [taken, held] = [said(false), said(true)];
  return [taken && t("form.changedTheirs", { fields: taken }), held && t("form.changedBoth", { fields: held })]
    .filter((sentence) => sentence !== "")
    .join("\n");
}

/** Opens and moves the form `crud` drives. `fields` may be a function, for a form whose fields depend on a choice in it. */
export function createEditForm<T>(crud: EntityCrud<T>, fields: readonly FormField<T>[] | (() => readonly FormField<T>[])) {
  const current = typeof fields === "function" ? fields : () => fields;
  // What the form held when it opened, which is what "nothing typed yet" means.
  let opening = "";
  const holds = () => JSON.stringify(current().map((field) => field.typed()));
  return {
    /** Opens the form on `row`. */
    open: (row: T) => {
      current().forEach((field) => field.take(row));
      opening = holds();
      crud.edit(row);
    },
    /** Opens the form for a new row, once `empty` has put in it what a new one starts from. */
    create: (empty: () => void) => {
      empty();
      opening = holds();
      crud.create();
    },
    /** Whether anything typed would be lost by closing: `FormPanel` asks first. */
    dirty: () => holds() !== opening,
    /**
     * The reload `withStaleReload` asks for: `refetch` reads the rows again, then the open form
     * moves onto the one with the same `id`, and the answer is what changed in it.
     */
    reload: (refetch: () => Promise<unknown>, rows: () => readonly T[] | null | undefined, id: (row: T) => string) => async () => {
      await refetch();
      const opened = crud.subject();
      const now = opened === null ? undefined : rows()?.find((row) => id(row) === id(opened));
      if (opened === null || now === undefined) {
        return "";
      }
      crud.follow(now);
      return crud.mode() === "editing" ? moveForm(current(), opened, now) : "";
    },
  };
}

/** What `createEditForm` answers. */
export type EditForm<T> = ReturnType<typeof createEditForm<T>>;
