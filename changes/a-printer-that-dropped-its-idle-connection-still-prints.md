---
kind: fixed
---
- **A receipt is no longer lost when the network printer dropped its idle connection.** The
  printer transport (used by the store server and the print agent) checks, without waiting, whether
  the printer closed the connection it holds before writing, and dials again if so. Before, the
  first job after a quiet spell was written into the closed socket, acknowledged as printed, and
  never came out.
