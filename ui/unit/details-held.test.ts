// What Details and Records show is what the edge holds (`src/components/ObjectFields.tsx`,
// `src/screens/Records.tsx`).

import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { createSignal } from "solid-js";
import { createComponent, render } from "solid-js/web";

import { ApiError, api } from "../src/api/client";
import type { SessionState } from "../src/api/client";
import type { CustomDataResponse } from "../src/api/schemas";
import { refusalKey } from "../src/components/FieldInputs";
import { ObjectFields } from "../src/components/ObjectFields";
import { t } from "../src/i18n";
import { Records } from "../src/screens/Records";
import { applyCustomData } from "../src/state/custom-data";
import { adoptSession } from "../src/state/permissions";

const INT = { field_type: "CUSTOM_FIELD_TYPE_INT", label_key: "field.party" };
let dispose: (() => void) | undefined;

beforeEach(() => {
  adoptSession({ permissions_enforced: false, permissions: [], permissions_with_approval: [] } as unknown as SessionState);
  applyCustomData({
    running: {
      data: {
        custom_fields: [{ ...INT, custom_field_id: "party", object: "DATA_OBJECT_BILL" }],
        object_types: ["reservation", "loan"].map((id) => ({ object_type_id: id, label_key: `type.${id}`, fields: [{ ...INT, custom_field_id: "party" }] })),
      },
    },
  });
});

afterEach(() => {
  dispose?.();
  dispose = undefined;
  applyCustomData(null);
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

const holding = (integer: number, id?: string) =>
  ({ custom_record_id: id, package_version_id: "p1", values: [{ custom_field_id: "party", integer }] }) as unknown as CustomDataResponse;
const input = () => document.querySelector<HTMLInputElement>("#field-party");
const step = (name: string) => document.querySelector<HTMLButtonElement>(`[data-step="${name}"]`);
const outcome = (name: string) => document.querySelector(`[data-outcome="${name}"]`)?.textContent;

function type(value: string) {
  const field = input();
  if (field === null) throw new Error("the field is not drawn");
  field.value = value;
  field.dispatchEvent(new InputEvent("input", { bubbles: true }));
}

function details(objectId: () => string) {
  dispose = render(
    () =>
      createComponent(ObjectFields, {
        object: "DATA_OBJECT_BILL",
        get objectId() {
          return objectId();
        },
      }),
    document.body,
  );
}

it("keeps a saved value in its field, and drops what was typed for another bill", async () => {
  vi.spyOn(api, "objectCustomFields").mockResolvedValue(holding(4));
  vi.spyOn(api, "setCustomFields").mockResolvedValue(holding(6));
  const [bill, setBill] = createSignal("b1");
  details(bill);
  await vi.waitFor(() => expect(input()?.value).toBe("4"));
  type("6");
  step("saveDetails")?.click();
  await vi.waitFor(() => expect(outcome("object-fields-outcome")).toBe(t("details.saved")));
  expect(input()?.value).toBe("6");

  type("9");
  setBill("b2");
  await vi.waitFor(() => expect(input()?.value).toBe("4"));
});

it("says a failed read failed, and opens empty only where nothing is held", async () => {
  const read = vi.spyOn(api, "objectCustomFields").mockRejectedValue(new ApiError(503, "busy", "STORE_UNAVAILABLE"));
  details(() => "b1");
  await vi.waitFor(() => expect(outcome("read-failed")).toContain(t("error.store_unavailable")));
  expect(input()).toBeNull();

  read.mockRejectedValue(new ApiError(409, "unknown object", "UNKNOWN_OBJECT"));
  step("retryRead")?.click();
  await vi.waitFor(() => expect(input()?.value).toBe(""));
  expect(outcome("read-failed")).toBeUndefined();
});

it("shows no other type's records while its own are read", async () => {
  const answers: ((answer: { records: CustomDataResponse[] }) => void)[] = [];
  vi.spyOn(api, "customRecords").mockImplementation(() => new Promise((resolve) => answers.push(resolve)));
  dispose = render(Records, document.body);
  await vi.waitFor(() => expect(answers).toHaveLength(1));
  answers[0]?.({ records: [holding(4, "r1")] });
  await vi.waitFor(() => expect(step("chooseRecord")?.textContent).toBe("4"));
  document.querySelectorAll<HTMLButtonElement>("[role=group] button")[1]?.click();
  expect(step("chooseRecord")).toBeNull();
});

it("says a record with no answer is unconfirmed, and reads the list again", async () => {
  const read = vi.spyOn(api, "customRecords").mockResolvedValue({ records: [] });
  vi.spyOn(api, "createCustomRecord").mockRejectedValue(new TypeError("connection reset"));
  dispose = render(Records, document.body);
  step("newRecord")?.click();
  type("4");
  step("saveRecord")?.click();
  await vi.waitFor(() => expect(outcome("record-refused")).toBe(t("records.unconfirmed")));
  expect(read).toHaveBeenCalledTimes(2);
});

it("takes the store server's own time limit for no answer, and a refusal for one", () => {
  expect(refusalKey(new ApiError(408, "too long"))).toBe("records.unconfirmed");
  expect(refusalKey(new ApiError(409, "refused", "CUSTOM_ENTRY_REFUSED"))).toBe("records.refused_entry");
});
