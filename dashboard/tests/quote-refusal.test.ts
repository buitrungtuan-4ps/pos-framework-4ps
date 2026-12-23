// The cloud's quote refusals (#1646) in the operator's words: each reason the `422` names, and the
// server's own message for anything else.

import { beforeEach, describe, expect, it } from "vitest";

import { ApiError } from "../src/api/client";
import { quoteRefusal } from "../src/api/quote";
import { setLocale } from "../src/i18n";

const refused = (reason: string, field = "menu_item_id") =>
  new ApiError(422, "refused", "INVALID_ARGUMENT", [{ field, reason }]);

describe("a quote refusal", () => {
  beforeEach(() => setLocale("en"));

  it("names each reason the store would refuse a line for", () => {
    expect(quoteRefusal(refused("NOT_SOLD_ALONE"))).toBe("This item is sold only as an option, not on its own.");
    expect(quoteRefusal(refused("OPEN_PRICE"))).toContain("typed by the cashier");
    expect(quoteRefusal(refused("INVALID_CHOICES", "modifier_choices"))).toContain("break a group's rule");
    expect(quoteRefusal(refused("NOT_PUBLISHED", "store_id"))).toContain("no tax table");
  });

  it("is read in the operator's language", () => {
    setLocale("vi");
    expect(quoteRefusal(refused("NOT_SOLD_ALONE"))).toBe("Món này chỉ bán như một lựa chọn, không bán riêng.");
  });

  it("leaves any other failure, and a reason this console does not know, to the server's message", () => {
    expect(quoteRefusal(refused("INVALID_VALUE"))).toBeNull();
    expect(quoteRefusal(new ApiError(403, "no"))).toBeNull();
    expect(quoteRefusal(new Error("network"))).toBeNull();
  });
});
