-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- The store server's schema (ADR-0350): what an empty database is built to. Until the file FROZEN stands
-- beside this one a correction is made here; from then on a change is a numbered file after it.

-- One row per event of the store: the append-only, hash-chained event log.
-- ADR-0015, ADR-0026, ADR-0131, ADR-0145. Synced events past retention are deleted once nothing open
-- needs them.
CREATE TABLE events (
    store_id TEXT NOT NULL,
    event_id TEXT NOT NULL,
    envelope TEXT NOT NULL,
    seq INTEGER NOT NULL,
    prev_hash TEXT NOT NULL,
    hash TEXT NOT NULL,
    PRIMARY KEY (store_id, event_id)
) WITHOUT ROWID;
CREATE UNIQUE INDEX idx_events_store_id_seq ON events (store_id, seq);

-- One row per business day: how many events were committed for it, and the last of them. It stays when
-- the events age out, so the cloud's log can still be compared.
-- ADR-0381.
CREATE TABLE event_days (
    store_id TEXT NOT NULL,
    business_date TEXT NOT NULL,
    events INTEGER NOT NULL,
    first_seq INTEGER NOT NULL,
    last_seq INTEGER NOT NULL,
    last_event_id TEXT NOT NULL,
    last_hash TEXT NOT NULL,
    PRIMARY KEY (store_id, business_date)
) WITHOUT ROWID;

-- One row per committed event waiting to be sent to the cloud, with its type.
-- ADR-0026, ADR-0264.
CREATE TABLE outbox (
    position INTEGER PRIMARY KEY AUTOINCREMENT,
    store_id TEXT NOT NULL,
    envelope TEXT NOT NULL,
    event_type TEXT
);
CREATE INDEX idx_outbox_store_id_position ON outbox (store_id, position);
CREATE INDEX outbox_event_type ON outbox (store_id, event_type);

-- One row per store: the configuration snapshot it is running.
-- ADR-0015, ADR-0026.
CREATE TABLE config_current (
    store_id TEXT PRIMARY KEY,
    snapshot TEXT NOT NULL
);

-- One row per store: the last configuration snapshot that applied cleanly.
-- ADR-0015, ADR-0026.
CREATE TABLE config_last_known_good (
    store_id TEXT PRIMARY KEY,
    snapshot TEXT NOT NULL
);

-- One row per store: the next receipt number (not the legal invoice number).
-- ADR-0025.
CREATE TABLE receipt_counter (
    store_id TEXT PRIMARY KEY,
    next_number INTEGER NOT NULL
);

-- One row per bill: the receipt number it was given, so a retry gets the same one.
-- ADR-0025.
CREATE TABLE receipt_allocations (
    store_id TEXT NOT NULL,
    bill_id TEXT NOT NULL,
    receipt_number INTEGER NOT NULL,
    PRIMARY KEY (store_id, bill_id)
) WITHOUT ROWID;

-- One row per store and business date: the next takeaway queue number.
-- ADR-0064.
CREATE TABLE queue_counter (
    store_id TEXT NOT NULL,
    business_date TEXT NOT NULL,
    next_number INTEGER NOT NULL,
    PRIMARY KEY (store_id, business_date)
) WITHOUT ROWID;

-- One row per order: the queue number it was given, so a retry gets the same one.
-- ADR-0064.
CREATE TABLE queue_allocations (
    store_id TEXT NOT NULL,
    order_id TEXT NOT NULL,
    queue_number INTEGER NOT NULL,
    PRIMARY KEY (store_id, order_id)
) WITHOUT ROWID;

-- One row per inbound order reference, so a redelivered order is not opened twice.
-- ADR-0064.
CREATE TABLE intake_ledger (
    store_id TEXT NOT NULL,
    sales_channel TEXT NOT NULL,
    external_reference TEXT NOT NULL,
    record TEXT NOT NULL,
    PRIMARY KEY (store_id, sales_channel, external_reference)
) WITHOUT ROWID;

-- One row per request key a device used, written with the act it was sent for, and the answer it got.
-- ADR-0354.
CREATE TABLE request_ledger (
    store_id TEXT NOT NULL,
    request_key TEXT NOT NULL,
    fingerprint BLOB NOT NULL,
    device_id TEXT NOT NULL,
    employee_id TEXT,
    received_at_ms INTEGER NOT NULL,
    answer_status INTEGER,
    answer_reason TEXT,
    answer_content_type TEXT,
    answer_body TEXT,
    PRIMARY KEY (store_id, request_key)
);

CREATE INDEX request_ledger_received ON request_ledger (store_id, received_at_ms);

