-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0119 — a placement's availability windows, dayparts
-- ([ADR-0292](../../../../docs/adr/0292-a-channels-prices-derive-from-one-base-and-every-order-prices-through-one-engine.md)
-- decision 3).
--
-- A JSON list of weekly windows, each `{days, start_minute, end_minute}`: a weekday mask (Monday =
-- bit 0) and a half-open span of local minutes that may wrap past midnight. `[]` is always, which
-- every existing placement reads as. Nothing queries into it: the compiler reads whole placements,
-- as it reads `prices`. Not personal data.
--
-- 0118 is reserved for the grants table (ADR-0294 slice 4b); every migration is applied
-- idempotently on boot, in list order, so the gap is harmless.
--
-- Forward-only and additive, applied idempotently on every boot (ADR-0017).

ALTER TABLE catalog_placements ADD COLUMN IF NOT EXISTS availability jsonb NOT NULL DEFAULT '[]'::jsonb;
