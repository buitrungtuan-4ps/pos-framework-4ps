---
kind: fixed
---
- **A table's total recovers after a failed read by itself.** A read of the figure that failed was
  tried again only on the next change to the order, so when it was the last read the total stayed
  "—" until somebody touched the order. It is now read again after 0.5 s, 1 s and 2 s.
- **A value typed into a record is kept when the till re-reads its package.** The same package
  data, read again, rebuilt the record form's inputs, so a note typed in that instant was lost and
  its consent was not asked.
