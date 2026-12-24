# ADR-0271 — A new language, and right-to-left scripts

**Status** Accepted 2026-12-09 under the owner's approval of UX Phase 4; superseded in part by [ADR-0273](0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md) (decision 1: a language may ship AI-drafted, disclosed, and HQ corrects its wording from the console) · **Owner** @maintainers-architecture ·
**Date** 2026-12-09 · UX Phase 4 ("Sẵn sàng đa quốc gia") · Extends
[ADR-0020](0020-i18n-runtime.md) · Relates to [ADR-0074](0074-localization-and-tax.md),
[ADR-0105](0105-a-country-pack-is-values.md)

## Context

The till and the console speak English and Vietnamese. The Japanese pack declares `ja`, which no
front end has (ux-global finding 22), and a store in the Gulf would need Arabic, which is written
right to left. Nothing sets `dir` on a page, and about 180 class names in the two front ends place
things by left and right (`ml-2`, `text-right`, `border-l`, `right-0`), so a right-to-left page
would be a mirror with its margins and alignments on the wrong side.

[`docs/languages.md`](../languages.md) already says how a language is added and what a missing
message does. It does not say what makes a language *ready*, how a right-to-left one is laid out,
or what may ship before a translation is done.

## Options considered

1. **Ship machine-translated `ja` and `ar` now.** Fast, and against the register's rule that a
   machine translation is never a product string. A wrong word on a tax receipt or a refusal is
   worse than English.
2. **Wait until a translation arrives, then do everything.** The layout work would start the day
   a store needs it.
3. **Do the cheap, safe groundwork now, gate what would regress, and add a language only with its
   reviewed catalogue** (chosen).

## Decision

1. **A language is ready when both catalogues are complete and reviewed.** The register
   (`packages/shared/i18n/languages.json`) and `cargo xtask i18n` stay the gate: every key `en.json`
   has, the settings' words among them, reviewed by a native speaker. No stub catalogue is listed
   in the register or offered in a language picker. A draft lives outside the repository until it
   is reviewed (`docs/languages.md`).
2. **Fallback stays per key**: a missing key shows the English message (ADR-0020). A device whose
   store names a language it has no catalogue for keeps the language it shows.
3. **Direction follows the locale.** Each front end sets `<html dir>` with `lang`, from one
   function per front end: `rtl` for a language written right to left (Arabic, Hebrew, Persian,
   Urdu, read from `Intl.Locale` where the browser answers, else from that list), `ltr` for every
   other. With `en` and `vi` it is always `ltr`, so nothing changes on screen today.
4. **Layout is written in logical terms.** New code uses Tailwind's logical utilities: `ms-`/`me-`
   for margins, `ps-`/`pe-` for padding, `start-`/`end-` for position, `text-start`/`text-end`,
   `border-s`/`border-e` and `rounded-s`/`rounded-e`. They are identical to the physical ones in a
   left-to-right page. Each front end has a unit test that counts physical-direction classes in
   `src/` and fails when the count rises above its recorded figure, which only ever goes down.
   The shared components (`components/ui.tsx`, `components/kit.tsx` in the console; the status bar
   in the till) move first.
5. **Numbers, dates and money go through the locale and the store.** The till already writes money
   with the store's pack separators and the console writes dates with its own picker. A language
   adds no format of its own: digits stay Latin (as Japanese and Gulf receipts print them), the
   currency's symbol and position come from the pack, and a date uses `Intl.DateTimeFormat` with
   the language's tag.
6. **Which screens need right-to-left work.** The till's order, shift, kitchen, today and pay
   screens, and the console's reports (drawer table, revenue, delivery, X/Z, product mix) hold
   most of the physical classes today. Each is checked in a right-to-left page before an Arabic
   catalogue is listed, as part of that language's own change.

## Consequences accepted

- No dependency, route, event, port or `pos-proto` change. `dir` is `ltr` for every language
  shipped today.
- Two new unit tests hold a ratchet on physical-direction classes. A change that must add one
  lowers another, or uses the logical class.
- Japanese and Arabic are not offered until their reviewed catalogues land; the console keeps
  saying which languages exist.
