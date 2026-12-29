# UI languages

**Status** Accepted · **Owner** @maintainers-architecture · **Last reviewed** 2026-12-10

Which languages the till (`ui/`) and the console (`dashboard/`) speak, how a language is added, and
what a person sees when a message is missing. The runtime is
[ADR-0020](adr/0020-i18n-runtime.md): ICU MessageFormat, with `en` the floor.

## The register

[`packages/shared/i18n/languages.json`](../packages/shared/i18n/languages.json) lists the supported
languages: today `en`, `vi` and `ja`. A language is listed only when **both** front ends ship a
complete catalogue for it, `src/i18n/<language>.json`.

A catalogue may be drafted by an AI ([ADR-0273](adr/0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md),
which supersedes ADR-0271 decision 1). Such a language is also listed in the register's
`ai_drafted`, today `ja`, and in `AI_DRAFTED` in each front end's `src/i18n/index.ts`. Both language
pickers label it as one, "AI translation — correctable in the console" (`language.ai_draft`): the
console's account menu beside the language and on its option, the till's status bar beside the
language button while it is shown. The label stays until HQ marks the language reviewed for its
chain, or a reviewed catalogue lands and the language leaves `ai_drafted`. No model is named in the
repository. HQ corrects any wording from the console as published configuration (the `wording`
node in [`configuration.md`](configuration.md)) on **Languages & wording** ([`ui-ux.md`](ui-ux.md)
§5); the catalogue stays the floor under a correction, and a front end shows a correction only
for a key it ships, with its English message's placeholders (`ui/src/i18n/overrides.ts`,
`dashboard/src/lib/wording.ts`).

`cargo xtask i18n`, in `just preflight`, holds the register to the code. For each front end it fails
when a supported language has no catalogue, when a catalogue ships for a language the register does
not list, when `LOCALES` in `src/i18n/index.ts` is not the register, and when a catalogue lacks a key
`en.json` has or carries one it does not, and when `AI_DRAFTED` is not the register's `ai_drafted` (or
`ai_drafted` names a language the register does not support). In the console it also fails when a supported catalogue
lacks a setting's words: the title and help of every key in
[`snapshots/settings.txt`](snapshots/settings.txt), the label of every token value, and the notice of
every value that needs a recorded confirmation. Without them the Settings screen shows the raw key.

## Words used the same way everywhere

One act has one word in every screen of both front ends, so an operator never wonders whether two
buttons do different things. A catalogue change keeps the key and changes the value.

| Act | `en` | `vi` | `ja` (AI-drafted) | Not to be confused with |
|---|---|---|---|---|
| Send configuration to stores | **Publish** | **Áp dụng** (never "Phát hành", "Xuất bản" or "Công bố") | **適用** | a scheduled bundle, *Release* / "đợt phát hành" / リリース; a software build, "bản phát hành"; issuing an e-invoice, "phát hành hóa đơn" / 発行 |
| Take an order away | **Take-away** | **Mang về** (never "Mang đi") | **テイクアウト** | — |
| Cancel, void | **Cancel**, **Void** | spelled **Hủy** (never "Huỷ") | **キャンセル**, **取消** | — |
| X/Z section summing each base kind | **Totals by dine-in / take-away / delivery**, rows named by the kind alone | **Tổng theo Ăn tại chỗ / Mang về / Giao hàng**, rows "Ăn tại chỗ", "Mang về", "Giao hàng" | **店内飲食 / テイクアウト / デリバリー別の合計** | not "base kind", "(all)", "loại gốc" or "(gộp)" |
| A group of buttons on the till's sale screen | **Screen tab**, **Sub-tab** | **Thẻ màn hình bán**, **Thẻ con** (never "Nhóm hiển thị") | **販売画面のタブ**, **サブタブ** | an item group of the catalogue, *Item group* / "Nhóm món" / 商品グループ |

The Japanese catalogues use the words of a Japanese restaurant till: お会計 (take payment), 伝票 (a
bill or check), 厨房 (kitchen), 取消 (void), レジ (a till), ドロワー (a cash drawer), 釣り銭準備金 (a
float), and the JP pack's 登録番号 and 適格請求書 for the seller's registration and the qualified
invoice.

`dashboard/tests/publish-verb.test.ts` and `ui/unit/publish-verb.test.ts` hold these rows for each catalogue.

