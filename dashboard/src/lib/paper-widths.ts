// The paper a printer takes (ADR-0160). On the wire it is a plain string token, which the cloud
// holds to the three below and refuses any other.

/**
 * A paper this console can label: 80 mm at 42 characters a line, 80 mm at 48, or 58 mm at 32.
 */
export type KnownPaperWidth =
  | "PAPER_WIDTH_MILLIMETRES_80"
  | "PAPER_WIDTH_MILLIMETRES_80_COLUMNS_48"
  | "PAPER_WIDTH_MILLIMETRES_58";

/** The papers an operator can pick, in the order the printer form offers them. */
export const PAPER_WIDTHS: readonly KnownPaperWidth[] = [
  "PAPER_WIDTH_MILLIMETRES_80",
  "PAPER_WIDTH_MILLIMETRES_80_COLUMNS_48",
  "PAPER_WIDTH_MILLIMETRES_58",
];
