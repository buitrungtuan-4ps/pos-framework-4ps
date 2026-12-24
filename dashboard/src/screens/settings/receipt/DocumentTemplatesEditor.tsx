// The editor for `receipt.document_templates` (ADR-0297 decision 2), which the settings screen draws
// for a setting of that kind: one card per named template, its id, the document it is for, and its
// header and footer lines picked from the tenant's translations, as a receipt template's are. This
// release prints named templates on kitchen tickets only. Writing needs
// `console.print_templates.manage`; without it the cards are shown read-only with what is missing.
// Removing or renaming a template a print binding still names is warned of before it is saved.
// Nothing here is personal data.

import { createMemo, createResource, Index, Show, untrack } from "solid-js";

import { api } from "../../../api/client";
import type { Json } from "../../../api/types";
import { Button, TextField } from "../../../components/ui";
import { t, tFromServer } from "../../../i18n";
import { actingAdmin } from "../../../state/session";
import {
  boundTemplateIds,
  type NamedFault,
  type NamedTemplate,
  namedFault,
  newTemplate,
  readNamed,
  stillNamed,
  TEMPLATE_ID_MAX,
  toValue,
} from "../../../lib/document-templates";
import type { ReceiptTemplate } from "../../../lib/receipt-templates";
import { englishKeys, KeyLines } from "./ReceiptTemplatesEditor";

/** The permission a write needs beyond `console.config.publish` (ADR-0297 decision 6). */
export const PRINT_TEMPLATES_PERMISSION = "console.print_templates.manage";

/** The roles the cloud's catalogue grants it: Owner and Admin, not Ops. */
const TEMPLATE_AUTHORS: ReadonlySet<string> = new Set(["owner", "admin"]);

/** Whether the signed-in person holds the permission. */
export function mayAuthorTemplates(): boolean {
  const role = actingAdmin()?.role;
  return role !== undefined && TEMPLATE_AUTHORS.has(role);
}

function faultText(fault: NamedFault): string {
  switch (fault.kind) {
    case "too_large":
      return t("settings.namedTemplates.fault.tooLarge", { max: fault.max });
    case "too_many":
      return t("settings.namedTemplates.fault.tooMany", { max: fault.max });
    case "bad_id":
      return t("settings.namedTemplates.fault.badId", { id: fault.id, max: TEMPLATE_ID_MAX });
    case "twice":
      return t("settings.namedTemplates.fault.twice", { id: fault.id });
    case "too_many_keys":
      return t("settings.namedTemplates.fault.tooManyKeys", { id: fault.id });
    case "blank_key":
      return t("settings.namedTemplates.fault.blankKey", { id: fault.id });
  }
}

export function DocumentTemplatesEditor(props: {
  tenantId: string;
  value: Json | undefined;
  disabled: boolean;
  onChange: (value: Json) => void;
}) {
  const [english] = createResource(() => props.tenantId, englishKeys);
  const suggestions = createMemo(() => [...(english.error ? [] : (english() ?? []))].sort().map((value) => ({ value })));
  const templates = () => readNamed(props.value);
  // What the editor opened with, so removing or renaming an id a binding names can be warned of.
  const opened = untrack(templates);
  const [written] = createResource(() => props.tenantId, (tenant) => api.listSettingValues(tenant));
  const orphaned = createMemo(() =>
    stillNamed(opened, templates(), boundTemplateIds(written.error ? [] : (written() ?? []))),
  );
  const disabled = () => props.disabled || !mayAuthorTemplates();
  const write = (next: readonly NamedTemplate[]) => {
    if (!disabled()) props.onChange(toValue(next));
  };
  const set = (index: number, named: NamedTemplate) =>
    write(templates().map((row, at) => (at === index ? named : row)));
  const kindLabel = (token: string) => tFromServer(`settings.value.${token}`, token);

  return (
    <div class="flex flex-col gap-3" data-editor="document-templates">
      <Show when={!mayAuthorTemplates()}>
        <p class="text-sm text-ink-muted">
          {t("errors.youNeed", {
            permission: tFromServer(`permission.${PRINT_TEMPLATES_PERMISSION}`, PRINT_TEMPLATES_PERMISSION),
          })}
        </p>
      </Show>
      <Show when={templates().length === 0}>
        <p class="text-sm text-ink-muted">{t("settings.namedTemplates.none")}</p>
      </Show>
      <Index each={templates()}>
        {(named, index) => (
          <div class="flex flex-col gap-3 rounded-token border border-line p-3">
            <TextField label={t("settings.namedTemplates.id")} value={named().template_id} disabled={disabled()}
              hint={t("settings.namedTemplates.idHint", { document: kindLabel(named().document_kind) })}
              onInput={(template_id) => set(index, { ...named(), template_id })} />
            <KeyLines part="header_keys" template={named() as ReceiptTemplate} suggestions={suggestions()}
              disabled={disabled()} onChange={(next) => set(index, next as NamedTemplate)} />
            <KeyLines part="footer_keys" template={named() as ReceiptTemplate} suggestions={suggestions()}
              disabled={disabled()} onChange={(next) => set(index, next as NamedTemplate)} />
            <div>
              <Button variant="danger-ghost" disabled={disabled()}
                onClick={() => write(templates().filter((_, at) => at !== index))}>
                {t("settings.namedTemplates.remove")}
              </Button>
            </div>
          </div>
        )}
      </Index>
      <Show when={english.error}>
        <p class="text-sm text-ink-muted">{t("settings.receipt.gridUnread")}</p>
      </Show>
      <Show when={orphaned().length > 0}>
        <p class="text-sm text-danger" role="status">
          {t("settings.namedTemplates.stillNamed", { ids: orphaned().join(", ") })}
        </p>
      </Show>
      <Show when={namedFault(templates())}>
        {(found) => <p class="text-sm text-danger" role="alert">{faultText(found())}</p>}
      </Show>
      <div>
        <Button variant="secondary" disabled={disabled()} onClick={() => write([...templates(), newTemplate(templates())])}>
          {t("settings.namedTemplates.add")}
        </Button>
      </div>
    </div>
  );
}
