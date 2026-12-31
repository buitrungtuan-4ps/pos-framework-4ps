---
kind: fixed
---
- **A new cloud hosts releases and store backups from its first run.** `bootstrap.sh` restarts
  `pos_cloud` once it has written the object store's keys, which the cloud had started without. The
  run ends with where the setup token is. Garage listens on IPv4, so it also starts on a host without
  IPv6.
- **`doctor.sh` prints the whole next command**, the email address and TLS posture included, and says
  that 2 GB of memory is too little to build on the server.
