// The store's e-invoices and where each one's submission stands (ADR-0241), with a correction by an
// adjustment or a replacement (ADR-0225 decision 7). A paid bill with an issued invoice is corrected
// here, never voided at the store. No buyer is shown: the list names none.

import { createMemo, createSignal, Show } from "solid-js";

import { correctEInvoice, type EInvoiceView, listEInvoices } from "../../api/einvoices";
import { t } from "../../i18n";
import { apiMessage } from "../../lib/errors";
import { formatMinor } from "../../lib/format";
import { createAdminResource } from "../../lib/resource";
import { newUlid } from "../../lib/ulid";
import { exponentFor, formatAmount } from "../../state/money";
import { tenantId } from "../../state/session";
import { Banner, Button, MoneyField, SelectField, StatusBadge } from "../../components/ui";
import { ConfirmDialog, DataTable, Drawer } from "../../components/kit";
import { Region } from "../../components/Region";
import { toast } from "../../components/Toast";

/** The badge tone a submission state reads as. */
export function stateTone(state: string): "active" | "danger" | "neutral" {
  if (state === "SUBMITTED") {
    return "active";
  }
  return state === "REJECTED" ? "danger" : "neutral";
}

/**
 * Whether the invoice waits for the vendor's number: the store issued it "number pending" and the
 * cloud holds a placeholder until the vendor numbers it (ADR-0251). It cannot be corrected yet.
 */
export function numberPending(number: string): boolean {
  return number.startsWith("PENDING/");
}

/** The number column's text: the number, that the vendor has not yet given one, or that another invoice
 *  already holds it, in which case this one was refused and cannot be corrected. */
export function numberText(row: { readonly invoice_number: string; readonly number_taken: boolean }): string {
  if (row.number_taken) {
    return t("einvoices.numberTaken", { number: row.invoice_number });
  }
  return numberPending(row.invoice_number) ? t("einvoices.numberPending") : row.invoice_number;
}

/** What a correction does to the invoice, as it is asked: the amount is always typed above zero. */
export type CorrectionWay = "LOWER" | "RAISE" | "REPLACE";

/** The correction as the cloud records it: an adjustment's change, down or up, or a new total. */
export function correctionOf(way: CorrectionWay, amount: number): { kind: "ADJUSTMENT" | "REPLACEMENT"; totalMinor: number } {
  if (way === "REPLACE") {
    return { kind: "REPLACEMENT", totalMinor: amount };
  }
  return { kind: "ADJUSTMENT", totalMinor: way === "LOWER" ? -amount : amount };
}

function CorrectionForm(props: { invoice: EInvoiceView; onDone: () => Promise<void>; onFailed: () => Promise<void> }) {
  const [way, setWay] = createSignal<CorrectionWay>("LOWER");
  const [total, setTotal] = createSignal<number | null>(null);
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [asking, setAsking] = createSignal(false);
  // One id for this form's correction, kept over a retry that got no answer and new once what is asked
  // changes: the cloud records it once.
  const id = createMemo(() => {
    way();
    total();
    return newUlid();
  });
  const amount = () => formatAmount({ currency_code: props.invoice.currency, amount_minor: total() ?? 0 });
  const askCorrection = () => {
    const typed = total();
    if (typed === null || (typed === 0 && way() !== "REPLACE")) {
      setError(t("einvoices.correctAmountRequired"));
      return;
    }
    setError("");
    setAsking(true);
  };
  const sendCorrection = async () => {
    const { kind, totalMinor } = correctionOf(way(), total() ?? 0);
    setAsking(false);
    setBusy(true);
    setError("");
    try {
      const made = await correctEInvoice(tenantId(), props.invoice.invoice_id, kind, totalMinor, id());
      toast.ok(t("einvoices.corrected", { number: made.invoice_number }));
      await props.onDone();
    } catch (caught) {
      setError(apiMessage(caught));
      // It may have been recorded with only its answer lost: the list behind shows it.
      await props.onFailed();
    } finally {
      setBusy(false);
    }
  };
  return (
    <div class="mt-3 grid max-w-xl gap-3 rounded-token border border-line p-3" data-testid="einvoice-correct">
      <p class="text-sm text-ink-muted">{t("einvoices.correctHint", { number: props.invoice.invoice_number })}</p>
      <SelectField
        label={t("einvoices.correctKind")}
        value={way()}
        options={[
          { value: "LOWER", label: t("einvoices.way.LOWER") },
          { value: "RAISE", label: t("einvoices.way.RAISE") },
          { value: "REPLACE", label: t("einvoices.way.REPLACE") },
        ]}
        onChange={(value) => setWay(value as CorrectionWay)}
      />
      <MoneyField
        label={way() === "REPLACE" ? t("einvoices.correctTotal") : t("einvoices.correctChange")}
        currencyCode={props.invoice.currency}
        value={total()}
        onChange={setTotal}
        data-step="setTotal"
      />
      <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
      <div>
        <Button data-step="askCorrection" onClick={askCorrection} disabled={busy()}>
          {t("einvoices.correctSend")}
        </Button>
      </div>
      {/* A legal document, numbered and submitted: said back before it is made. */}
      <ConfirmDialog
        open={asking()}
        title={t("einvoices.correctConfirmTitle")}
        message={t(`einvoices.correctConfirm.${way()}`, { number: props.invoice.invoice_number, amount: amount() })}
        confirmLabel={t("einvoices.correctSend")}
        cancelLabel={t("action.cancel")}
        closeLabel={t("action.close")}
        busy={busy()}
        data-step="sendCorrection"
        onConfirm={() => void sendCorrection()}
        onCancel={() => setAsking(false)}
      />
    </div>
  );
}

