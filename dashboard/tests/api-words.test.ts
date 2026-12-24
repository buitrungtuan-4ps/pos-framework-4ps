// A refusal from the cloud in the operator's language (GAPS-AY): the reason's sentence or the
// status's, the server's text kept on the line under it, and the server's text alone where the
// console knows neither.

import { beforeEach, describe, expect, it } from "vitest";

import { ApiError } from "../src/api/client";
import { setLocale } from "../src/i18n";
import { apiWords, reasonWords } from "../src/lib/api-words";
import { apiMessage } from "../src/lib/errors";

describe("a refusal in words", () => {
  beforeEach(() => setLocale("en"));

  it("leads with the reason's sentence and keeps the server's text under it", () => {
    const caught = new ApiError(400, "name is required", "INVALID_ARGUMENT", [{ field: "name", reason: "REQUIRED" }]);
    expect(apiWords(caught)).toEqual({ primary: "A required value is missing.", detail: "name is required" });
    expect(apiMessage(caught)).toBe("A required value is missing.\nname is required");
  });

  it("falls back to the status's sentence when no reason is known", () => {
    const caught = new ApiError(404, "no store 01X", "NOT_FOUND", [{ field: "store_id", reason: "SOMETHING_NEW" }]);
    expect(apiWords(caught).primary).toBe("This was not found. It may have been removed.");
  });

  it("reads a stale save as someone else's change, whatever token it came with", () => {
    expect(apiWords(new ApiError(412, "version 3 is not 4", "FAILED_PRECONDITION")).primary).toBe(
      "Someone else changed this first. Reload to see their change.",
    );
  });

  it("shows the server's text alone for a status and reason it does not know, or a plain-text answer", () => {
    expect(apiMessage(new ApiError(418, "short and stout", "TEAPOT"))).toBe("short and stout");
    expect(apiMessage(new ApiError(502, "bad gateway"))).toBe("bad gateway");
  });

  it("leaves a screen's own sentence as it is", () => {
    const worded = new ApiError(422, "A store this reaches has no rate.", "FAILED_PRECONDITION", [], true);
    expect(apiMessage(worded)).toBe("A store this reaches has no rate.");
  });

  it("says a network failure is one, and stringifies anything else", () => {
    expect(apiWords(new TypeError("Failed to fetch")).primary).toBe(
      "The connection to POS Cloud failed. Check the network and try again.",
    );
    expect(apiMessage("boom")).toBe("boom");
  });

  it("is read in the operator's language", () => {
    setLocale("vi");
    const caught = new ApiError(403, "role lacks console.catalog.manage", "PERMISSION_DENIED");
    expect(apiMessage(caught)).toBe("Bạn không có quyền thực hiện thao tác này.\nrole lacks console.catalog.manage");
  });

  it("names the missing permission by its label (ADR-0294 decision 4)", () => {
    const caught = new ApiError(403, "insufficient permissions", "PERMISSION_DENIED", [], false, "console.catalog.negative_option_price");
    expect(apiMessage(caught)).toBe("You need: Set an option price that takes money off. Ask someone who holds it.");
    setLocale("vi");
    expect(apiMessage(caught)).toBe("Bạn cần quyền: Đặt giá tùy chọn trừ tiền. Hãy nhờ người có quyền này.");
  });

  it("looks a reason up in a screen's own table", () => {
    const caught = new ApiError(422, "x", "UNPROCESSABLE", [{ field: "a", reason: "NOT_ON_MENU" }]);
    expect(reasonWords(caught, { NOT_ON_MENU: "catalog.name" })).toBe("Name");
    expect(reasonWords(caught, {})).toBeNull();
  });
});
