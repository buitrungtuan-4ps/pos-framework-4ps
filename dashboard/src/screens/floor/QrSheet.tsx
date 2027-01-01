// The table QR sheet (ADR-0253, ADR-0224 decision 2): one card per active table, its name, its QR code
// and the address the code holds, `<origin><guest_path>#t=<token>` (the store's own address,
// ADR-0330; `/qr/` from a cloud that names none), so a phone without a camera can type it. Print
// opens the browser's print dialog with only the sheet on the page.
// The origin is the guest page's own host when the cloud names one (`guest_origin`, ADR-0283
// decision 1), and this console's origin otherwise.

import { For } from "solid-js";

import type { TableQrToken } from "../../api/schemas";
import { t } from "../../i18n";
import { Button } from "../../components/ui";
import { QrCode } from "../../components/qr-code";

/** The guest address a table's code holds, at `origin` and the store's `path` (default `/qr/`). */
export function tableAddress(origin: string, token: string, path = "/qr/"): string {
  return `${origin.replace(/\/+$/, "")}${path}#t=${token}`;
}

function TableCode(props: { label: string; address: string }) {
  return (
    <figure class="flex break-inside-avoid flex-col items-center gap-2 rounded-token border border-line p-4" data-table-qr={props.label}>
      <figcaption class="text-lg font-semibold">{t("floor.qrCardTitle", { table: props.label })}</figcaption>
      <QrCode text={props.address} label={t("floor.qrCardAlt", { table: props.label })} />
      <p class="break-all text-center font-mono text-xs text-ink-muted">{props.address}</p>
    </figure>
  );
}

export function QrSheet(props: { tokens: readonly TableQrToken[]; origin?: string; path?: string }) {
  const origin = () => props.origin ?? window.location.origin;
  return (
    <div class="flex flex-col gap-3" data-outcome="qr-sheet">
      <div class="print:hidden">
        <Button variant="secondary" onClick={() => window.print()}>{t("floor.qrPrint")}</Button>
      </div>
      <div class="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-3 print:grid-cols-3">
        <For each={props.tokens}>{(row) => <TableCode label={row.label} address={tableAddress(origin(), row.token, props.path)} />}</For>
      </div>
    </div>
  );
}
