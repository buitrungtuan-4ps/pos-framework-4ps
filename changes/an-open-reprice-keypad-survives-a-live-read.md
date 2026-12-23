---
kind: fixed
---
- **A price being typed is not lost when the till reads what is open.** The live read put a new
  object in place of every line, and the order screen rebuilt every row, closing an open reprice
  keypad and losing the digits typed. Lines keep their objects across a read.
