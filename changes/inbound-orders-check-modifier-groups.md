---
kind: fixed
---
- **An order from a QR guest, a marketplace or the partner API is held to the item's choices.** A
  line that leaves a required modifier group empty, picks too many, or names a modifier none of the
  item's groups offers is refused `invalid_argument`, as a till's line already was. Items that attach
  no group are unaffected.