/** What the invoice is. A correction is marked for the step gate, whose flow ends on one. */
function InvoiceKind(props: { row: EInvoiceView }) {
  const kind = () => t(`einvoices.kind.${props.row.kind}` as never);
  return (
    <Show when={props.row.corrects_invoice_number} fallback={kind()}>
      <span data-outcome="invoice-corrected">{kind()}</span>
    </Show>
  );
}

export function InvoiceList() {
  const read = createAdminResource((tenant, store) => (store ? listEInvoices(tenant, store) : Promise.resolve([])), {
    scope: "tenant",
  });
  const [open, setOpen] = createSignal<EInvoiceView | null>(null);
  const openCorrection = (row: EInvoiceView) => setOpen(row);
  return (
    <>
      <Region of={read}>
        {(rows) => (
          <DataTable
            rows={rows()}
            empty={<p class="text-sm text-ink-muted">{t("einvoices.listEmpty")}</p>}
            pageSize={25}
            searchText={(row) => `${row.invoice_number} ${row.state}`}
            columns={[
              { key: "number", header: t("einvoices.colNumber"), cell: (row) => <span class="font-mono">{numberText(row)}</span>, sortValue: (row) => row.invoice_number },
              { key: "date", header: t("einvoices.colDate"), cell: (row) => <>{row.issued_on}</>, sortValue: (row) => row.issued_on },
              { key: "kind", header: t("einvoices.colKind"), cell: (row) => <InvoiceKind row={row} /> },
              { key: "total", header: t("einvoices.colTotal"), cell: (row) => <>{formatMinor(row.total_minor, exponentFor(row.currency))} {row.currency}</> },
              { key: "state", header: t("einvoices.colState"), cell: (row) => <StatusBadge tone={stateTone(row.state)} label={t(`einvoices.state.${row.state}` as never)} /> },
              { key: "detail", header: t("einvoices.colDetail"), cell: (row) => <span class="text-sm text-ink-muted">{row.refusal ?? row.authority_reference ?? row.corrects_invoice_number ?? ""}</span> },
            ]}
            actions={(row) => (
              <Show when={!numberPending(row.invoice_number) && !row.number_taken}>
                <Button data-step="openCorrection" variant="ghost" onClick={() => openCorrection(row)}>{t("einvoices.correct")}</Button>
              </Show>
            )}
            actionsHeader={t("einvoices.colActions")}
          />
        )}
      </Region>
      <Drawer
        open={open() !== null}
        title={t("einvoices.correctTitle")}
        closeLabel={t("action.close")}
        onClose={() => setOpen(null)}
      >
        <Show when={open()}>
          {(invoice) => (
            <CorrectionForm
              invoice={invoice()}
              onFailed={async () => {
                await read.refetch();
              }}
              onDone={async () => {
                setOpen(null);
                await read.refetch();
              }}
            />
          )}
        </Show>
      </Drawer>
    </>
  );
}
