---
kind: added
upgrade_note: Three console routes are added under the existing `console.people.read` and `console.people.manage` permissions; no permission is added or removed, and no tenant's rule changes until HQ switches it.
---
- **HQ can see who would lose what before narrowing grants by scope, then switch.**
  `GET /admin/people/grant-resolution/preview` lists, per store, each person who would lose a
  permission or discount ceiling if the tenant's grants combined by the most specific scope instead
  of adding up; `PUT /admin/people/grant-resolution` switches only on the digest of that preview, is
  audited, and republishes every open store (ADR-0296).
