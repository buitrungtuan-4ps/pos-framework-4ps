---
kind: changed
---
- **The console downloads only the language it shows.** Each language's catalogue is built with the
  English message filled in for any key it lacks, so the entry no longer carries the English
  catalogue as a fallback. A Vietnamese manager loads one catalogue instead of two, and the entry
  fell from 158.7 kB to 74.5 kB gzip, so its budget ceiling falls from 163,757 to 77,501 bytes
  (UI standard v2 step 4.6).
