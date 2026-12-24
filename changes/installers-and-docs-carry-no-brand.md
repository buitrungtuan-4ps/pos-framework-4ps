---
kind: changed
---
- **Installers, services and guides carry no brand** (ADR-0274). The store server's service now
  describes itself as "POS Store Server (pos-edge)" and the print agent's as "POS Print Agent" in
  systemd, the Windows service list and the console's generated install scripts; the guides,
  compose file and examples use neutral names. Service names, paths and environment variables are
  unchanged, so an installed store needs nothing.
