---
kind: fixed
upgrade_note: The cloud reads an optional `[einvoice]` table; `submissions_at_once` (8, from 1 to 64) is how many invoices of one e-invoice connection are with the provider at once. Lower it where the provider limits its callers.
---
- **E-invoices are submitted until none is waiting, several at a time.** A pass used to send at most 200, one
  after another. A correction now waits until its invoice is with the provider, and the overdue alert counts
  every late invoice, where it could miss the oldest behind 1,000 newer ones.
