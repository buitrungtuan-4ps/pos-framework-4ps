# ADR-0341 — The till draws in Noto Sans, served by its edge

**Status** Accepted 2026-12-28 (the owner approved Phase 6) · **Owner** @maintainers-architecture ·
**Date** 2026-12-28 · Relates to [ADR-0018](0018-http-websocket-stack.md),
[ADR-0138](0138-the-edge-compresses-what-it-sends.md),
[ADR-0198](0198-a-store-reaches-the-internet-only-through-the-cloud.md),
[ADR-0320](0320-one-ui-standard-independent-regions-css-tokens-a-kit-grown-in-slices-and-gates.md)
decision 9

## Context

- The till asks for `ui-sans-serif, system-ui, …` (`ui/src/app.css`) and gets Segoe on Windows,
  Roboto on Android, SF on iOS and whatever a Linux store PC has: four widths for one bill line,
  and Vietnamese stacked marks (ặ, ỗ) drawn differently by each face, or not at all.
- The console has self-hosted Noto Sans since Wave 4 · PR-2: six variable `woff2` subsets of Google
  Fonts family v42 (Noto Sans 2.015) under `dashboard/public/fonts`, each with a `unicode-range`,
  36 kB for an English page and 50 kB for a Vietnamese one. Google serves the same bytes today.
- The till is embedded in `pos_edge` (ADR-0018). Vite's hashed files under `assets/` are served
  `immutable`, and `font/woff2` is already a known type. The till may connect to its edge alone
  (ADR-0198), so a font CDN is not an option, and a store must draw with no internet.
- The till's catalogues are `en`, `vi` and `ja`. Noto Sans JP (variable) is 120 slices,
  5,019,896 bytes; the `ja` catalogue alone touches 40 of them, 720,768 bytes.
- Noto is under the SIL OFL 1.1, which asks that the licence travel with the font. `deny.toml`
  governs crates only; no tool tracks a front-end asset's licence.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Keep the system stack | The problem above stays |
| B | **The console's six Noto Sans subsets, bundled by Vite, served by the edge** | +331 kB in every edge binary; every till's text metrics shift once |
| C | B plus Noto Sans JP's 120 slices | +5.0 MB in every store's binary and update, in every country |
| D | Static files per weight | One file per weight per subset; the variable file already covers 100–900 |
| E | Load from a font CDN | Forbidden by ADR-0198; fails offline |

**B.** C is left to the owner (decision 6).

## Decision

1. **The typeface is a token.** `--font-sans` in `packages/shared/styles/theme.css`: `"Noto Sans"`,
   then the system stack. The till's body reads it. The console's own body stack is the same and
   is not changed here.
2. **The files are the console's six subsets, byte for byte** (latin, latin-ext, vietnamese,
   cyrillic, cyrillic-ext, greek), fetched from Google Fonts into `ui/src/fonts/` with a README of
   provenance and bytes. A second copy, not a shared one: the guest page would be the third.
3. **A script's file loads only when it is painted.** `@font-face` in `ui/src/fonts/typeface.css`,
   `font-weight: 100 900`, `font-display: swap`, a `unicode-range` each, Vietnamese declared after
   Latin Extended so a Vietnamese letter comes from the 14 kB file. No preload. A Vietnamese till
   fetches 50 kB once; a script no screen shows is never fetched. No setting chooses it.
4. **The edge serves them as it serves the bundle.** Vite hashes them into `assets/`, rust-embed
   puts them in the binary, the edge answers `immutable` with `font/woff2`: offline, cached until
   the next release, versioned with it. No Rust change. The licence text is `ui/public/fonts/OFL.txt`,
   so it is in the binary beside the fonts, served at `/fonts/OFL.txt`.
5. **Fonts have a byte ceiling per script**, in `ui/scripts/bundle-budget.mjs` (`pnpm budget`):
   Latin (latin + latin-ext), Vietnamese, Cyrillic, Greek, and a total, each stated beside its
   measurement; a built font file that matches no script fails, so no CJK slice slips in. The
   till entry ceiling (217,088 bytes gzip) is unchanged; the `@font-face` rules fit inside it.
6. **Japanese keeps the system face for now.** Under `:lang(ja)` the stack names Noto Sans CJK JP,
   Hiragino and Yu Gothic before `system-ui`, so Latin and digits stay Noto and kana and kanji come
   from the device. Bundling Noto Sans JP (option C, or a subset, or a pack only Japanese stores
   receive) is the owner's decision. Thai, Devanagari and Arabic join decision 5's list when a
   country module needs them, each with its own record.
7. **Scope is `ui/`**: the till, the kitchen display, the kiosk and the staff phone build. The
   console already draws in Noto Sans; the guest page (`guest/`, served unbuilt by the cloud) is
   not in scope.

## Consequences accepted

- **UX:** one face on every store PC and tablet, with tabular figures and Vietnamese marks that
  match; the till's look changes once on every store (an upgrade note), and kit baselines are
  redrawn. Until the file arrives over the LAN, the first paint is in the system face.
- **Multi-country, nothing hardcoded:** which file loads follows the text painted; no country,
  language or store is named in code. The one per-script rule is the `:lang(ja)` stack.
- **Performance:** no font on any tap path; a file loads at most once per release per device. The
  entry budget is unchanged; the edge binary grows by 331 kB.
- Two copies of the same six files live in the repository until a third surface takes them.
