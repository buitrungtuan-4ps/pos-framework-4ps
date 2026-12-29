// The tax-rate editor (ADR-0074, Track M4): a tenant's per-(tax class × sales channel) rate table,
// edited as a grid — rows are the tenant's tax classes, columns the sales channels, each cell a rate
// in percent. A blank cell means the class is not priced on that channel (the edge refuses such a
// sale rather than charging no tax, so a blank is a deliberate "not sold here", not "0%"). Save writes
// the whole table; Publish pushes it to the store in context as the `tax` config node the edge
// applies. Rates are tenant-level (authored once); publishing is per-store, so it needs a store in the
// top-bar context.
//
// Each priced cell also takes a **breakdown** (ADR-0104): the named parts the invoice prints, typed
// as `CGST 2.5, SGST 2.5`. India needs it — an intra-state tax invoice must show the two halves
// separately, because they go to different governments — and most of the world leaves it blank,
// which means "print one line". The parts must sum to the cell's own rate, and each part is named
// with a code (ADR-0168), because a settled bill records it and the reports sum it under that name.
// The screen says so inline, and the server refuses a save where either fails. A row saved before
// names were checked comes back marked, and the screen says what that costs until it is renamed.

import { createEffect, createSignal, For, Show } from "solid-js";

import { api, ApiError } from "../api/client";
import { type MessageKey, t } from "../i18n";
import { createAdminResource, failureOf } from "../lib/resource";
import { storeId, storeName, tenantId } from "../state/session";
import { Banner, Button, Card, CellField, PageHeader } from "../components/ui";
import { EmptyState, PublishBar } from "../components/kit";
import { toast } from "../components/Toast";
import { apiMessage, isStale } from "../lib/errors";
import { describePublish, previewNode } from "../lib/publish-copy";
import { usePublishedNodes } from "../lib/published";
import { TaxSections } from "./tax/PriceBasis";
import { isTaxComponentName } from "../lib/tax-components";
import { CHANNEL_LABEL, SALES_CHANNELS, type KnownSalesChannel } from "../lib/channels";
import type { TaxClass, TaxComponent, TaxRate } from "../api/schemas";


/** The highest rate the server accepts, in basis points (100%). */
const MAX_BPS = 10_000;

/** A grid cell's key: the tax class and the channel it prices. */
function cellKey(taxClassId: string, channel: string): string {
  return `${taxClassId}|${channel}`;
}

/** The id of the text saying what is wrong with a cell. */
const problemId = (taxClassId: string, channel: string) => `tax-problem-${cellKey(taxClassId, channel)}`;

/** A basis-points rate as a percent string for the input (`1000` → `"10"`, `850` → `"8.5"`). */
function bpsToPercent(bps: number): string {
  return String(bps / 100);
}

/**
 * A percent input as basis points, or `null` when blank or not a number in `[0, 100]`. A decimal comma
 * reads as a point: it is how a rate such as `8,5` is written in Vietnam and much of Europe.
 */
function percentToBps(text: string): number | null {
  const trimmed = text.trim().replace(/^(\d+),(\d{1,2})$/, "$1.$2");
  if (trimmed === "") {
    return null;
  }
  const percent = Number(trimmed);
  if (!Number.isFinite(percent) || percent < 0) {
    return null;
  }
  const bps = Math.round(percent * 100);
  return bps > MAX_BPS ? null : bps;
}

/**
 * A breakdown as `CGST 2.5, SGST 2.5` into named parts, or `null` when any part is malformed
 * (ADR-0104).
 *
 * `null` rather than dropping the bad part, because a breakdown that silently loses a half would
 * print an invoice missing a tax the guest paid — worse than refusing to save. The rate is what
 * follows the last space and the name is everything before it, so a name typed as words, such as
 * `Central GST 2.5`, is read as the name it is and refused for not being a code
 * (`isTaxComponentName`), rather than reported as a rate that does not parse.
 */
function parseComponents(text: string): TaxComponent[] | null {
  const trimmed = text.trim();
  if (trimmed === "") {
    return [];
  }
  const parts: TaxComponent[] = [];
  for (const chunk of trimmed.split(",")) {
    const piece = chunk.trim();
    if (piece === "") {
      continue;
    }
    const split = piece.lastIndexOf(" ");
    if (split <= 0) {
      return null;
    }
    const name = piece.slice(0, split).trim();
    const bps = percentToBps(piece.slice(split + 1));
    if (name === "" || bps === null) {
      return null;
    }
    parts.push({ name, rate_bps: bps });
  }
  return parts;
}

/** Named parts back into the text the input shows. */
function formatComponents(components: readonly TaxComponent[]): string {
  return components
    .map((component) => `${component.name} ${bpsToPercent(component.rate_bps)}`)
    .join(", ");
}

