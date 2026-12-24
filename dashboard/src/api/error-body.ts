// Reading the parts of an AIP-193 error body that `ApiError` keeps beyond its message: the field-level
// `details`, and the permission a `PERMISSION_DENIED` names as missing (ADR-0294 decision 4).

import type { ApiErrorDetail } from "./client";

// Reads the envelope's `details` array, keeping only entries that carry both halves. Tolerant by
// design: this is an *error* path, and losing a server's message to a strict parse of a field we do
// not even need would replace useful information with none, at the worst possible moment.
export function errorDetails(raw: unknown): ApiErrorDetail[] {
  if (!Array.isArray(raw)) {
    return [];
  }
  return raw.flatMap((entry) => {
    if (entry === null || typeof entry !== "object") {
      return [];
    }
    const { field, reason } = entry as Partial<ApiErrorDetail>;
    return typeof field === "string" && typeof reason === "string" ? [{ field, reason }] : [];
  });
}

/** The permission id an error body's `missing_permission` names, or `null`. */
export function missingPermissionOf(raw: unknown): string | null {
  return typeof raw === "string" && raw !== "" ? raw : null;
}
