-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.

-- The room left on a store's database volume, as its heartbeat reports it
-- ([ADR-0284](../../../../docs/adr/0284-a-store-reports-its-free-disk-and-the-cloud-alerts-before-it-fills.md)).
-- Two counts about a volume and when they were said: no path, no person. All NULL until a
-- heartbeat reports, which an older edge never does. Additive and forward-only (ADR-0017).
ALTER TABLE store_liveness ADD COLUMN IF NOT EXISTS disk_free_bytes  bigint;
ALTER TABLE store_liveness ADD COLUMN IF NOT EXISTS disk_total_bytes bigint;
ALTER TABLE store_liveness ADD COLUMN IF NOT EXISTS disk_reported_at bigint;
