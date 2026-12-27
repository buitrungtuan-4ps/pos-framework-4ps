---
kind: fixed
---
- **A till older than a package's component still draws what is inside it.** A component the
  till's release does not know draws its children in order, in place, and the "needs an update"
  slot only when it holds none, so a `pay_layout` reaching an older till still shows the pay flow
  and the till can take payment (ADR-0340).
