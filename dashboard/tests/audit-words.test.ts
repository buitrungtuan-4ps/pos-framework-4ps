// An audit action is said as a sentence (UX Phase 1, ux-hq #32, ux-global #8): the trail and the
// screens' histories listed `config.integrations.publish` and `floor.table.update`.

import { afterEach, describe, expect, it } from "vitest";

import { setLocale } from "../src/i18n";
import { auditSentence } from "../src/lib/audit-words";

describe("an audit action", () => {
  afterEach(() => setLocale("en"));

  it("reads as what was done to what, in the console's language", () => {
    expect(auditSentence("config.integrations.publish")).toBe("Integrations published");
    expect(auditSentence("floor.table.update")).toBe("Table changed");
    setLocale("vi");
    expect(auditSentence("config.tax.publish")).toBe("Thuế suất: đã áp dụng");
    expect(auditSentence("menu_item.create")).toBe("Món: đã tạo");
  });

  it("keeps its code where the console has no words for it", () => {
    expect(auditSentence("subject.lookup")).toBe("subject.lookup");
    expect(auditSentence("config.lease.settle")).toBe("config.lease.settle");
  });
});
