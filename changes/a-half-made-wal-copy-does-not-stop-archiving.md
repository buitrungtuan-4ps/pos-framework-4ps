---
kind: fixed
---
- **A box that stops while archiving picks up where it was.** A half-made copy of a database log segment used
  to make every later copy fail, so the logs piled up on the database's own disk. The copy now takes its name
  only once it is whole. Applies when the database container is next recreated.
