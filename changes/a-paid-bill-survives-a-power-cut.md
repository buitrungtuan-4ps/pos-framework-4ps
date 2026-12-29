---
kind: fixed
---
- **A power cut no longer takes back the last sales.** The store server answers a till only once the sale is on
  its disk. Until now the last moments before a cut could be lost after their receipts had printed. Each write
  waits for the disk, which an SSD or NVMe drive makes short; the time is to be measured on the store
  hardware. (ADR-0356)
