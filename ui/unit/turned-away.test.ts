// The edge's two gates and what the till makes of them (`api/client.ts`, `lib/errors.ts`). The browser
// half, the lock and the screens it leads to, is in the replays ("a sign-in that lapsed …").

import { afterEach, describe, expect, it, vi } from "vitest";

import { api, ApiError, type GateRefusal, whenTurnedAway } from "../src/api/client";
import { t } from "../src/i18n";
import { errorMessage } from "../src/lib/errors";

afterEach(() => {
  whenTurnedAway(null);
  vi.unstubAllGlobals();
});

/** What the till hears, and says, of a request answered `status` with `reason`. */
async function answered(status: number, reason: string | null, send: () => Promise<unknown>) {
  const heard: GateRefusal[] = [];
  whenTurnedAway((refusal) => heard.push(refusal));
  const headers: Record<string, string> = reason === null ? {} : { "pos-error-reason": reason };
  vi.stubGlobal("fetch", async () => new Response("the edge's English", { status, headers }));
  const caught = await send().catch((error: unknown) => error);
  expect(caught).toBeInstanceOf(ApiError);
  return { heard, said: errorMessage(caught) };
}

describe("a request the edge turned away", () => {
  it("for want of a sign-in is heard, act or read, and said in the till's language", async () => {
    expect(await answered(403, null, () => api.cleanTable("t1"))).toEqual({
      heard: [{ gate: "signed_in", act: true }],
      said: t("error.sign_in_ended"),
    });
    expect((await answered(403, null, () => api.sync())).heard).toEqual([{ gate: "signed_in", act: false }]);
  });

  it("for want of a pairing is heard, and said in the till's language", async () => {
    expect(await answered(401, null, () => api.cleanTable("t1"))).toEqual({
      heard: [{ gate: "paired", act: true }],
      said: t("error.device_not_paired"),
    });
  });

  it("for want of a permission, or of a good activation code, leaves the person where they are", async () => {
    expect((await answered(403, "PERMISSION_DENIED", () => api.mintPairingCode())).heard).toEqual([]);
    expect((await answered(401, "ACTIVATION_REFUSED", () => api.activate("code"))).heard).toEqual([]);
  });
});
