// The `receipt.document_templates` setting as the console edits it (ADR-0297 decision 2): named
// templates a print binding can point at by `template_id`, each for one document kind, with header
// and footer lines picked from the tenant's translations.
//
// The value reaches the console as plain JSON (`SETTING_KIND_DOCUMENT_TEMPLATES`), so its shape is
// mirrored here from `pos_proto::receipt::document_templates`, and the register's own check is the
// authority: what this file refuses, the cloud refuses too. This release prints named templates on
// kitchen tickets only.

import type { Json } from "../api/types";
import { KEYS_MAX } from "./receipt-templates";

export const DOCUMENT_TEMPLATES_KIND = "SETTING_KIND_DOCUMENT_TEMPLATES";

/** The setting's key, whose written values the bindings editor offers templates from. */
export const DOCUMENT_TEMPLATES_KEY = "receipt.document_templates";

/** At most this many templates (`DOCUMENT_TEMPLATES_MAX`), each id at most this long. */
export const TEMPLATES_MAX = 64;
export const TEMPLATE_ID_MAX = 64;

/** The largest value the cloud writes, in bytes of its JSON (`DOCUMENT_TEMPLATES_BYTES_MAX`). */
export const DOCUMENT_TEMPLATES_BYTES_MAX = 16 * 1024;

/** The key of the bindings setting, whose written values may name a template. */
export const PRINT_BINDINGS_KEY = "receipt.print_bindings";

/** The document kinds this release prints a named template on (`TEMPLATED_KINDS`). */
export const TEMPLATED_KINDS: readonly string[] = ["PRINT_DOCUMENT_KIND_KITCHEN_TICKET"];

/** One named template, as `pos_proto::receipt::DocumentTemplate` holds it. */
export type NamedTemplate = {
  readonly template_id: string;
  readonly document_kind: string;
  readonly header_keys?: readonly string[];
  readonly footer_keys?: readonly string[];
  readonly [field: string]: unknown;
};

/** The templates a value holds; anything that is not a list holds none. */
export function readNamed(value: Json | undefined): readonly NamedTemplate[] {
  return Array.isArray(value) ? (value as unknown as NamedTemplate[]) : [];
}

/** The value a list of templates is written as. */
export function toValue(templates: readonly NamedTemplate[]): Json {
  return templates as unknown as Json;
}

/** A new kitchen ticket template with no lines, under an id not yet taken. */
export function newTemplate(taken: readonly NamedTemplate[]): NamedTemplate {
  let index = taken.length + 1;
  while (taken.some((named) => named.template_id === `template_${index}`)) index += 1;
  return { template_id: `template_${index}`, document_kind: "PRINT_DOCUMENT_KIND_KITCHEN_TICKET" };
}

/** What is wrong with a list of templates, before any write. */
export type NamedFault =
  | { kind: "too_large"; max: number }
  | { kind: "too_many"; max: number }
  | { kind: "bad_id"; id: string }
  | { kind: "twice"; id: string }
  | { kind: "too_many_keys"; id: string }
  | { kind: "blank_key"; id: string };

const ID = /^[a-z0-9_]+$/;

export function namedFault(templates: readonly NamedTemplate[]): NamedFault | null {
  // The register measures the value's compact JSON in UTF-8 bytes before anything else.
  if (new TextEncoder().encode(JSON.stringify(templates)).length > DOCUMENT_TEMPLATES_BYTES_MAX) {
    return { kind: "too_large", max: DOCUMENT_TEMPLATES_BYTES_MAX };
  }
  if (templates.length > TEMPLATES_MAX) return { kind: "too_many", max: TEMPLATES_MAX };
  for (const [index, named] of templates.entries()) {
    const id = named.template_id;
    if (!ID.test(id) || id.length > TEMPLATE_ID_MAX) return { kind: "bad_id", id };
    if (templates.slice(0, index).some((earlier) => earlier.template_id === id)) return { kind: "twice", id };
    for (const keys of [named.header_keys ?? [], named.footer_keys ?? []]) {
      if (keys.length > KEYS_MAX) return { kind: "too_many_keys", id };
      if (keys.some((key) => key.trim() === "")) return { kind: "blank_key", id };
    }
  }
  return null;
}

/** Whether `value` is a list of templates this console would write. */
export function isNamedTemplates(value: Json | undefined): boolean {
  return Array.isArray(value) && namedFault(readNamed(value)) === null;
}

/** The ids of the templates for `kind` written at any scope, each once and sorted. */
export function templateIdsFor(
  written: readonly { readonly setting_key: string; readonly value: unknown }[],
  kind: string,
): readonly string[] {
  const ids = written
    .filter((setting) => setting.setting_key === DOCUMENT_TEMPLATES_KEY)
    .flatMap((setting) => readNamed(setting.value as Json))
    .filter((named) => named.document_kind === kind)
    .map((named) => named.template_id);
  return [...new Set(ids)].sort();
}

/** The template ids the print bindings written at any scope name, each once. */
export function boundTemplateIds(
  written: readonly { readonly setting_key: string; readonly value: unknown }[],
): ReadonlySet<string> {
  const ids = written
    .filter((setting) => setting.setting_key === PRINT_BINDINGS_KEY && Array.isArray(setting.value))
    .flatMap((setting) => setting.value as readonly { readonly template_id?: unknown }[])
    .map((binding) => binding.template_id)
    .filter((id): id is string => typeof id === "string");
  return new Set(ids);
}

/**
 * The ids a binding still names that were among `opened`, the templates the editor opened with, and
 * are not among `current`: removed or renamed, sorted. Such a binding prints the document's own
 * lines once the change is saved, so the editor warns before it is.
 */
export function stillNamed(
  opened: readonly NamedTemplate[],
  current: readonly NamedTemplate[],
  bound: ReadonlySet<string>,
): readonly string[] {
  const kept = new Set(current.map((named) => named.template_id));
  const gone = opened.map((named) => named.template_id).filter((id) => bound.has(id) && !kept.has(id));
  return [...new Set(gone)].sort();
}
