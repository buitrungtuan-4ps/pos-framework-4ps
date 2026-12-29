// `scripts/step-scan.mjs`: the scanner the step budget resolves declared taps and outcomes with
// (ADR-0109). A tap or an outcome mark moved from a screen into a part it imports is found there.

import { describe, expect, it } from "vitest";

import { scanPart, tapActions } from "../scripts/step-scan.mjs";

const SCREEN = `
import { CashKeys } from "../components/CashKeys";
export function Pay() {
  return <main data-outcome="pay-open"><CashKeys /></main>;
}
`;

const PART = `
export function CashKeys() {
  return (
    <div>
      <button data-step="payCash" onClick={() => void guard(() => payCash())}>Take cash</button>
      <button data-step="setTender" onClick={() => other()}>Exact</button>
      <section data-outcome="settled" />
    </div>
  );
}
`;

const files: Record<string, string> = { "components/CashKeys.tsx": PART };
const read = (path: string) => files[path] ?? null;
const at = { route: "/table/:id/pay", component: "Pay", screenText: SCREEN, read };

describe("one file's taps and outcome marks", () => {
  it("collects the outcome marks wherever they sit", () => {
    expect([...tapActions("Pay.tsx", SCREEN).outcomes]).toEqual(["pay-open"]);
    expect([...tapActions("CashKeys.tsx", PART).outcomes]).toEqual(["settled"]);
  });

  it("counts a data-step only on the element whose handler calls it", () => {
    const scanned = tapActions("CashKeys.tsx", PART);
    expect(scanned.actions).toEqual(new Set(["guard", "payCash", "other"]));
    expect(scanned.marked).toEqual(new Set(["payCash"]));
  });

  it("pairs a stepper's two taps each with its own mark", () => {
    const row = `<Stepper increaseStep="setQuantity" onIncrease={() => setQuantity(id, 2)} decreaseStep="removeLine" onDecrease={() => setQuantity(id, 0)} />`;
    const scanned = tapActions("Row.tsx", row);
    expect(scanned.actions).toEqual(new Set(["setQuantity"]));
    // `removeLine` names a tap whose handler does not call it, so it is not counted.
    expect(scanned.marked).toEqual(new Set(["setQuantity"]));
  });

  it("counts the tap that opens a row's menu, where its onOpenChange calls it", () => {
    const row = `<RowMenu label="x" openStep="openMenu" onOpenChange={(next) => openMenu(next)} />`;
    expect(tapActions("Row.tsx", row).marked).toEqual(new Set(["openMenu"]));
    expect(tapActions("Row.tsx", row.replace("openMenu(next)", "other(next)")).marked).toEqual(new Set());
  });

  it("counts a segment's step where the segmented control's onChange calls it", () => {
    const scanned = tapActions(
      "Shift.tsx",
      `export function Cards(props) {
        return (
          <SegmentedControl
            segments={[
              { value: "cash", label: "Cash", step: "showCash" },
              { value: "count", label: "Count", step: "showCount" },
              { value: "other", label: "Other", step: "showOther" },
            ]}
            onChange={(next) => (next === "count" ? props.showCount() : props.showCash())}
          />
        );
      }`,
    );
    expect(scanned.marked).toEqual(new Set(["showCash", "showCount"]));
  });

  it("says a file does not parse rather than finding nothing in it", () => {
    expect(tapActions("Broken.tsx", "export const x = <div").parseError).toBeTypeOf("string");
  });
});

describe("a part of a screen", () => {
  it("finds a part the package's registry draws, though the screen does not import it", () => {
    const bare = { ...at, screenText: "", part: "components/CashKeys.tsx" };
    expect(scanPart(bare).error).toContain("does not import");
    expect(scanPart({ ...bare, registryText: SCREEN }).error).toBeUndefined();
  });

  it("finds outcome marks in a part the screen imports, as it finds taps there", () => {
    const part = scanPart({ ...at, part: "components/CashKeys.tsx" });
    expect(part.error).toBeUndefined();
    if (part.error === undefined) {
      expect(part.outcomes.has("settled")).toBe(true);
      expect(part.marked.has("payCash")).toBe(true);
      expect(part.component).toBe("Pay › components/CashKeys.tsx");
    }
  });

  it("refuses a part the screen does not import", () => {
    files["components/Elsewhere.tsx"] = PART;
    const part = scanPart({ ...at, part: "components/Elsewhere.tsx" });
    expect(part.error).toMatch(/does not import components\/Elsewhere\.tsx/);
  });

  it("names a missing or broken part", () => {
    const screenText = `${SCREEN}\nimport { Gone } from "../components/Gone";\nimport { Bad } from "../components/Bad";`;
    files["components/Bad.tsx"] = "export const Bad = () => <div";
    expect(scanPart({ ...at, screenText, part: "components/Gone.tsx" }).error).toMatch(/is missing/);
    expect(scanPart({ ...at, screenText, part: "components/Bad.tsx" }).error).toMatch(/does not parse/);
  });
});
