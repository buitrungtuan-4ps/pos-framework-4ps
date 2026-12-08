---
kind: security
---
- **`serde_json` moves to 1.0.157.** It fixes RUSTSEC-2026-0649 (a `RawValue` read from a map
  skipped JSON validation), RUSTSEC-2026-0650 (a stack overflow on deeply nested untrusted input)
  and RUSTSEC-2026-0659 (a non-UTF-8 error message for a `bool` map key). `cargo deny` refused the
  lockfile until the bump.
- **`pin-project-lite` moves to 0.2.19.** 0.2.17 was yanked, and `cargo deny` refuses a yanked
  crate in the lockfile.
