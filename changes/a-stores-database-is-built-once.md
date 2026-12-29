---
kind: changed
---
- **A store server builds its database from one file.** A start on an up-to-date database reads one table and
  changes nothing. **A store database from an earlier release is refused with a message: move it away and
  activate the store again.** Nothing in it is converted. (ADR-0350)
