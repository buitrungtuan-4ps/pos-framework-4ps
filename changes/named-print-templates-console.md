---
kind: added
---
- **The console edits named print templates, and a kitchen ticket's binding can pick one**
  (ADR-0297 decision 2). In Settings, each named template has an id, the document it is for, and
  header and footer lines chosen from the translation keys. Someone without
  `console.print_templates.manage` sees the templates read-only, every field disabled, with the
  missing permission named. Templates over the cloud's 16 KiB limit are refused before saving, and
  removing or renaming a template that a print binding still names shows a warning first.
  A kitchen ticket's binding offers a **Template** picker: the document's own lines, or any
  template id written for kitchen tickets. Strings in en, vi and ja.
