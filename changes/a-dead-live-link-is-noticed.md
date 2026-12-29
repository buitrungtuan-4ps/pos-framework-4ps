---
kind: fixed
---
- **A till notices a live link that died without closing** (ADR-0365). When an access point lost its power
  or a cable was pulled, the status bar went on saying *Store connected* and a kitchen board could show an
  old board for minutes. The store server now sends each screen a small heartbeat every 5 seconds, and a
  screen that hears nothing for 10 says *Reconnecting…*, connects again and is sent what it missed.
