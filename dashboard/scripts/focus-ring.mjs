// The console paints its focus ring in the shared `--focus`, and only that.
//
// `packages/shared/scripts/wcag-contrast.mjs`, which runs first in `pnpm contrast`, gates the shared
// `--focus` token: 3:1 on every ground the ring is drawn over and at least 90 degrees of hue from
// `danger`. That gate only means something if the console paints that token, so this checks two
// things in `src/app.css`: its `:focus-visible` rule draws in `--color-focus`, and it does not declare
// a `--focus` of its own, which would paint a value the gate never saw.

import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const APP = readFileSync(
    fileURLToPath(new URL("../src/app.css", import.meta.url)),
    "utf8",
);

const failures = [];
if (!/:focus-visible\s*\{[^}]*outline:[^;}]*var\(--color-focus\)/.test(APP)) {
    failures.push(
        "app.css `:focus-visible` does not draw its outline in `--color-focus`",
    );
}
if (/--focus\s*:/.test(APP)) {
    failures.push(
        "app.css declares its own `--focus`; the shared palette.css carries it",
    );
}

if (failures.length > 0) {
    for (const failure of failures) {
        console.error(`  FAIL  ${failure}`);
    }
    process.exit(1);
}
console.log(
    "focus-ring: ok — app.css draws the ring in the shared `--focus` and declares no copy.",
);
