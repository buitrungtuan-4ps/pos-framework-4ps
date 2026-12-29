# ADR-0371 — Paper prints in any language it has labels in

**Status** Accepted 2026-12-29 (design review, delegated by the owner) · **Owner** @maintainers-architecture · **Date** 2026-12-29 · Widens the
paper language in the published `printing`, `stations` and `devices` nodes, and the second one in `printing` and
`devices` (`pos-proto`) · Extends
[ADR-0160](0160-everything-a-store-runs-differently-is-published-configuration.md) decision 2 · Relates to
[ADR-0273](0273-a-language-may-ship-ai-drafted-and-hq-corrects-its-wording.md)

## Context

A store chooses the language of its receipt, the receipt's second language, and the language of each station's
tickets. The choices are fixed in two types: the store's display language, its country's, Vietnamese and
English. The edge also has Japanese labels, and a store cannot choose them: not as a second language, and not
for one station outside Japan. Each new language means the two types, every match on them, the settings
register, the API documents and a list the console keeps by hand.

## Options considered

| | Option | Against it |
|---|---|---|
| A | Add Japanese to both types | The next language pays all of it again |
| B | A language tag in place of the token | Two published values leave the snapshot, and one field takes a token or a tag |
| C | **The token carries the language: its prefix and the tag in capitals** | The values are no longer a closed list in the type |

**C.** `RECEIPT_LANGUAGE_VI` and `RECEIPT_SECOND_LANGUAGE_EN` already have this form, so nothing published changes.

## Decision

1. **One list, `PAPER_LANGUAGES` in `pos-proto`**, names the languages paper prints in: today `vi`, `en`, `ja`. A
   test in the edge fails when a language on it has no label table, or a table is not on it.
2. **Both types accept a token for each language on the list**, such as `RECEIPT_LANGUAGE_JA`, beside `RECEIPT_LANGUAGE_DISPLAY` and
   `RECEIPT_LANGUAGE_COUNTRY`, and `RECEIPT_SECOND_LANGUAGE_NONE` where that applies. The types hold a language
   from the list, not a variant for each. A hyphen in the tag is written as an underscore. `DISPLAY`,
   `COUNTRY`, `NONE` and `UNSPECIFIED` are read first, and a test fails if a tag on the list spells one of them.
3. **The settings register takes its choices from the list**, and the console draws the choices the cloud
   serves. It keeps no list of its own.
4. **The cloud refuses a language that is not on the list.** A language is not offered to a store whose
   release has no label table for it (ADR-0160 decision 5). If one arrives anyway, the store reads it as the
   default. Today every release prints every language on the list, so nothing is hidden. The first language added
   after launch comes with a way to hide one choice from a store whose release lacks it. Until that exists, a
   test fails if the list grows past the three it launches with.

## Configuration

No new setting. The choices of the three that exist grow with the list.

## Consequences accepted

- A new paper language is its label table, one entry in the list, and the choice's words in each console
  catalogue.
- A store whose server has no font for a chosen language prints English labels, as today.
