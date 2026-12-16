---
kind: security
---
- **The deployer sees and keeps their own keys.** `pos-cloud keys status` lists the keys
  `cloud.toml` holds by fingerprint, with how each is kept and rotated, and `pos-cloud keys bundle`
  seals the host's secret files into one encrypted key bundle (XChaCha20-Poly1305 under Argon2id)
  with a recovery sheet and a passphrase shown once; `pos-cloud keys bundle-open` restores them onto
  a new host (ADR-0280).
