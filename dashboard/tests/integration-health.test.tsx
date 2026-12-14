// Whether each integration works, in words, and the hub's count (ADR-0270, ux-global #13 and #14).

import { describe, expect, it } from "vitest";

import type { Connection, ConnectionHealth } from "../src/api/schemas";
import { serves } from "../src/screens/hub/IntegrationsCard";
import { healthCount, reasonWords, runWords } from "../src/screens/integrations/health";

const row = (status: ConnectionHealth["status"], reason?: ConnectionHealth["reason"]): ConnectionHealth => ({
  connection_id: `01${status}`,
  status,
  reason,
  runs: [],
});

describe("integration health", () => {
  it("counts the connections that are on, and how many of them work", () => {
    expect(
      healthCount([
        row("INTEGRATION_HEALTH_OK"),
        row("INTEGRATION_HEALTH_ERROR", "INTEGRATION_REASON_UNREACHABLE"),
        row("INTEGRATION_HEALTH_NOT_RUN"),
        row("INTEGRATION_HEALTH_NOT_CONFIGURED", "INTEGRATION_REASON_DISABLED"),
      ]),
    ).toEqual({ ok: 1, of: 3 });
  });

  it("words each reason, and an unknown one as a plain failure", () => {
    expect(reasonWords("INTEGRATION_REASON_UNREACHABLE")).toBe("The provider's address could not be reached");
    expect(reasonWords("INTEGRATION_REASON_SOMETHING_NEW")).toBe("It did not work");
    expect(reasonWords(undefined)).toBe("");
  });

  it("words the cloud's answer to a delivery vendor, and the vendor refusing it", () => {
    const answer = (outcome: "INTEGRATION_RUN_OK" | "INTEGRATION_RUN_ERROR") =>
      runWords({
        connection_id: "01C",
        run_time_ms: 0,
        kind: "INTEGRATION_RUN_ANSWER_OUT",
        outcome,
        reason: outcome === "INTEGRATION_RUN_OK" ? undefined : "INTEGRATION_REASON_VENDOR_REFUSED",
      } as never);
    expect(answer("INTEGRATION_RUN_OK")).toContain("Answer to the provider");
    expect(answer("INTEGRATION_RUN_ERROR")).toContain("The provider refused what the central server sent it");
  });

  it("serves a store by the tenant's, its brand's and its own connections only", () => {
    const at = (scope_level: Connection["scope_level"], scope_id?: string) =>
      ({ connection_id: "01C", scope_level, scope_id }) as Connection;
    expect(serves(at("CONNECTION_SCOPE_TENANT"), "S1", null)).toBe(true);
    expect(serves(at("CONNECTION_SCOPE_STORE", "S1"), "S1", null)).toBe(true);
    expect(serves(at("CONNECTION_SCOPE_STORE", "S2"), "S1", null)).toBe(false);
    expect(serves(at("CONNECTION_SCOPE_BRAND", "B1"), "S1", "B1")).toBe(true);
    expect(serves(at("CONNECTION_SCOPE_BRAND", "B1"), "S1", null)).toBe(false);
  });
});
