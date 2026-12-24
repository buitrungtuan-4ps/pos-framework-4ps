---
kind: added
---
- **`cargo xtask sbom` writes a software bill of materials** (ISO plan B2). A CycloneDX 1.5 document
  of every crate the lockfile resolves, with version, package URL and licence, deterministic for one
  lockfile so a release's checksums can cover it. The release workflow attaching it to each release
  is a change for the owner to make.
