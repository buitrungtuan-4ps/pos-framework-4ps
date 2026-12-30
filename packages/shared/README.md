# `packages/shared` — what both front ends share

**Owner** @maintainers-architecture · [ADR-0170](../../docs/adr/0170-repository-layout-code-naming-and-size-rules.md) decision 1

The till (`ui/`) and the console (`dashboard/`) are separate pnpm packages with separate Vite
builds. What they must agree on lives here, once, and each reaches it as `../packages/shared/…`:

| File | What it is | How a front end uses it |
|---|---|---|
| `styles/tokens.css` | The design tokens' entry: it imports the three files below and holds nothing itself | `@import` in `src/app.css` |
| `styles/palette.css` | Every colour and shadow in the three palettes (light, system dark, chosen dark), as plain `:root` properties | through `tokens.css` |
| `styles/scale.css` | Sizes and layers as plain `:root` properties, for values code reads ([ADR-0320](../../docs/adr/0320-one-ui-standard-independent-regions-css-tokens-a-kit-grown-in-slices-and-gates.md) decision 2) | through `tokens.css` |
| `styles/theme.css` | Tailwind's `@theme`: spacing, type, touch, radius, motion, breakpoints, and the colour utilities that forward to the palette | through `tokens.css` |
| `scripts/wcag-contrast.mjs` | The WCAG-AA contrast gate over those tokens ([audit](../../docs/wcag-contrast-audit.md)) | `pnpm contrast`, in `pnpm build` |
| `scripts/i18n-lint.mjs` | No hardcoded user-visible strings ([ADR-0020](../../docs/adr/0020-i18n-runtime.md)) | `pnpm i18n:lint`, in `pnpm build` |
| `scripts/i18n-parity.mjs` | Every locale has the same keys as English | `pnpm i18n:parity`, in `pnpm build` |
| `scripts/token-parity.mjs` | The dark-parity gate: every colour token has a light and both dark values, the dark blocks agree, and every variable a theme utility reads exists ([ADR-0320](../../docs/adr/0320-one-ui-standard-independent-regions-css-tokens-a-kit-grown-in-slices-and-gates.md) decision 9) | `ui/unit/token-parity.test.ts`, in `pnpm test` |
| `a11y/checks.mjs` | What a browser suite asks of a screen as drawn: axe-core's WCAG rules in both themes, a scroll area no keyboard reaches, and an element that acts on a click without being a control ([ADR-0383](../../docs/adr/0383-axe-core-checks-every-screen-in-the-browser-suites.md)). The caller hands in axe-core's script | `ui/tests/axe.spec.mjs`, `ui/tests/guest.spec.mjs` and `dashboard/tests/axe.mjs` |
| `a11y/planted-faults.html` | One of each fault those checks must name, each `id` the rule that finds it | `ui/tests/axe.spec.mjs` |
| `eslint/size.mjs` | ESLint's size rules ([ADR-0172](../../docs/adr/0172-eslint-checks-the-front-ends.md)) | imported by `eslint.config.mjs` |
| `scripts/eslint-baseline.mjs` | Writes and checks a front end's `eslint-baseline.json` | `pnpm lint` |
| `time/weekly-windows.ts` | A weekly window (`PublishedSchedule`) as both front ends show it: `HH:MM` ↔ minutes, mask ↔ weekdays, the one-line summary in the caller's words | imported as `../../../packages/shared/time/weekly-windows` by the till's item tile, the console's Campaigns and its sale windows, each passing its own `weekday.*` strings |
| `i18n/wording.ts` | Whether a text HQ wrote may stand in for a shipped message ([ADR-0273](../../docs/adr/0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md) decision 2): its length, no markup, sound ICU, the same arguments. The caller hands in its parser | the till, `ui/src/i18n/overrides.ts`, on every text it reads; the console, `dashboard/src/lib/wording.ts`, before it saves one |
| `format/money.js` (+ `money.d.ts`) | Money as a person reads it ([ADR-0322](../../docs/adr/0322-the-currency-symbol-and-its-position-join-the-published-number-format.md)): an integer `amount_minor` drawn from its digits in the store's published marks, with the symbol where the store's `number_format` puts it and the ISO code where it names none. A plain ES module, so the guest page can load it unbuilt | the till: `ui/src/lib/money.ts` re-exports it and the store's `formatAmount` binds it to the published format; the console and the guest page adopt it in their own changes |
| `format/money-vectors.json` | The formatter's test vectors: amount, exponent, format, the string `formatMoney` draws, and the signed figure the receipt prints after the ISO code | read by `ui/unit/shared-money.test.ts`, by `ui/unit/money-format.test.ts` (the till draws them) and by the receipt's Rust test, `crates/pos-edge-printing/src/printing/tests/money_vectors.rs` |

## Rules

- **No copies.** `cargo xtask mirrored-files` fails if one of these files is missing here, or if a
  copy appears in `ui/` or `dashboard/`.
- **Nothing here imports a package.** This directory has no `node_modules`. A script runs from the
  front end's root and resolves `typescript` or `eslint` from there; `eslint/size.mjs` is handed
  ESLint's pieces by the `eslint.config.mjs` that calls it.
- **The cloud image copies this directory** beside `dashboard/` (`deploy/Dockerfile`). The
  `dashboard` CI job builds from just those two, so a file here that reads anything else fails in
  CI, not in the image.

## How to test

From `ui/` or `dashboard/`: `pnpm build` runs the gates, and `pnpm lint` runs ESLint. The money
formatter's vectors run in `pnpm test` from `ui/` and from `dashboard/` (`tests/money.test.tsx`, the
console's figures in the reader's marks), and in `cargo test -p pos-edge-printing`.
