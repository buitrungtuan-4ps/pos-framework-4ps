// The reason-code authoring screen (ADR-0115, roadmap B2.2), on the authoring kit
// ([ADR-0121](../../../docs/adr/0121-one-way-to-author-an-entity.md)). An operator authors
// the tenant's managed list — the handle a report groups by, the name staff read on the picker, in
// each language, and the actions it may be cited for — and the till then refuses a void, discount,
// comp, refund, drawer opening, staff rejection, cash movement or stock correction that does not
// cite one of them. `docs/pos-spec.md` §11 item 2 makes this a fraud control, so the screen leads
// with **retire** and puts delete behind a type-to-confirm: a historic `sales.order_line.voided`
// names the id forever, and a deleted row turns that event's reason into an unreadable ULID.
//
// Everything here is reference data — a code, a name, and the actions it applies to. No customer or
// employee identifier passes through this screen.

import { createSignal, For, Show } from "solid-js";

import { api } from "../api/client";
import type { ReasonCode, ReasonCodeInput } from "../api/schemas";
import { REASON_ACTIONS, type KnownReasonAction } from "../lib/reason-actions";
import { tokenLabel } from "../lib/tokens";
import { type Locale, LOCALES, localeName, type MessageKey, t } from "../i18n";
import { apiMessage, withStaleReload } from "../lib/errors";
import { createAdminResource, failureOf } from "../lib/resource";
import { RequireContext } from "../lib/scoped";
import { describePublish, previewNode } from "../lib/publish-copy";
import { lastEditedMs, usePublishedNodes } from "../lib/published";
import { storeId, storeName, tenantId } from "../state/session";
import {
  Banner,
  Button,
  Card,
  CheckboxField,
  PageHeader,
  StatusBadge,
  TextField,
} from "../components/ui";
import {
  type Column,
  ConfirmDialog,
  DataTable,
  EmptyState,
  FormPanel,
  PublishBar,
  RowActions,
} from "../components/kit";
import { createEditForm, formField } from "../lib/edit-form";
import { useEntityCrud } from "../lib/entity-crud";
import { toast } from "../components/Toast";
import { technicalColumn } from "../components/technical-column";

/** The action tokens mapped to their labels, so the picker names the act rather than the token. */
const ACTION_LABEL: Record<KnownReasonAction, MessageKey> = {
  REASON_ACTION_VOID_LINE: "reasonCodes.action.voidLine",
  REASON_ACTION_VOID_BILL: "reasonCodes.action.voidBill",
  REASON_ACTION_DISCOUNT: "reasonCodes.action.discount",
  REASON_ACTION_COMP: "reasonCodes.action.comp",
  REASON_ACTION_REFUND: "reasonCodes.action.refund",
  REASON_ACTION_DRAWER_OPEN: "reasonCodes.action.drawerOpen",
  REASON_ACTION_REJECT_ORDER: "reasonCodes.action.rejectOrder",
  REASON_ACTION_CASH_PAID_IN: "reasonCodes.action.cashPaidIn",
  REASON_ACTION_CASH_PAID_OUT: "reasonCodes.action.cashPaidOut",
  REASON_ACTION_STOCK_ADJUSTMENT: "reasonCodes.action.stockAdjustment",
  REASON_ACTION_STOCK_WASTE: "reasonCodes.action.stockWaste",
  REASON_ACTION_WAIVE_FEE: "reasonCodes.action.waiveFee",
  REASON_ACTION_CASH_VARIANCE: "reasonCodes.action.cashVariance",
  REASON_ACTION_CASH_DROPPED: "reasonCodes.action.cashDropped",
  REASON_ACTION_PRICE_OVERRIDE: "reasonCodes.action.priceOverride",
  REASON_ACTION_CLOSE_ORDER: "reasonCodes.action.closeOrder",
};

/** The languages a name is translated into: English is the reason's own name and the fallback. */
const TRANSLATED = LOCALES.filter((code) => code !== "en");

/** What is stored with what was typed over it: a language the form has no field for is kept, and a cleared one goes. */
function translatedNames(stored: Readonly<Record<string, string>> | undefined, typed: Readonly<Record<string, string>>): Record<string, string> {
  const names = Object.entries({ ...stored, ...typed }).map(([code, name]) => [code, name.trim()] as const);
  return Object.fromEntries(names.filter(([, name]) => name !== ""));
}

type Names = Readonly<Record<string, string>>;

/** The form's field for the name in one language. */
const nameField = (code: Locale, names: () => Names, set: (code: string, name: string) => void) =>
  formField<ReasonCode, string>(
    () => t("common.nameIn", { language: localeName(code) }),
    () => names()[code] ?? "",
    (name) => set(code, name),
    (row) => row.display_name_translations?.[code] ?? "",
  );

