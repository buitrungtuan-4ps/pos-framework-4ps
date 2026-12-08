-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0017 — the outbox records each event's type, so a count of one type is an index range
-- (ADR-0264).
--
-- Additive-only (ADR-0017): this file is immutable once merged.
--
-- The till's status bar says how many bills wait to be sent ("N hóa đơn chờ gửi"): the
-- `billing.bill.settled` events in the outbox. The outbox may hold up to its planned depth of
-- 100,000 rows and more (ADR-0137), and the bar is read every few seconds, so the count must not
-- parse envelopes. New rows carry the type from the insert; rows already waiting are filled here,
-- once, from their envelope.
ALTER TABLE outbox ADD COLUMN event_type TEXT;

UPDATE outbox SET event_type = json_extract(envelope, '$.event_type') WHERE event_type IS NULL;

CREATE INDEX outbox_event_type ON outbox (store_id, event_type);