-- One row per device paired with the store server: token digest, pairing time and who admitted it.
-- ADR-0091, ADR-0118.
CREATE TABLE paired_devices (
    device_id TEXT NOT NULL PRIMARY KEY,
    token_digest TEXT NOT NULL UNIQUE,
    paired_at_ms INTEGER NOT NULL,
    admitted_by TEXT
) WITHOUT ROWID;
CREATE INDEX paired_devices_by_digest ON paired_devices (token_digest);

-- One row per paired device with an employee signed in.
-- ADR-0091. Holds personal data (employee id).
CREATE TABLE device_sessions (
    device_id TEXT NOT NULL PRIMARY KEY REFERENCES paired_devices (device_id) ON DELETE CASCADE,
    employee_id TEXT NOT NULL,
    signed_in_at_ms INTEGER NOT NULL,
    last_seen_at_ms INTEGER NOT NULL
) WITHOUT ROWID;

-- One row per store: the version last self-tested after an update and whether it passed.
-- ADR-0048, ADR-0055.
CREATE TABLE ota_self_test (
    store_id TEXT NOT NULL,
    version TEXT NOT NULL,
    passed INTEGER NOT NULL,
    recorded_time TEXT NOT NULL,
    PRIMARY KEY (store_id)
) WITHOUT ROWID;

-- One row per person's record, where events carry only its subject id; the retention sweep masks its
-- fields.
-- ADR-0107, ADR-0206. Holds personal data, masked at expiry.
CREATE TABLE subjects (
    store_id TEXT NOT NULL,
    subject_id TEXT NOT NULL,
    collected_at INTEGER NOT NULL,
    fields TEXT NOT NULL,
    masked_at INTEGER,
    retain_until INTEGER,
    PRIMARY KEY (store_id, subject_id)
) WITHOUT ROWID;
CREATE INDEX subjects_due ON subjects (store_id, collected_at) WHERE masked_at IS NULL;
CREATE INDEX subjects_expiry ON subjects (store_id, retain_until) WHERE masked_at IS NULL AND retain_until IS NOT NULL;

-- One row per store: the lease generation this box took, written once.
-- ADR-0108, ADR-0049.
CREATE TABLE store_lease (
    store_id TEXT NOT NULL,
    generation INTEGER NOT NULL,
    taken_time TEXT NOT NULL,
    PRIMARY KEY (store_id)
) WITHOUT ROWID;

-- One row per print job waiting for a print agent to claim and acknowledge it.
-- ADR-0112, ADR-0107. Deleted on expiry or acknowledgement; may hold buyer details.
CREATE TABLE print_jobs (
    job_id TEXT NOT NULL,
    store_id TEXT NOT NULL,
    printer_device_id TEXT NOT NULL,
    agent_device_id TEXT NOT NULL,
    document TEXT NOT NULL,
    queued_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    claim_expires_at INTEGER,
    PRIMARY KEY (job_id)
) WITHOUT ROWID;
CREATE INDEX print_jobs_claimable ON print_jobs (agent_device_id, printer_device_id, queued_at);
CREATE INDEX print_jobs_per_printer ON print_jobs (printer_device_id, expires_at);

-- One row per terminal print identity: the paired device that holds it.
-- ADR-0112. No personal data.
CREATE TABLE print_agents (
    agent_device_id TEXT NOT NULL,
    paired_device_id TEXT NOT NULL,
    bound_at INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    PRIMARY KEY (agent_device_id)
) WITHOUT ROWID;
CREATE UNIQUE INDEX print_agents_device ON print_agents (paired_device_id);

-- One row per device revocation from the cloud that the store has carried out.
-- ADR-0118.
CREATE TABLE applied_device_revocations (
    device_id TEXT NOT NULL,
    applied_time TEXT NOT NULL,
    PRIMARY KEY (device_id)
) WITHOUT ROWID;

-- The sequence and hash of the last event deleted, where verifying the kept log begins.
-- ADR-0145, ADR-0131.
CREATE TABLE chain_checkpoint (
    store_id TEXT NOT NULL PRIMARY KEY,
    seq INTEGER NOT NULL,
    hash TEXT NOT NULL
) WITHOUT ROWID;

-- One row per e-invoice symbol: the last number retention deleted the events of.
-- ADR-0347. Never sent to the cloud; no personal data.
CREATE TABLE invoice_counters (
    store_id TEXT NOT NULL,
    symbol TEXT NOT NULL,
    last_sequence INTEGER NOT NULL,
    PRIMARY KEY (store_id, symbol)
) WITHOUT ROWID;
