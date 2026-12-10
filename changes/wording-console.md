---
kind: added
upgrade_note: "Adds `GET /admin/settings/wording/till-catalogue` (console.data.read), the till's shipped messages for the console's wording editor; additive (ADR-0273)."
---
- **HQ corrects the till's and the console's words on "Ngôn ngữ & câu chữ".** Opened from Shared
  settings and the account menu's language picker: pick the till or the console, a language and where it applies, search a word, type the
  correction, and apply it like any other setting; taking it away brings the shipped wording back.
  An AI-drafted language is marked reviewed there. The console shows the chain's corrections at
  once (ADR-0273).
