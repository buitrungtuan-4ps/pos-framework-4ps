---
kind: changed
---
- **The guest page draws in the shared palette and joins the UI gates.** Its colours and column
  width are the shared tokens' (`packages/shared/styles/`), so its buttons are the neutral primary
  the till uses and a brand change reaches it; a unit test fails when one drifts. `cargo xtask
  i18n` now holds the guest catalogues to the languages register (a catalogue per language, every
  key, `LANGUAGES` in `guest/ui.js`, and the cloud serving each), and its script is type-checked with
  `tsc --checkJs` in the till's build, with no new dependency.
