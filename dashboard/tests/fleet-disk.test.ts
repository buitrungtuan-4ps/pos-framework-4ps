import { describe, expect, it } from "vitest";

import type { FleetStore } from "../src/api/schemas";
import { diskRank, diskTone, freePercent } from "../src/screens/fleet/disk-column";

// ADR-0284: the fleet table's disk cell reads the store's own report, and turns red under the
// cloud's default alert thresholds (10% or 2 GiB).
const GIB = 1024 * 1024 * 1024;
const row = (disk: FleetStore["disk"]) => ({ disk }) as FleetStore;

describe("the fleet table's disk column", () => {
  it("says nothing for a store that never reported", () => {
    expect(freePercent(row(null))).toBeNull();
    expect(diskTone(row(null))).toBeNull();
    expect(diskRank(row(null))).toBe(101);
  });

  it("is red below 10% or below 2 GiB, and green otherwise", () => {
    expect(diskTone(row({ free_bytes: 30 * GIB, total_bytes: 100 * GIB }))).toBe("active");
    expect(diskTone(row({ free_bytes: 8 * GIB, total_bytes: 100 * GIB }))).toBe("danger");
    expect(diskTone(row({ free_bytes: 1.5 * GIB, total_bytes: 10 * GIB }))).toBe("danger");
    expect(freePercent(row({ free_bytes: 8 * GIB, total_bytes: 100 * GIB }))).toBe(8);
  });

  it("sorts the fullest disk first", () => {
    const full = row({ free_bytes: 1 * GIB, total_bytes: 100 * GIB });
    const roomy = row({ free_bytes: 50 * GIB, total_bytes: 100 * GIB });
    expect(diskRank(full)).toBeLessThan(diskRank(roomy));
  });
});
