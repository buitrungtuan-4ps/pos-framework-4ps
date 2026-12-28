---
kind: changed
---
- **The till's entry budget falls to 159,852 bytes gzip**, from 217,088: the measured entry after phase 6 (157,804) plus 2,048, as ADR-0333 set for the end of phase 3. `pnpm budget` fails a pull request that grows the entry past it.
