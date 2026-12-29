// The two session calls that read their own answers (`api/client.ts`): a store server that failed is not a
// wrong PIN, and a sign-out it did not make is not a sign-out.

import { afterEach, describe, expect, it, vi } from "vitest";

import { api, ApiError } from "../src/api/client";
import { t } from "../src/i18n";
import { errorMessage } from "../src/lib/errors";

afterEach(() => vi.unstubAllGlobals());

const answer = (status: number, body: string | null = null, headers: Record<string, string> = {}) =>
  vi.stubGlobal("fetch", async () => new Response(body, { status, headers }));

describe("a sign-in", () => {
  it("the store server failed to answer is its failure, said in the till's language", async () => {
    answer(503, "could not record the sign-in");
    const caught = await api.signIn("S01", "1234").catch((error: unknown) => error);
    expect(caught).toBeInstanceOf(ApiError);
    expect(errorMessage(caught)).toBe(t("error.internal"));
  });

  it("refused for its PIN still says how many tries are left", async () => {
    answer(401, JSON.stringify({ outcome: "wrong", remaining: 2 }));
    expect(await api.signIn("S01", "0000")).toMatchObject({ ok: false, outcome: "wrong", remaining: 2 });
  });
});

describe("a sign-out", () => {
  it("the store server did not make is thrown", async () => {
    answer(503);
    await expect(api.signOut()).rejects.toBeInstanceOf(ApiError);
  });

  it("with nobody signed in any more is one made", async () => {
    answer(204);
    await api.signOut();
    answer(403, "sign in to act on this device");
    await api.signOut();
  });
});