/**
 * What is wrong with a cell as typed, its rate first, or `null`.
 *
 * A rate that does not read holds Save, because a save replaces the whole grid: sending the grid
 * without it would remove the rate. A breakdown is checked here and not only by the cloud's refusal,
 * because the operator typing `CGST 2.5, SGST 2` should not have to press Save to find out, and
 * because one that does not add up is the one way this feature produces a document an auditor rejects.
 */
function problemOf(rateText: string, breakdownText: string): MessageKey | null {
  const rate = percentToBps(rateText);
  if (rateText.trim() !== "" && rate === null) {
    return "taxRates.rateUnreadable";
  }
  if (breakdownText.trim() === "") {
    return null;
  }
  const parts = parseComponents(breakdownText);
  if (parts === null) {
    return "taxRates.breakdownMalformed";
  }
  if (!parts.every((part) => isTaxComponentName(part.name))) {
    return "taxRates.breakdownName";
  }
  if (rate === null) {
    return "taxRates.breakdownNeedsRate";
  }
  return parts.reduce((sum, part) => sum + part.rate_bps, 0) === rate ? null : "taxRates.breakdownUnbalanced";
}

/**
 * Whether the cloud refused a part's name for not being a code (`400`, `INVALID_FORMAT` on `rates`,
 * ADR-0168), which the screen says in the operator's words: the cloud's sentence names the row by
 * its ids, which is right for a log and wrong for a person.
 */
function misnamed(caught: unknown): boolean {
  return (
    caught instanceof ApiError &&
    caught.status === 400 &&
    caught.details.some((detail) => detail.field === "rates" && detail.reason === "INVALID_FORMAT")
  );
}

/** The grid's header: the tax class, then one column per channel. */
function GridHead() {
  return (
    <thead>
      <tr class="border-b border-line text-ink-muted">
        <th class="py-2 pr-4 font-medium">{t("taxRates.taxClass")}</th>
        <For each={SALES_CHANNELS}>
          {(channel) => (
            <th class="py-2 pr-4 font-medium">{t(CHANNEL_LABEL[channel])}</th>
          )}
        </For>
      </tr>
    </thead>
  );
}

