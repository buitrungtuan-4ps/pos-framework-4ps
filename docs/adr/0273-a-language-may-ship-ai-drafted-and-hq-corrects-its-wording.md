# ADR-0273 — A language may ship AI-drafted, and HQ corrects its wording from the console

**Status** Accepted 2026-12-10 under the owner's decision of 2026-12-10 (UX Phase 5) · **Owner** @maintainers-architecture ·
**Date** 2026-12-10 · UX Phase 5 · Supersedes [ADR-0271](0271-a-new-language-and-right-to-left-scripts.md)
decision 1 · Relates to [ADR-0020](0020-i18n-runtime.md), [ADR-0105](0105-a-country-pack-is-values.md),
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md),
[ADR-0169](0169-a-setting-value-can-require-a-recorded-confirmation.md),
[ADR-0262](0262-hq-applies-pending-changes-once-for-a-scope-and-opens-a-store-by-a-checklist.md)

## Context

ADR-0271 decision 1 lets a language into the register only with both catalogues reviewed by a
native speaker. No reviewer is available for Japanese, and the Japanese pack already declares `ja`.
On 2026-12-10 the owner decided: ship Japanese now; instead of a review gate, HQ corrects any
wording from the console and the correction reaches the stores like any other configuration.
Arabic is dropped. Today a wrong word can only be fixed by a release.

## Options considered

1. **Keep the gate.** Japanese waits for a reviewer the owner does not have.
2. **Ship the draft with no way to correct it.** A wrong word stays until a release.
3. **Ship the AI-drafted catalogue, disclosed as such, and make wording a published setting**
   (chosen).

## Decision

1. **A language may ship with an AI-drafted catalogue.** It is complete for every key, like any
   catalogue, and `cargo xtask i18n` holds it the same way. The register
   (`packages/shared/i18n/languages.json`) lists it in `supported` and also in `ai_drafted`;
   `docs/languages.md` says so. Both language pickers (the console's account menu and the till's
   status bar) show the label "AI translation — correctable in the console" beside such a language,
   because org policy requires AI-generated content to be disclosed. The label goes away for a
   tenant once HQ marks the language reviewed (decision 3), and for everyone once a reviewed
   catalogue lands and the language leaves `ai_drafted`. No model is named in the repository.
2. **Wording overrides are published configuration**, a new node `wording` (ADR-0160):
   - `wording.till`: texts for the till, at tenant, brand, store group or store scope.
   - `wording.console`: texts for the console, at the tenant only (the console is tenant-wide).
   - A value is `{ "<language>": { "<message key>": "<text>" } }`. A store runs, **for each
     (language, key)**, the text of the most specific scope that sets it (store, then its groups,
     then its brand, then the tenant): the one setting merged by key rather than whole, so a store's
     one correction does not hide the tenant's others. Deleting an override restores the next
     scope's text, else the shipped catalogue.
   - Written with `PUT /admin/settings` and staged and applied through the Áp dụng bar like other
     shared settings (ADR-0262); pushed to the edge in the `wording` node; the edge answers the till
     `GET /api/wording` (additive) with the till's texts and the reviewed languages, for a paired
     device before sign-in too, since the sign-in screens are worded. The till reads it again on
     `config_applied`; the console reads the tenant's values.
   - Overrides win over the catalogue; the English floor (ADR-0020) stays under both.
3. **Marking a language reviewed** is `wording.reviewed_languages`, a tenant-only list of language
   tags, written by HQ with "Đánh dấu đã duyệt" and audited as any setting write.
4. **What a value may hold** (`pos-proto` checks the shape; the cloud checks the catalogue):
   - Language: a register language tag (2–3 lowercase letters), at most 8 per value. Key: an
     existing key of that front end's `en.json`, which the cloud embeds at build time as it already
     does for confirmation notices. Text: 1–300 characters, at most 400 texts per written value.
     The value a store runs is bounded by the catalogue: one text per key per language.
   - **Placeholders are kept**: the text must parse as an ICU message and use exactly the argument
     names of the English message (`{name}`, `{count, plural, …}`).
   - **No markup**: `<` and `>` and control characters are refused, so a text can be neither HTML
     nor an ICU rich-text tag. The front ends render text as text, never as HTML.
   - Each front end checks again when it reads: an override for a key it lacks, or whose arguments
     no longer match the English message after a release, is ignored and the catalogue shows; the
     console's editor lists such overrides as stale.
5. **What cannot be overridden, and what is warned about.**
   - **Printed legal wording is out of reach by construction.** A receipt, a tax invoice
     (適格請求書, its 登録番号) and an e-invoice are rendered by the edge from the country pack's
     values (ADR-0105) and the receipt templates, not from these catalogues. They change only in the
     country pack, through its conformance tests.
   - **Not overridable**: the notice a person confirms for a setting value (ADR-0169,
     `settings.item.*.confirm`), since the cloud records that exact text; and the AI-draft label
     itself. The cloud refuses them.
   - **Warned**: keys on screens about tax, e-invoices and receipts. The editor warns that the
     change is the screen's word only and does not change a printed document.
6. **Additive only.** A new node, three fields, two setting kinds (`WORDING`, `LANGUAGE_LIST`) and
   one edge route; snapshots through their generators; a `changes/` file with an `upgrade_note`.
   An edge on an older release ignores the node and shows its catalogue.

ADR-0271's decisions 2–6 stand; decision 1 is replaced by decisions 1–3 above.

## Consequences accepted

- Japanese ships as an AI draft, and some wording will be wrong until HQ corrects it; the label
  says so until HQ marks it reviewed.
- HQ can make a screen say something wrong. Every write is audited and reversible in the settings
  history, and nothing printed or legally fixed can be changed this way.
- The cloud embeds the till's and console's `en.json` to check keys and placeholders, so a key
  renamed in a front end makes its old override stale, never wrong.
- Wording is configuration, not data about people: the editor asks for no name and the cloud logs
  no text.
