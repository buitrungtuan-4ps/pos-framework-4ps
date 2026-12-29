-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0018 — the last e-invoice number under each symbol outlives the events that recorded it (ADR-0347).
--
-- Additive-only (ADR-0017): this file is immutable once merged.
--
-- Retention (ADR-0145) deletes old events, and the event log was the only record of a symbol's last
-- number. The delete writes it here in the same transaction. A symbol whose events are all still in
-- the log has no row, so the edge takes the higher of the two.
CREATE TABLE invoice_counters (
    store_id      TEXT    NOT NULL,
    symbol        TEXT    NOT NULL,
    last_sequence INTEGER NOT NULL,
    PRIMARY KEY (store_id, symbol)
) WITHOUT ROWID;
