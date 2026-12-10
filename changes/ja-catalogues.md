---
kind: added
upgrade_note: "The register `packages/shared/i18n/languages.json` adds `ja` to `supported` and a new `ai_drafted` list; `cargo xtask i18n` now also holds `AI_DRAFTED` in each front end's `src/i18n/index.ts` to it (ADR-0273). The till's language button now steps through English, Tiếng Việt and 日本語, and the till's `status.english` and `status.vietnamese` keys are gone."
---
- **The till and the console speak Japanese, as an AI-drafted translation.** Both catalogues are
  complete for every key and use restaurant-till words (お会計, 伝票, 厨房, 取消, レジ締め) and the JP
  pack's 登録番号 and 適格請求書. Both language pickers say "AI翻訳 — コンソールで修正できます" beside
  Japanese until HQ marks it reviewed (ADR-0273).
