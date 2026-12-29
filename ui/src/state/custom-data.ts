// The running package's data part (ADR-0194): its custom fields, object types and lists, as
// `GET /api/package` answers it in `running.data`. The records screen enters values against it, and
// the edge re-checks every value; a store on the default package declares none.

import { createSignal } from "solid-js";

import type { CustomField, PackageData } from "../api/schemas";

const NONE: PackageData = {};

// The same data read again keeps the objects already shown. The till applies the data part from
// its snapshot at start and again when the edge answers, and each answer parses into new objects:
// the records form lists its fields by object, so every re-read rebuilt its inputs, and a value
// typed into one in that instant went to an input no longer on the screen (found in CI: the
// personal-value replay saw Save enabled, its typed note lost, with no consent asked).
const [data, setData] = createSignal<PackageData>(NONE, {
  equals: (held, next) => held === next || JSON.stringify(held) === JSON.stringify(next),
});

/** Takes the data part a `GET /api/package` answer carries, or none. */
export function applyCustomData(body: unknown): void {
  const running = (body as { running?: { data?: PackageData } | null } | null)?.running;
  setData(running?.data ?? NONE);
}

/** The running package's data part. */
export const customData = data;

/** The fields the running package declares on `object`, not retired. */
export function fieldsOn(fields: readonly CustomField[], object: string): CustomField[] {
  return fields.filter((field) => field.object === object && field.deprecated !== true);
}

/** The object types a new record may be entered for: those not deprecated. */
export function enterableTypes() {
  return (data().object_types ?? []).filter((kind) => kind.deprecated !== true);
}
