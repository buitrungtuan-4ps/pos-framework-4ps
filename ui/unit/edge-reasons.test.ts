// Every refusal the edge names by a token reaches the cashier in the cashier's language, never as
// the edge's English sentence (AGENTS.md §2: no hard-coded user-visible string). The tokens are read
// from the edge's own source, so a refusal added there without words here fails this test rather
// than reaching a screen in English.

import { describe, expect, it } from "vitest";

import { ApiError } from "../src/api/client";
import { errorMessage } from "../src/lib/errors";

// The edge's source, as text, the way `edge-write-coverage.test.ts` reads the till's.
const EDGE_SOURCES: Readonly<Record<string, string>> = import.meta.glob("../../crates/pos-edge/src/**/*.rs", {
  query: "?raw",
  import: "default",
  eager: true,
});

/** Tokens translated somewhere other than the shared table, each with where and why. */
const ELSEWHERE: Readonly<Record<string, string>> = {
  // The records screen names the field the package refused (`screens/Records.tsx`).
  CUSTOM_ENTRY_REFUSED: "translated by the records screen",
  // The client turns it into the kiosk's own exit refusal (`api/client.ts`).
  KIOSK_EXIT_NOT_ALLOWED: "handled by the client",
  // A 308 redirect to HTTPS, which the browser follows; nothing shows it.
  STORE_LAN_HTTPS_REQUIRED: "a redirect the browser follows",
  // A file download link on the trust page, never read by a screen.
  STORE_LAN_ROOT_ABSENT: "a download, not a read",
};

/** The tokens the edge refuses with: `error_reason`'s and `domain_reason`'s, and every `refusal(…)` and reason header. */
function edgeTokens(): string[] {
  const tokens = new Set<string>();
  const http = EDGE_SOURCES["../../crates/pos-edge/src/http/mod.rs"] ?? "";
  const start = http.indexOf("pub(crate) fn error_reason");
  // `error_reason` and the `domain_reason` it hands a domain rule to, which follows it.
  const body = http.slice(start, http.indexOf("\n}\n", http.indexOf("fn domain_reason", start)));
  for (const match of body.matchAll(/"([A-Z][A-Z0-9_]+)"/g)) tokens.add(match[1]!);
  for (const source of Object.values(EDGE_SOURCES)) {
    for (const match of source.matchAll(/refusal\(\s*StatusCode::\w+,\s*"([A-Z][A-Z0-9_]+)"/g)) tokens.add(match[1]!);
    for (const match of source.matchAll(/ERROR_REASON_HEADER,\s*HeaderValue::from_static\("([A-Z][A-Z0-9_]+)"\)/g)) {
      tokens.add(match[1]!);
    }
  }
  return [...tokens].sort();
}

describe("a refusal the edge names", () => {
  it("finds the edge's tokens, so a broken reader cannot pass by finding none", () => {
    expect(edgeTokens().length).toBeGreaterThan(80);
  });

  it("is shown in the cashier's words, not the edge's English sentence", () => {
    const sentence = "an English sentence from the edge";
    const untranslated = edgeTokens().filter(
      (token) => !(token in ELSEWHERE) && errorMessage(new ApiError(400, sentence, token)) === sentence,
    );
    expect(untranslated).toEqual([]);
  });
});
