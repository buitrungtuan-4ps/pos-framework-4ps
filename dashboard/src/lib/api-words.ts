// A refusal from the cloud in the operator's language (GAPS-AY, the console half of ADR-0294's
// "say what is wrong").
//
// The cloud answers in the AIP-193 envelope: an HTTP code, a `status` token (`INVALID_ARGUMENT`,
// `NOT_FOUND`, …), an English `message`, and `details` naming each offending `field` with a
// `reason` token (`REQUIRED`, `NOT_ON_MENU`, …). The console showed the English `message` raw, so a
// Vietnamese HQ read English at every refusal. Now:
//
// - **the primary line** is the console's own sentence: for the first detail whose reason it knows,
//   that reason's; otherwise the `status` token's; a network failure says it is one;
// - **the server's text** stays, as a second line, because it names the field and the value — the
//   part an operator or a support engineer needs to fix the input — and as the only line when the
//   console knows neither the reason nor the status (a newer cloud, or a plain-text answer).
//
// A screen that already reworded a refusal in its own words marks the error `worded`, and that
// sentence is shown as it is. A table of reasons for one screen's own sentences (a quote's, a fee's)
// uses [`reasonWords`] with its own table, the same lookup.

import { ApiError } from "../api/client";
import { t, tFromServer, type MessageKey } from "../i18n";

/** The sentence for each AIP-193 status token the cloud sends. */
const STATUS_WORDS: Readonly<Record<string, MessageKey>> = {
  INVALID_ARGUMENT: "errors.status.INVALID_ARGUMENT",
  NOT_FOUND: "errors.status.NOT_FOUND",
  ALREADY_EXISTS: "errors.status.ALREADY_EXISTS",
  PERMISSION_DENIED: "errors.status.PERMISSION_DENIED",
  UNAUTHENTICATED: "errors.status.UNAUTHENTICATED",
  FAILED_PRECONDITION: "errors.status.FAILED_PRECONDITION",
  RESOURCE_EXHAUSTED: "errors.status.RESOURCE_EXHAUSTED",
  UNAVAILABLE: "errors.status.UNAVAILABLE",
  INTERNAL: "errors.status.INTERNAL",
  VERSION_MISMATCH: "errors.status.VERSION_MISMATCH",
  UNPROCESSABLE: "errors.status.UNPROCESSABLE",
};

/** The sentence for each detail reason the cloud names often enough to be worth one. */
export const REASON_WORDS: Readonly<Record<string, MessageKey>> = {
  REQUIRED: "errors.reason.REQUIRED",
  OUT_OF_RANGE: "errors.reason.OUT_OF_RANGE",
  INVALID_FORMAT: "errors.reason.INVALID_FORMAT",
  INVALID_VALUE: "errors.reason.INVALID_VALUE",
  INVALID_ENUM_VALUE: "errors.reason.INVALID_ENUM_VALUE",
  MALFORMED: "errors.reason.MALFORMED",
  TOO_LONG: "errors.reason.TOO_LONG",
  TOO_MANY: "errors.reason.TOO_MANY",
  WRONG_KIND: "errors.reason.WRONG_KIND",
  MUTUALLY_EXCLUSIVE: "errors.reason.MUTUALLY_EXCLUSIVE",
  MISSING_DEPENDENT_FIELD: "errors.reason.MISSING_DEPENDENT_FIELD",
  UNKNOWN_REFERENCE: "errors.reason.UNKNOWN_REFERENCE",
  CONFIRMATION_REQUIRED: "errors.reason.CONFIRMATION_REQUIRED",
  ALREADY_EXISTS: "errors.reason.ALREADY_EXISTS",
  NOT_FOUND: "errors.reason.NOT_FOUND",
  NOT_PUBLISHED: "errors.reason.NOT_PUBLISHED",
  NOT_ON_MENU: "errors.reason.NOT_ON_MENU",
  COUNTRY_NOT_CARRIED: "errors.reason.COUNTRY_NOT_CARRIED",
  NOT_AVAILABLE: "errors.reason.NOT_AVAILABLE",
  TAX_RATE_NOT_CONFIGURED: "errors.reason.TAX_RATE_NOT_CONFIGURED",
  CURRENCY_MISMATCH: "errors.reason.CURRENCY_MISMATCH",
};

/**
 * The sentence for the first of `caught`'s details whose reason `table` knows, or `null`: a refusal
 * this table has no words for, or no refusal at all.
 */
export function reasonWords(
  caught: unknown,
  table: Readonly<Record<string, MessageKey>> = REASON_WORDS,
): string | null {
  if (!(caught instanceof ApiError)) {
    return null;
  }
  // `?? []`: a test double of `ApiError` may carry no details at all.
  const key = (caught.details ?? []).map((detail) => table[detail.reason]).find((found) => found !== undefined);
  return key === undefined ? null : t(key);
}

/** Whether the cloud refused for `reason`, one of its own words such as `EMPTY_NOT_ALLOWED`. */
export function refusedFor(caught: unknown, reason: string): boolean {
  return caught instanceof ApiError && (caught.details ?? []).some((detail) => detail.reason === reason);
}

/** A failure in words: the console's sentence, and the server's text under it when it adds to it. */
export interface ApiWords {
  readonly primary: string;
  readonly detail: string | null;
}

/** `caught` in the operator's language (see the top of this file). */
export function apiWords(caught: unknown): ApiWords {
  if (!(caught instanceof ApiError)) {
    // A rejected `fetch` is a `TypeError`: the cloud never answered.
    return caught instanceof TypeError
      ? { primary: t("errors.network"), detail: String(caught) }
      : { primary: String(caught), detail: null };
  }
  if (caught.worded === true) {
    return { primary: caught.message, detail: null };
  }
  // A refusal that names the missing permission says which, by its label (ADR-0294 decision 4).
  if (caught.canonical === "PERMISSION_DENIED" && typeof caught.missingPermission === "string") {
    return { primary: youNeed(caught.missingPermission), detail: null };
  }
  // A stale save is "someone else saved first" whatever token carried it (ADR-0094's `412`).
  const token = caught.status === 412 ? "VERSION_MISMATCH" : caught.canonical;
  const statusKey = typeof token === "string" ? STATUS_WORDS[token] : undefined;
  const primary = reasonWords(caught) ?? (statusKey === undefined ? null : t(statusKey));
  if (primary === null) {
    return { primary: caught.message, detail: null };
  }
  return { primary, detail: caught.message === "" || caught.message === primary ? null : caught.message };
}

/** "You need: <label>. Ask someone who holds it." for a permission id, its label in the operator's language. */
export function youNeed(permissionId: string): string {
  return t("errors.youNeed", { permission: tFromServer(`permission.${permissionId}`, permissionId) });
}
