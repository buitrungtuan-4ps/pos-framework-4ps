// The fleet table's disk column: how much room each store's database volume has left
// ([ADR-0284](../../../../docs/adr/0284-a-store-reports-its-free-disk-and-the-cloud-alerts-before-it-fills.md)).
// From the store's own heartbeat; a store that never said shows that, never a guess. The badge turns
// red under the cloud's default alert thresholds (10% or 2 GiB), so the cell and the alert agree on
// a default deployment; the alert itself, with its severity, is what reaches a person.

import { Show } from "solid-js";

import type { FleetStore } from "../../api/schemas";
import { t } from "../../i18n";
import { formatCount } from "../../lib/format";
import { StatusBadge } from "../../components/ui";
import type { Column } from "../../components/kit";

const MIB = 1024 * 1024;
const FLOOR_MIB = 2048;
const SHARE_PERCENT = 10;

/** The whole percent of the volume still free, or `null` when the store never said. */
export function freePercent(row: FleetStore): number | null {
  const disk = row.disk;
  if (!disk || disk.total_bytes <= 0) return null;
  return Math.floor((disk.free_bytes * 100) / disk.total_bytes);
}

/** `danger` below either default threshold, `active` otherwise, `null` when the store never said. */
export function diskTone(row: FleetStore): "danger" | "active" | null {
  const percent = freePercent(row);
  if (percent === null || !row.disk) return null;
  return percent < SHARE_PERCENT || row.disk.free_bytes / MIB < FLOOR_MIB ? "danger" : "active";
}

/** The fullest disk sorts first; a store that never said sorts last. */
export function diskRank(row: FleetStore): number {
  return freePercent(row) ?? 101;
}

function DiskCell(props: { row: FleetStore }) {
  return (
    <Show
      when={props.row.disk}
      fallback={<span class="text-sm text-ink-muted">{t("fleet.notReported")}</span>}
    >
      {(disk) => (
        <span data-outcome="store-disk">
          <StatusBadge
            tone={diskTone(props.row) ?? "neutral"}
            label={t("fleet.diskFree", {
              free: formatCount(Math.floor(disk().free_bytes / MIB / 1024)),
              percent: freePercent(props.row) ?? 0,
            })}
          />
        </span>
      )}
    </Show>
  );
}

/** The column, as the table shows it. */
export function diskColumn(): Column<FleetStore> {
  return {
    key: "disk",
    header: t("fleet.disk"),
    sortValue: diskRank,
    cell: (row) => <DiskCell row={row} />,
  };
}