export function TaxRates() {
  const [classes, setClasses] = createSignal<TaxClass[]>([]);
  // The edited grid: cellKey → the percent text in the input (empty string means "not priced").
  const [cells, setCells] = createSignal<Record<string, string>>({});
  // The breakdown beside each cell: cellKey → `CGST 2.5, SGST 2.5`. Empty means one printed line,
  // which is most of the world (ADR-0104).
  const [breakdowns, setBreakdowns] = createSignal<Record<string, string>>({});
  // The cells the read marked as saved with a part named otherwise than by a code (ADR-0168):
  // cellKey → the breakdown as it was read, so the mark lasts until the operator changes it.
  const [marked, setMarked] = createSignal<Record<string, string>>({});
  const [error, setError] = createSignal("");
  const [busy, setBusy] = createSignal(false);

  // When the store last had each node published to it, and when *this* screen last wrote rates.
  //
  // `savedAtMs` is within-session only, and deliberately so: a `TaxRate` carries no `updated_at`,
  // so the honest alternatives were to add one to the wire or to say nothing. This says what it can
  // actually see — "you saved at 14:32 and the last publish was 14:28" — and says nothing when it
  // cannot, which is the same rule the rest of this console follows about not inventing facts.
  const published = usePublishedNodes();
  const [savedAtMs, setSavedAtMs] = createSignal<number | null>(null);
  // The version the grid was read at, or `null` for a tenant that has never saved rates (ADR-0095).
  const [version, setVersion] = createSignal<string | null>(null);

  // A `412` means somebody else saved the grid while this one was open. The screen reloads rather
  // than offering a retry: retrying would re-apply the overwrite the refusal exists to prevent, and
  // the operator needs to see what actually changed before deciding again.
  const fail = async (caught: unknown) => {
    if (isStale(caught)) {
      const message = t("taxRates.stale");
      setError(message);
      toast.error(message);
      await table.refetch();
      return;
    }
    const message = misnamed(caught) ? t("taxRates.refused.componentName") : apiMessage(caught);
    setError(message);
    toast.error(message);
  };

  // The active tax classes and the rate grid the store is running. One read, because the grid is
  // indexed by class and a grid that arrived without its classes has no columns to draw.
  const table = createAdminResource(
    async (tenant) => {
      const [taxClasses, rates] = await Promise.all([
        api.listTaxClasses(tenant),
        api.listTaxRates(tenant),
      ]);
      return { classes: taxClasses.filter((row) => row.status === "active"), rates };
    },
    { scope: "tenant" },
  );

  // The editable grid, primed from the read.
  //
  // Two states rather than one, because they answer different questions: the resource holds what
  // the server said, and `cells` holds what the operator has typed over it. Priming on each read
  // keeps today's behaviour exactly — a re-read after a save or a `412` replaces the draft, which
  // is the point of reloading after a conflict.
  createEffect(() => {
    const read = table.value();
    if (read === null) {
      return;
    }
    setClasses(read.classes);
    setVersion(read.rates.etag);
    const grid: Record<string, string> = {};
    const parts: Record<string, string> = {};
    const misnamedRows: Record<string, string> = {};
    for (const rate of read.rates.value) {
      const key = cellKey(rate.tax_class_id, rate.sales_channel);
      grid[key] = bpsToPercent(rate.rate_bps);
      parts[key] = formatComponents(rate.components ?? []);
      if (rate.component_name_invalid === true) {
        misnamedRows[key] = parts[key];
      }
    }
    setCells(grid);
    setBreakdowns(parts);
    setMarked(misnamedRows);
  });

  // Load on open and whenever the tenant changes — never with an empty context (F0).

  const setCell = (taxClassId: string, channel: KnownSalesChannel, value: string) => {
    setCells({ ...cells(), [cellKey(taxClassId, channel)]: value });
  };

  // Upper-cased as it is typed, where the operator sees it, because a part's name is a code in
  // capitals: `cgst 2.5` becomes `CGST 2.5` in the input rather than a refusal. Only ASCII letters,
  // so the text keeps its length (`toUpperCase` makes `ß` two letters) and anything else is left as
  // typed for the code check to refuse. The input is rewritten here and its caret put back, so the
  // value Solid then sets is the one the input already holds, which leaves the caret alone: an
  // operator correcting the middle of a breakdown is not thrown to its end on every key.
  const setBreakdown = (
    taxClassId: string,
    channel: KnownSalesChannel,
    typed: string,
    input: HTMLInputElement,
  ) => {
    const upper = typed.replace(/[a-z]+/gu, (letters) => letters.toUpperCase());
    if (upper !== input.value) {
      const { selectionStart, selectionEnd } = input;
      input.value = upper;
      input.setSelectionRange(selectionStart, selectionEnd);
    }
    setBreakdowns({ ...breakdowns(), [cellKey(taxClassId, channel)]: upper });
  };

  /** Whether the read marked this cell and the operator has not changed its breakdown since. */
  const stillMarked = (taxClassId: string, channel: KnownSalesChannel): boolean => {
    const key = cellKey(taxClassId, channel);
    const read = marked()[key];
    return read !== undefined && read === (breakdowns()[key] ?? "");
  };

  /** The id of the text under a cell that says what is wrong with it, while there is one. */
  const shownProblem = (taxClassId: string, channel: KnownSalesChannel) =>
    stillMarked(taxClassId, channel) || cellProblem(taxClassId, channel) ? problemId(taxClassId, channel) : undefined;
  const cellProblem = (taxClassId: string, channel: KnownSalesChannel): MessageKey | null => {
    const key = cellKey(taxClassId, channel);
    return problemOf(cells()[key] ?? "", breakdowns()[key] ?? "");
  };

  /** Whether any cell would be refused — the Save button's gate. */
  const anyCellProblem = () =>
    classes().some((taxClass) =>
      SALES_CHANNELS.some((channel) => cellProblem(taxClass.tax_class_id, channel) !== null),
    );

  // Every non-blank cell becomes a rate row; a blank cell is simply absent, and `anyCellProblem` holds
  // Save while one does not read.
  const rows = (): TaxRate[] => {
    const out: TaxRate[] = [];
    for (const taxClass of classes()) {
      for (const channel of SALES_CHANNELS) {
        const key = cellKey(taxClass.tax_class_id, channel);
        const bps = percentToBps(cells()[key] ?? "");
        if (bps !== null) {
          out.push({
            tax_class_id: taxClass.tax_class_id,
            sales_channel: channel,
            rate_bps: bps,
            // A malformed breakdown never reaches the server: `anyCellProblem` disables Save,
            // and this is the second line rather than a silent empty list.
            components: parseComponents(breakdowns()[key] ?? "") ?? [],
          });
        }
      }
    }
    return out;
  };

  const save = async () => {
    setError("");
    setBusy(true);
    try {
      await api.setTaxRates(tenantId(), rows(), version());
      // Re-read rather than trusting the save's own `ETag`: the next edit has to be made against
      // what is stored, and the reload is one request either way.
      await table.refetch();
      setSavedAtMs(Date.now());
      toast.ok(t("taxRates.saved"));
    } catch (caught) {
      await fail(caught);
    } finally {
      setBusy(false);
    }
  };

  const publish = async () => {
    setError("");
    setBusy(true);
    try {
      await api.publishTax(tenantId(), storeId());
      toast.ok(t("taxRates.published", { store: storeName() }));
      await published.refresh();
      setSavedAtMs(null);
    } catch (caught) {
      await fail(caught);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <PageHeader title={t("taxRates.title")} description={t("taxRates.description")} />
      <TaxSections>
        <Card title={t("taxRates.grid")}>
          {/* Two failures, two banners: the read's refusal is not the operator's to correct, the
              save's conflict and the grid's own validation are. */}
          <Show when={failureOf(table)}>
            {(message) => <Banner tone="danger" message={message()} />}
          </Show>
          <Show when={error()}>{(message) => <Banner tone="danger" message={message()} />}</Show>
          <Show when={table.value() !== null}>
            <div class="mb-4 overflow-x-auto">
              <Show
                when={classes().length > 0}
                fallback={
                  <EmptyState
                    title={t("taxRates.noClasses")}
                    description={t("taxRates.noClassesHint")}
                  />
                }
              >
                <table class="w-full text-left text-sm">
                  <GridHead />
                  <tbody>
                    <For each={classes()}>
                      {(taxClass) => (
                        <tr class="border-b border-line">
                          <td class="py-2 pr-4 align-middle text-ink">{taxClass.name}</td>
                          <For each={SALES_CHANNELS}>
                            {(channel) => (
                              <td class="py-2 pr-4">
                                <div class="flex items-center gap-1">
                                  <CellField
                                    label={`${taxClass.name} ${t(CHANNEL_LABEL[channel])}`}
                                    class="w-20"
                                    value={cells()[cellKey(taxClass.tax_class_id, channel)] ?? ""}
                                    onInput={(value) =>
                                      setCell(taxClass.tax_class_id, channel, value)
                                    }
                                    errorId={shownProblem(taxClass.tax_class_id, channel)}
                                  />
                                  <span aria-hidden="true" class="text-ink-muted">
                                    %
                                  </span>
                                </div>
                                <CellField
                                  label={`${taxClass.name} ${t(CHANNEL_LABEL[channel])} ${t("taxRates.breakdown")}`}
                                  class="mt-1 w-40"
                                  placeholder={t("taxRates.breakdownPlaceholder")}
                                  value={breakdowns()[cellKey(taxClass.tax_class_id, channel)] ?? ""}
                                  onInput={(value, input) =>
                                    setBreakdown(taxClass.tax_class_id, channel, value, input)
                                  }
                                  errorId={shownProblem(taxClass.tax_class_id, channel)}
                                />
                                {/* A marked row says what its name costs until it is renamed,
                                    which the check below would only call a misnamed part. */}
                                <Show
                                  when={stillMarked(taxClass.tax_class_id, channel)}
                                  fallback={
                                    <Show when={cellProblem(taxClass.tax_class_id, channel)}>
                                      {(problem) => (
                                        <p id={problemId(taxClass.tax_class_id, channel)} class="mt-1 w-40 text-xs text-danger">{t(problem())}</p>
                                      )}
                                    </Show>
                                  }
                                >
                                  <p id={problemId(taxClass.tax_class_id, channel)} class="mt-1 w-40 text-xs text-danger">
                                    {t("taxRates.breakdownMarked")}
                                  </p>
                                </Show>
                              </td>
                            )}
                          </For>
                        </tr>
                      )}
                    </For>
                  </tbody>
                </table>
              </Show>
            </div>
            <p class="mb-1 text-sm text-ink-muted">{t("taxRates.blankHint")}</p>
            <p class="mb-3 text-sm text-ink-muted">{t("taxRates.breakdownHint")}</p>
            <div class="flex flex-wrap items-center gap-3">
              <Button disabled={busy() || anyCellProblem()} onClick={() => void save()}>
                {t("action.save")}
              </Button>
            </div>
            <div class="mt-4">
              <PublishBar
                label={t("taxRates.publishTo", { store: storeName() })}
                publishedAtMs={published.publishedAtMs("tax")}
                preview={previewNode("tax", tenantId(), storeId())}
                editedAtMs={savedAtMs()}
                describe={describePublish}
                publishLabel={t("taxRates.publish")}
                busy={busy()}
                disabled={!storeId()}
                disabledReason={t("taxRates.publishNeedsStore")}
                onPublish={() => void publish()}
              />
            </div>
          </Show>
        </Card>
      </TaxSections>
    </div>
  );
}