/** One field per language the name is translated into. */
function TranslatedNameFields(props: { names: Names; onChange: (code: string, name: string) => void }) {
  return (
    <>
      <For each={TRANSLATED}>
        {(code) => (
          <TextField
            label={t("common.nameIn", { language: localeName(code) })}
            value={props.names[code] ?? ""}
            onInput={(name) => props.onChange(code, name)}
          />
        )}
      </For>
      <p class="text-sm text-ink-muted">{t("reasonCodes.nameInHint")}</p>
    </>
  );
}

export function ReasonCodes() {
  // The tenant's authored list. Tenant-scoped, so the read never runs with an empty context (F0).
  const codes = createAdminResource((tenant) => api.listReasonCodes(tenant), { scope: "tenant" });
  const rows = () => codes.value();
  // When this list was last edited, from the rows themselves — the newest `updated_at_ms` across
  // the collection the node is compiled from. It survives a reload, which the within-session
  // signal this replaces did not: an operator who edited yesterday and came back today was told
  // the store was up to date.
  const lastEdited = () => lastEditedMs(codes.value());
  const published = usePublishedNodes();

  // Three independent lifecycles, so publishing does not disable the editor and retiring one row
  // does not grey out the rest of the table (ADR-0121 §3). The editor's subject is the whole row,
  // which is how the version an update is conditional on (ADR-0095) travels with the id rather than
  // in a second signal that could drift out of step with it.
  const editor = useEntityCrud<ReasonCode>();
  const deletion = useEntityCrud<ReasonCode>();
  const publishing = useEntityCrud<never>();
  // Which row's standing is being flipped, so one slow retire disables that row's button only.
  const [flipping, setFlipping] = createSignal("");
  const [code, setCode] = createSignal("");
  const [name, setName] = createSignal("");
  // The names in the other languages, by language. English is the name itself.
  const [names, setNames] = createSignal<Names>({});
  const nameIn = (code: string, name: string) => setNames((held) => ({ ...held, [code]: name }));
  // An action a newer cloud sent is an open token this console cannot label; it is kept on save.
  const [actions, setActions] = createSignal<string[]>([]);
  const [active, setActive] = createSignal(true);
  // What the last publish reported: the acts this store can no longer record, because the list it
  // now holds offers no reason for them. Empty is the healthy answer; null means it has not run.
  const [uncovered, setUncovered] = createSignal<string[] | null>(null);

  // A conditional write can be refused because somebody else saved first (ADR-0094's `412`). Every
  // edit here sends an `etag`, so the screen invites that refusal and owes the reader a sentence
  // naming what changed plus a reload; `withStaleReload` does both and hands the refusal back for
  // `run` to keep beside the form.
  const form = createEditForm(editor, [
    formField<ReasonCode, string>("reasonCodes.code", code, setCode, (row) => row.code),
    formField<ReasonCode, string>("reasonCodes.name", name, setName, (row) => row.display_name),
    ...TRANSLATED.map((code) => nameField(code, names, nameIn)),
    formField<ReasonCode, string[]>("reasonCodes.appliesTo", actions, setActions, (row) => [...(row.applies_to ?? [])]),
    formField<ReasonCode, boolean>("reasonCodes.activeLabel", active, setActive, (row) => row.active ?? true),
  ]);
  const conditional = <T,>(write: () => Promise<T>) =>
    withStaleReload(write, form.reload(codes.refetch, rows, (row) => row.id), t("reasonCodes.stale"));

  const openCreate = () =>
    form.create(() => {
      setCode("");
      setName("");
      setNames({});
      setActions([]);
      setActive(true);
    });

  const toggleAction = (action: string, on: boolean) => {
    setActions((prev) =>
      on ? (prev.includes(action) ? prev : [...prev, action]) : prev.filter((a) => a !== action),
    );
  };

  const save = () => {
    const handle = code().trim();
    const label = name().trim();
    if (!handle || !label) {
      editor.refuse(t("reasonCodes.codeAndNameRequired"));
      return;
    }
    // The server refuses this too; refusing here names the field while the operator is still in the
    // form, rather than after a round trip. It goes through `refuse` rather than the page banner so
    // the sentence lands *inside* the form the operator is looking at (ADR-0121 §4).
    if (actions().length === 0) {
      editor.refuse(t("reasonCodes.actionRequired"));
      return;
    }
    const target = editor.subject();
    const input: ReasonCodeInput = {
      code: handle,
      display_name: label,
      display_name_translations: translatedNames(target?.display_name_translations, names()),
      applies_to: actions(),
      active: active(),
    };
    void editor
      .run(() =>
        conditional(() =>
          target
            ? api.updateReasonCode(tenantId(), target.id, target.etag, input)
            : api.createReasonCode(tenantId(), input),
        ),
      )
      .then((saved) => {
        if (saved) {
          toast.ok(t("reasonCodes.saved"));
          void codes.refetch();
        }
      });
  };

  /** Retire or restore in place: `active` is a field, so it goes through the same version check. */
  const setStanding = async (row: ReasonCode, standing: boolean) => {
    setFlipping(row.id);
    try {
      await conditional(() =>
        api.updateReasonCode(tenantId(), row.id, row.etag, {
          code: row.code,
          display_name: row.display_name,
          display_name_translations: row.display_name_translations ?? {},
          applies_to: row.applies_to,
          active: standing,
        }),
      );
      toast.ok(standing ? t("reasonCodes.restored") : t("reasonCodes.retired"));
      await codes.refetch();
    } catch (caught) {
      toast.error(apiMessage(caught));
    } finally {
      setFlipping("");
    }
  };

  const remove = () => {
    const row = deletion.subject();
    if (!row) {
      return;
    }
    void deletion.run(() => api.deleteReasonCode(tenantId(), row.id)).then((deleted) => {
      if (deleted) {
        toast.ok(t("reasonCodes.deleted"));
        void codes.refetch();
      } else {
        // The confirm stays open carrying the refusal; a page banner would say it twice.
        toast.error(deletion.error());
      }
    });
  };


  // Push the authored list onto the store in context.
  const publish = () => {
    void publishing
      .run(async () => {
        const result = await api.publishReasonCodes(tenantId(), storeId());
        setUncovered(result.uncovered_actions);
        toast.ok(t("reasonCodes.published", { count: String(result.active) }));
        await published.refresh();
      })
      .then((ok) => {
        if (!ok) {
          toast.error(publishing.error());
        }
      });
  };

  const columns = (): Column<ReasonCode>[] => [
    {
      key: "code",
      header: t("reasonCodes.code"),
      cell: (row) => <span class="font-mono text-sm">{row.code}</span>,
      sortValue: (row) => row.code,
    },
    {
      key: "name",
      header: t("reasonCodes.name"),
      cell: (row) => (
        <div>
          <div>{row.display_name}</div>
          <Show when={Object.values(row.display_name_translations ?? {}).join(" · ")}>
            {(translated) => <div class="text-sm text-ink-muted">{translated()}</div>}
          </Show>
        </div>
      ),
      sortValue: (row) => row.display_name,
    },
    {
      key: "appliesTo",
      header: t("reasonCodes.appliesTo"),
      cell: (row) => (
        <span class="text-sm text-ink-muted">
          {(row.applies_to ?? []).map((action) => tokenLabel(ACTION_LABEL, action)).join(", ")}
        </span>
      ),
    },
    {
      key: "standing",
      header: t("reasonCodes.standing"),
      cell: (row) => (
        <StatusBadge
          tone={(row.active ?? true) ? "active" : "archived"}
          label={(row.active ?? true) ? t("reasonCodes.active") : t("reasonCodes.inactive")}
        />
      ),
    },
    technicalColumn((row) => row.id, t("reasonCodes.id")),
  ];

  return (
    <div>
      <PageHeader title={t("reasonCodes.title")} description={t("reasonCodes.description")} />
      <RequireContext need="tenant">
        <Card
          title={t("reasonCodes.list")}
          actions={
            <div class="flex gap-2">
              <Button onClick={openCreate}>{t("reasonCodes.new")}</Button>
            </div>
          }
        >
          <p class="mb-3 text-sm text-ink-muted">{t("reasonCodes.retireHint")}</p>
          <Show when={failureOf(codes)}>
            {(message) => <Banner tone="danger" message={message()} />}
          </Show>
          <Show when={rows()}>
            {(loaded) => (
              <DataTable
                columns={columns()}
                rows={loaded()}
                searchText={(row) => `${row.code} ${row.display_name}`}
                pageSize={12}
                empty={
                  <EmptyState
                    title={t("reasonCodes.empty")}
                    description={t("reasonCodes.emptyHint")}
                  />
                }
                actionsHeader={t("common.actions")}
                actions={(row) => (
                  <RowActions label={t("common.actions")}>
                    <Button
                      size="sm"
                      class="justify-start"
                      variant="ghost" onClick={() => form.open(row)}
                    >
                      {t("action.edit")}
                    </Button>
                    <Button
                      size="sm"
                      class="justify-start"
                      variant="ghost"
                      disabled={flipping() === row.id}
                      onClick={() => void setStanding(row, !(row.active ?? true))}
                    >
                      {(row.active ?? true) ? t("reasonCodes.retire") : t("reasonCodes.restore")}
                    </Button>
                    <Button
                      size="sm"
                      class="justify-start"
                      variant="danger-ghost" onClick={() => deletion.confirm(row)}
                    >
                      {t("action.delete")}
                    </Button>
                  </RowActions>
                )}
              />
            )}
          </Show>
        </Card>


        <Card title={t("reasonCodes.publishTitle")}>
          <p class="mb-3 text-sm text-ink-muted">{t("reasonCodes.publishHint")}</p>
          <div class="flex flex-col gap-3">
            <PublishBar
              label={t("reasonCodes.publishTo", { store: storeName() })}
              publishedAtMs={published.publishedAtMs("reason_codes")}
              preview={previewNode("reason_codes", tenantId(), storeId())}
              editedAtMs={lastEdited()}
              describe={describePublish}
              publishLabel={t("reasonCodes.publish")}
              busy={publishing.saving()}
              disabled={!storeId()}
              disabledReason={t("reasonCodes.publishNeedsStore")}
              onPublish={publish}
            />
            <Show when={storeId()}>
              <Show when={uncovered()}>
                {(gaps) => (
                  <Show
                    when={gaps().length > 0}
                    fallback={<Banner tone="ok" message={t("reasonCodes.coverageComplete")} />}
                  >
                    {/* A notice, not a failure: an operator may have meant to leave an act with
                        no reason, which blocks it. The design system has `ok` and `danger` and
                        nothing between, and `danger` would call a deliberate choice an error — so
                        this is the neutral card shape, read by a screen reader as a status. */}
                    <div
                      role="status"
                      class="rounded-token border border-line bg-surface-raised px-3 py-2 text-sm text-ink"
                    >
                      {t("reasonCodes.coverageGaps", {
                        actions: gaps()
                          .map((action) => tokenLabel(ACTION_LABEL, action))
                          .join(", "),
                      })}
                    </div>
                  </Show>
                )}
              </Show>
            </Show>
          </div>
        </Card>

        <FormPanel
          crud={editor}
          createTitle={t("reasonCodes.new")}
          editTitle={t("reasonCodes.edit")}
          submitLabel={t("action.save")}
          onSubmit={save}
          dirty={form.dirty}
        >
          <div class="flex flex-col gap-4">
            <TextField
              label={t("reasonCodes.code")}
              value={code()}
              onInput={setCode}
              placeholder={t("reasonCodes.codePlaceholder")}
            />
            <p class="text-sm text-ink-muted">{t("reasonCodes.codeHint")}</p>
            <TextField
              label={t("reasonCodes.name")}
              value={name()}
              onInput={setName}
              placeholder={t("reasonCodes.namePlaceholder")}
            />
            <TranslatedNameFields names={names()} onChange={nameIn} />

            <fieldset class="border-t border-line pt-4">
              <legend class="mb-1 text-sm font-medium text-ink">
                {t("reasonCodes.appliesTo")}
              </legend>
              <p class="mb-2 text-sm text-ink-muted">{t("reasonCodes.appliesToHint")}</p>
              <div class="grid gap-2 sm:grid-cols-2">
                <For each={REASON_ACTIONS}>
                  {(action) => (
                    <CheckboxField
                      label={t(ACTION_LABEL[action])}
                      checked={actions().includes(action)}
                      onChange={(on) => toggleAction(action, on)}
                    />
                  )}
                </For>
              </div>
            </fieldset>

            <div class="border-t border-line pt-4">
              <CheckboxField
                label={t("reasonCodes.activeLabel")}
                checked={active()}
                onChange={setActive}
                hint={t("reasonCodes.activeHint")}
              />
            </div>
          </div>
        </FormPanel>

        <ConfirmDialog
          open={deletion.mode() === "confirming"}
          title={t("reasonCodes.deleteTitle")}
          message={t("reasonCodes.deleteMessage")}
          confirmLabel={t("action.delete")}
          cancelLabel={t("action.cancel")}
          closeLabel={t("action.close")}
          danger
          busy={deletion.saving()}
          typeToConfirm={deletion.subject()?.code ?? ""}
          typePrompt={t("reasonCodes.deleteTypePrompt")}
          onConfirm={remove}
          onCancel={deletion.close}
        />
      </RequireContext>
    </div>
  );
}
