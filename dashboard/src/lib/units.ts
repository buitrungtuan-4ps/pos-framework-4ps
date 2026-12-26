// The units an ingredient is stocked in (ADR-0079, `pos-proto` `UnitOfMeasure`). On the wire a unit
// is an open token (`lib/tokens.ts`): one a newer cloud added reads as a plain string, which a screen
// shows raw and a form keeps.

/** A unit of measure this console can label. */
export type KnownUnitOfMeasure =
  | "UNIT_OF_MEASURE_GRAM"
  | "UNIT_OF_MEASURE_KILOGRAM"
  | "UNIT_OF_MEASURE_MILLILITER"
  | "UNIT_OF_MEASURE_LITER"
  | "UNIT_OF_MEASURE_PIECE";

/** The units of measure an ingredient can be stocked in, for the picker. */
export const UNITS: readonly KnownUnitOfMeasure[] = [
  "UNIT_OF_MEASURE_GRAM",
  "UNIT_OF_MEASURE_KILOGRAM",
  "UNIT_OF_MEASURE_MILLILITER",
  "UNIT_OF_MEASURE_LITER",
  "UNIT_OF_MEASURE_PIECE",
];
