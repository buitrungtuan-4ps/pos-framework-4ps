-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.

-- How many of a store's paired devices last reached its store server over HTTP and over HTTPS,
-- as its heartbeat reports them
-- ([ADR-0281](../../../../docs/adr/0281-the-store-lan-speaks-https-under-the-deployments-own-ca.md)
-- decision 5). Two counts and when they were said: no device id, no person. All NULL until a
-- heartbeat reports, which an older edge never does. Additive and forward-only (ADR-0017).
ALTER TABLE store_liveness ADD COLUMN IF NOT EXISTS lan_http_devices        integer;
ALTER TABLE store_liveness ADD COLUMN IF NOT EXISTS lan_https_devices       integer;
ALTER TABLE store_liveness ADD COLUMN IF NOT EXISTS lan_devices_reported_at bigint;
