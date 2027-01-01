// A QR code drawn in the page as one SVG path: the table sheet's (ADR-0253) and the authenticator's. What it holds
// goes to no server and into no file, log or address. The encoder is `qrcode-generator`, the till's, loaded on
// demand so the console's main bundle does not carry it. Where it cannot be loaded nothing is drawn, so a screen
// always shows the same content as text too.

import { createResource, Show } from "solid-js";

const QUIET_ZONE = 4;

/** The SVG path of a module matrix, one unit square per dark module, inside a quiet zone of four. */
export function modulePath(grid: readonly (readonly boolean[])[]): string {
  let d = "";
  grid.forEach((cells, row) =>
    cells.forEach((dark, col) => {
      if (dark) d += `M${col + QUIET_ZONE} ${row + QUIET_ZONE}h1v1h-1z`;
    }),
  );
  return d;
}

async function matrix(text: string): Promise<boolean[][] | null> {
  try {
    const { default: qrcode } = await import("qrcode-generator");
    // `M` tolerates a scuffed table card; type 0 picks the smallest version that fits.
    const code = qrcode(0, "M");
    code.addData(text);
    code.make();
    const size = code.getModuleCount();
    return Array.from({ length: size }, (_, row) => Array.from({ length: size }, (_, col) => code.isDark(row, col)));
  } catch {
    return null;
  }
}

/** `text` as a QR code, named `label` for a screen reader. */
export function QrCode(props: { text: string; label: string }) {
  const [grid] = createResource(() => props.text, matrix);
  const extent = () => (grid()?.length ?? 0) + QUIET_ZONE * 2;
  return (
    <Show when={grid()}>
      {(cells) => (
        <svg role="img" aria-label={props.label} viewBox={`0 0 ${extent()} ${extent()}`}
          class="h-48 w-48 bg-white" shape-rendering="crispEdges">
          <path d={modulePath(cells())} fill="#000" />
        </svg>
      )}
    </Show>
  );
}
