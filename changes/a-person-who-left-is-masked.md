---
kind: added
upgrade_note: Nobody is masked until a tenant sets `people.archived_kept_days`. Its default, 0, is off, and only an owner may write it (`console.subjects.manage`). Masking cannot be undone. Legal and HR confirm the period for each country.
---
- **A person who has left can be forgotten** (ADR-0362). A tenant may set for how many days an archived person
  keeps their name and staff code. A daily sweep then replaces both with the person's id, in their record and in
  the audit entries about them, and reports still add up. The Data Protection contact can do the same for one
  archived person at once, on the subject-request route. A masked person cannot be renamed or restored.
