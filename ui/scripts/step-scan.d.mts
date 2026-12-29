// Types for `step-scan.mjs`, so `unit/step-scan.test.ts` can import it under the till's strict tsconfig.

import type { SourceFile } from "typescript";

/** What one source file says: the actions its handlers call, those marked by `data-step`, its outcome marks. */
export interface Scanned {
  actions: Set<string>;
  marked: Set<string>;
  outcomes: Set<string>;
  parseError?: string;
}

export function parse(path: string, text: string): SourceFile;
export function parseError(source: SourceFile): string | null;
export function tapActions(path: string, text: string): Scanned;
export function scanPart(at: {
  route: string;
  component: string;
  screenText: string;
  registryText?: string;
  part: string;
  read: (path: string) => string | null;
}): (Scanned & { component: string; error?: undefined }) | { error: string };
