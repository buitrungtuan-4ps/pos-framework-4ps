-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0112 — the store-LAN certificate authority
-- ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)).
--
-- `store_lan_roots`: the deployment's root, one row per version (1 until the Owner rotates it).
--
--   * `cert_der`       — the root certificate: public, what devices trust.
--   * `keeper_version` — the environment-key version that wrapped its private key (ADR-0217).
--   * `wrapped_key`    — its PKCS#8 private key, wrapped by the environment key: opaque bytes, never
--                        the key, which this database never sees.
--   * `organisation`   — the name the root carries.
--   * `created_at_ms`, `not_after_ms` — when it was made and when it stops being valid, Unix ms.
--
-- `store_lan_intermediates`: the newest intermediate issued to each store's server, for the console
-- (its expiry) and for the store's own renewal. Certificates only: the store server's private key
-- never leaves the store.
--
-- RETENTION: a root is kept while any device may trust it; an intermediate row is replaced when the
-- store is issued a new one. No personal data.
--
-- Read and written by the cloud's own role only: row-level security is on and `app_tenant` is
-- granted nothing. Forward-only and additive, applied idempotently on every boot (ADR-0017).

CREATE TABLE IF NOT EXISTS store_lan_roots (
    root_version   integer NOT NULL PRIMARY KEY CHECK (root_version > 0),
    cert_der       bytea   NOT NULL,
    keeper_version integer NOT NULL CHECK (keeper_version > 0),
    wrapped_key    bytea   NOT NULL,
    organisation   text    NOT NULL,
    created_at_ms  bigint  NOT NULL,
    not_after_ms   bigint  NOT NULL
);

ALTER TABLE store_lan_roots ENABLE ROW LEVEL SECURITY;

CREATE TABLE IF NOT EXISTS store_lan_intermediates (
    tenant_id     text    NOT NULL,
    store_id      text    NOT NULL,
    root_version  integer NOT NULL,
    cert_der      bytea   NOT NULL,
    issued_at_ms  bigint  NOT NULL,
    not_after_ms  bigint  NOT NULL,
    PRIMARY KEY (tenant_id, store_id)
);

ALTER TABLE store_lan_intermediates ENABLE ROW LEVEL SECURITY;
