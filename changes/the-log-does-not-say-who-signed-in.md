---
kind: fixed
---
- **The store server's log no longer says who signed in or mistyped a PIN.** On a Linux store those lines went to
  journald with the person's id. They now name the device alone. The till still tells a person that they are
  locked out, and until when.
