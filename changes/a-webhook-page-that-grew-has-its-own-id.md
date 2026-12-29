---
kind: fixed
upgrade_note: The value of the webhook header `pos-delivery-id` is now `{store_id}.{first_event_id}.{last_event_id}`; it was `{store_id}.{first_event_id}`. A receiver that treats it as an opaque key needs no change.
---
- **A webhook receiver that skips a delivery it knows no longer loses events.** A retried page that had grown
  since the first attempt carried the same `pos-delivery-id`. The id now names the page's last event as well,
  and the integration guide says to dedupe on `event_id`.
