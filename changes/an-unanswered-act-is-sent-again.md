---
kind: changed
---
- **A payment, or any other money act, whose answer is lost finishes by itself** (ADR-0354). The till sends the same
  request again with the same key until the store server answers. The act is done once, and the till shows its
  receipt number, change or drawer as if the first answer had arrived. Until now it read the bill and worked
  out what must have happened, and an act that never arrived had to be started again by hand.