The words the owner chose for a concept on every screen, the till, the console and the guest page
([glossary, Screen words](glossary.md#screen-words)), and the Vietnamese tone-mark style (the mark on
the main vowel of an open `oa`, `oe` or `uy`: «hóa đơn», never «hoá đơn») are data in the terms
register, [`packages/shared/i18n/terms.json`](../packages/shared/i18n/terms.json). `cargo xtask i18n`
fails when a catalogue of any of the three, `guest/i18n/` included, holds a phrase a term forbids in
its language, when a key a term names (the till's `nav.menu`, «Khác») does not read the term's word
exactly, or when a Vietnamese text uses the old tone-mark style, found by pattern rather than word by
word. A new word is a new entry there, with the catalogues changed in the same pull request.

The guest page's catalogues (`guest/i18n/`) are held to the same register as the two front ends: `cargo
xtask i18n` fails when a supported language has no guest catalogue or one ships that the register
does not list, or when a guest catalogue lacks a key `en.json` has or carries one it does not. The cloud
writes the languages into the page's shell, so the page's scripts name none but English, their fallback.

**The cloud keeps one list**, `languages!` in `crates/pos-cloud/src/catalogues.rs`, and compiles in the
three front ends' catalogues for each language on it: it serves the guest page's, shows HQ the till's on
**Languages & wording**, and names a new tenant's roles in the console's. **Paper has words of its own**, a
`PaperLabels` table for each language in `crates/pos-edge-printing/src/paper_labels.rs`. `cargo xtask i18n`
fails when the cloud's list is not the register, and when a supported language has no table for paper.

A menu can be in a language the page has no words in, such as a Korean menu under English buttons.
Each name off it (a dish, a category, a choice, an order's line) then carries the menu's `lang` and
`dir="auto"`, so a screen reader speaks it, and a phone draws it, in its own language.

## Languages a country declares

Each country module names its default language (`default_language` in `countries/<cc>/src/lib.rs`):

| Country module | Declares | In the register |
|---|---|---|
| `vn` | `vi` | yes |
| `jp` | `ja` | yes (AI-drafted) |
| `in` | `en` (an Indian tax invoice is written in English; a store serving guests in another language publishes it as its display language) | yes |
| `zz` (the template) | `en` | yes |

`cargo xtask i18n` names each declared language the register does not list as *declared by a
country, not yet supported*. That is a report, not a failure: the language enters the register only
with its complete catalogues.

## The menu's own names

A menu item, a course and a modifier group each carry a default name and, per language, a
translation (`display_name_translations`, [ADR-0074](adr/0074-localization-and-tax.md)). The edge's
`GET /api/menu` sends each in the store's display language, the `locale` node's `display_language`,
and the default name where the item has no translation for it or the store sets no language. A line
rung on the till takes the name the menu sent, so the kitchen reads it too, and the counter's order
list names its items the same way. A receipt follows its own language rule (`printing.receipt_language`,
[ADR-0160](adr/0160-everything-a-store-runs-differently-is-published-configuration.md)).

## When a message is missing

- **A key a catalogue lacks** falls back to the English message for that key, never to a blank or the
  raw key. The till does it at run time (`messageIn` in `ui/src/i18n/index.ts`); the console does it
  when it is built, writing English into each language's catalogue for every key it lacks
  (`dashboard/scripts/filled-catalogues.mjs`; `dashboard/tests/i18n-fallback.test.ts`).
  A supported catalogue lacks none, which `cargo xtask i18n` and each build's `i18n:parity` hold.
- **A language the front end has no catalogue for**, such as a store whose display language is `ko`,
  leaves the device in the language it already shows: English, unless its operator chose
  another (`adoptStoreLanguage` in `ui/src/i18n/index.ts`).
- **A key the server names at run time** that this front end does not ship yet (`tFromServer`) shows
  its fallback, usually the key or token itself.
- **A catalogue the console has not fetched yet.** The console's entry chunk carries no catalogue:
  each language, `en` included, is a filled chunk of its own (`virtual:catalogue/<code>`), fetched
  once when first wanted (`loadCatalogue` in `dashboard/src/i18n/index.ts`), so a Vietnamese manager
  downloads Vietnamese only, and the entry is 74.5 kB gzip (74,521 bytes, measured 2026-12-25). The remembered language's catalogue is fetched before the first
  render, and a switch to one not yet held keeps the current language on screen until it arrives,
  so neither flashes English; a fetch that fails falls to the `en` catalogue, and with that
  unreachable too, to the one already on screen (`dashboard/tests/i18n-lazy.test.ts`). English
  alone is fetched where HQ's wording corrections are checked against it (`state/wording.ts`).
- **A catalogue the till has not fetched yet.** The till's entry carries English alone, its run-time
  floor; each other language is a chunk of its own, one per file in `ui/src/i18n/` (`import.meta.glob`,
  so adding a language adds no code). The language the device starts in is loaded before the first
  render (`ready`), and the rest when the till is next idle (`prefetchLanguages`), so a switch is
  immediate once they are in, with the edge out of reach too. A switch to one not yet held shows a
  loading state for at most `LANGUAGE_LOAD_WITHIN_MS`; one that cannot be loaded keeps the language
  on screen and says so (`language.unavailable`), and is tried again at the next switch
  (`ui/unit/lazy-languages.test.ts`). The entry fell from 214.5 kB to 177.9 kB gzip with this
  (measured 2026-12-28), and to 157.8 kB once the rare screens left it too (157,804 bytes,
  `ui/scripts/bundle-budget.mjs`); a Vietnamese till loads 17.9 kB of catalogue again before the
  first render.

## Right to left, and what a language needs before it ships

[ADR-0271](adr/0271-a-new-language-and-right-to-left-scripts.md) sets the plan for any other
language; its decision 1 is superseded by ADR-0273:

- **Ready means complete.** A language enters the register only with both catalogues complete. No stub
  catalogue is listed or offered; an AI-drafted one is, labelled as above.
- **Direction follows the locale.** Each front end sets `<html dir>` beside `lang`, from
  `directionOf` in its `src/i18n/index.ts`: `rtl` for a language written right to left (the
  browser's `Intl.Locale` answer, else Arabic, Hebrew, Persian and Urdu), `ltr` for the rest. Every
  language shipped today is `ltr`.
- **Layout is logical.** New code uses `ms-`/`me-`, `ps-`/`pe-`, `start-`/`end-`, `text-start`/`text-end`,
  `border-s`/`border-e` and `rounded-s`/`rounded-e`, never their left and right forms. They are the
  same on a left-to-right page. `ui/unit/logical-direction.test.ts` and
  `dashboard/tests/logical-direction.test.ts` count the physical classes left in each front end and
  fail when the count rises; the shared components and the till's status bar are already logical.
- **Numbers, dates and money** go through the store's pack and `Intl`, never a format a language
  carries: digits stay Latin, and the currency's symbol and its position come from the pack's
  published `number_format` (ADR-0322): `49.000₫` for the VN pack. A pack that names no symbol, JP
  today, is written with its ISO code before the amount, `JPY 1,000`, and no minor unit for the yen
  (ADR-0134). A front end never infers a symbol from a currency code. The till draws every amount
  with the one shared integer formatter, `packages/shared/format/money.js`, through `formatAmount`
  and the store's published `number_format`; until a store's format has synced, or where an older
  cloud or edge sends no symbol, a đồng amount reads `VND 49,000`, never `49,000₫`. The console formats with the language's tag; the till writes a time with
  `localeTag()` (`en-GB`, `vi-VN`, `ja-JP`).
- **The console's money** is drawn by the same integer formatter, `packages/shared/format/money.js`,
  given the reader's marks rather than a store's (ADR-0136 amendment 1, ADR-0322 decision 4), with
  the currency's code after the figure: `150,000 VND` to an `en` reader, `150.000 VND` to a `vi` one.
- **Screens to check in a right-to-left page** before an Arabic catalogue is listed: the till's
  order, shift, kitchen, today and pay screens, and the console's reports (drawer table, revenue,
  delivery, X/Z, product mix), which hold most of the physical classes left.

## Adding a language

`cargo xtask i18n` names each of these that is missing, except where the step says so.

1. The register, `packages/shared/i18n/languages.json`; if an AI drafted the catalogues, in `ai_drafted`
   too, so the pickers label it.
2. Three catalogues, with every key `en.json` has: `ui/src/i18n/<language>.json`,
   `dashboard/src/i18n/<language>.json` (the settings' words among them) and `guest/i18n/<language>.json`.
3. In each of `ui/src/i18n/index.ts` and `dashboard/src/i18n/index.ts`: `Locale`, `LOCALES`, its own name in
   `ENDONYMS`, and `AI_DRAFTED` where it is drafted; in the till's, its tag in `TAGS`, and in the
   console's, its line in `FETCH`. The type check names what is missing there.
4. The console's build list, `LANGUAGES` in `dashboard/scripts/filled-catalogues.mjs`. Its build fails
   without it.
5. The cloud's list, `languages!` in `crates/pos-cloud/src/catalogues.rs`.
6. The words paper prints: a `PaperLabels` table, listed in `TABLES`
   (`crates/pos-edge-printing/src/paper_labels.rs`), and the language in `paper_languages!`
   (`crates/pos-proto/src/printing.rs`), which makes it a choice for receipts and tickets
   ([ADR-0371](adr/0371-paper-prints-in-any-language-it-has-labels-in.md)); a test holds the two together. Its
   choices need words in each console catalogue, `settings.value.RECEIPT_LANGUAGE_<TAG>` and
   `settings.value.RECEIPT_SECOND_LANGUAGE_<TAG>`, and the settings snapshot is regenerated.
7. The chosen words in `packages/shared/i18n/terms.json` and the glossary, and the retired names in
   `xtask/src/checks/i18n_names.rs`. No check asks for these.
8. For a script the till's own fonts lack, a font and its budget
   ([ADR-0341](adr/0341-the-till-draws-in-noto-sans-served-by-its-edge.md) decision 5), and a sample in
   `crates/pos-render/src/sample.rs`, so that a printer's test page shows whether the store PC can draw it.
   No check asks for these.
9. A `changes/` file.
