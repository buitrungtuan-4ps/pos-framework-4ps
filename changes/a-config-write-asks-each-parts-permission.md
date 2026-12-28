---
kind: security
upgrade_note: "On the Config screen, publishing a level or rolling back now needs the permission of every part it changes (ADR-0344): the menu, layout and tax rates `console.catalog.manage`, campaigns `console.campaigns.manage`, the floor and stations `console.floor.manage`, and so on, listed in `docs/snapshots/config_nodes.txt`. Staff and their rights, retired devices, erasures and the lease are written by the cloud alone and can no longer be typed. A document with a key no release publishes is refused, naming it. No role gained or lost a permission."
---
- **A configuration written or rolled back by hand asks the permission of each part it changes.** A
  refusal names the part and the permission. Parts a role is not shown are kept as they are. A rollback
  brings back an earlier version's choices and leaves staff, retired devices, erasure requests and
  software updates as they are now; the console says so. (ADR-0344)
