# Noto Sans, served by the edge

The till's typeface ([ADR-0341](../../../docs/adr/0341-the-till-draws-in-noto-sans-served-by-its-edge.md)).
Six variable `woff2` subsets of **Noto Sans** (version 2.015). `typeface.css` declares a face for each
one, with its `unicode-range`. Vite hashes them into `dist/assets/`, the edge embeds them in its
binary, and the edge serves them `immutable`. They are the console's files (`dashboard/public/fonts`),
byte for byte.

| File | Subset | Bytes |
| --- | --- | --- |
| `noto-sans-latin.woff2` | Latin | 35,820 |
| `noto-sans-latin-ext.woff2` | Latin Extended | 167,960 |
| `noto-sans-vietnamese.woff2` | Vietnamese | 14,456 |
| `noto-sans-cyrillic.woff2` | Cyrillic | 20,080 |
| `noto-sans-cyrillic-ext.woff2` | Cyrillic Extended | 70,680 |
| `noto-sans-greek.woff2` | Greek | 21,776 |

**A till downloads only what it paints.** An English till fetches 35,820 bytes. A Vietnamese till
fetches 50,276 bytes, once per release. A subset whose script no screen shows is never fetched; it
only adds to the binary. Each file is the variable font, so one download carries every weight.

Japanese is not bundled. It keeps the device's own face under the `:lang(ja)` stack in `app.css`
(ADR-0341 decision 6). Any other script needs its own record, and a new entry in
`scripts/bundle-budget.mjs`, which fails on a font file that belongs to no listed script.

## Provenance and licence

Fetched from Google Fonts (`fonts.googleapis.com/css2?family=Noto+Sans:wght@100..900`, family
version v42) on 2026-12-28. The SHA-256 of each file matches the console's copy, fetched on
2026-09-15. Noto Sans is licensed under the **SIL Open Font License 1.1**. The full text is
[`public/fonts/OFL.txt`](../../public/fonts/OFL.txt), which Vite copies into `dist/`, so it is
inside the edge binary next to the fonts, served at `/fonts/OFL.txt`.

## Refreshing

Fetch the CSS with a modern browser's `User-Agent` (Google serves `woff2` only to browsers that
support it). Take the URL for each subset in the table above and save it under that subset's name.
Copy each `unicode-range` into `typeface.css`, and keep Vietnamese after Latin Extended. Refresh the
console's copy in the same pull request, so the two surfaces keep drawing the same face. Then run
`pnpm build && pnpm budget`: it fails if a script grows past its ceiling.
