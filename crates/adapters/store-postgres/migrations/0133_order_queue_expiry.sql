-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0133 — a guest's order its store was not handed in time expires
-- ([ADR-0348](../../../../docs/adr/0348-a-guests-order-is-refused-while-the-store-is-silent-and-an-unhanded-one-expires.md)
-- decisions 2 and 3).
--
-- `expires_at` is fixed when the order is queued and null for a channel whose orders wait. `handed_at`
-- is when a pull first gave the row to the store; a row carrying it is never expired here.
--
-- RETENTION: unchanged; two instants on the queue's own rows. No personal data. Forward-only and
-- additive, applied idempotently on every boot (ADR-0017).

ALTER TABLE order_queue ADD COLUMN IF NOT EXISTS expires_at timestamptz;
ALTER TABLE order_queue ADD COLUMN IF NOT EXISTS handed_at timestamptz;
