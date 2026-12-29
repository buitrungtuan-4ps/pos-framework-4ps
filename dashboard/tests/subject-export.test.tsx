// A subject's export is the cloud's record alone: when stores hold more, the screen names them, so the
// export is never taken for everything that is held (ADR-0206).

import { cleanup, render, screen } from "@solidjs/testing-library";
import { afterEach, describe, expect, it } from "vitest";

import { ExportedFields } from "../src/screens/subjects/ExportedFields";

const STORE = "01J0000000000000000000ST01";
const exported = (more: { store_ids?: string[] }) => ({
  subject_id: "01J0000000000000000000SB01",
  collected_at_ms: 1_000,
  masked: false,
  fields: { name: "Test Subject" },
  ...more,
});

describe("a subject's export", () => {
  afterEach(cleanup);

  it("names the stores that hold more", () => {
    render(() => <ExportedFields data={exported({ store_ids: [STORE] })} busy={false} />);
    expect(screen.getByText(new RegExp(`not in this export: ${STORE}`))).toBeTruthy();
  });

  it("says nothing of stores when none holds more", () => {
    render(() => <ExportedFields data={exported({})} busy={false} />);
    expect(screen.getByText("Test Subject")).toBeTruthy();
    expect(screen.queryByText(/not in this export/)).toBeNull();
  });
});
