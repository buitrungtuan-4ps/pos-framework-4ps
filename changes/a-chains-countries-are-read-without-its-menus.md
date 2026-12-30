---
kind: fixed
---
- **Saving a shared setting no longer reads every store's menu.** The cloud reads each store's country before it
  publishes a setting, and read the store's whole configuration for it. In a chain of a thousand stores that was
  hundreds of megabytes, and other requests waited for seconds meanwhile.
