---
kind: added
upgrade_note: "Nothing changes for a cell of one server. For two: `deploy/server.sh share` on the first, `join` on the second, and a certificate by `acme-dns01` or `byo-cert`."
---
- **A second cloud server joins with one command** (ADR-0389). It holds every write before the write is
  answered, serves beside the first, and takes over when a person says so, without a store or a setting being
  changed. While it is away the console reads and refuses changes at once, and stores go on selling.
