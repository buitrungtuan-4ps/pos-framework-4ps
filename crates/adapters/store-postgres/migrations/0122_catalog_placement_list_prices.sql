-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0122 — a price typed for an item on a price list
-- ([ADR-0302](../../../../docs/adr/0302-a-sale-line-records-the-price-list-that-priced-it-and-a-list-may-type-an-items-price.md)
-- decision 1).
--
-- A JSON list of `{sales_channel, price_list_code, unit_price}`, one per (channel, list): ADR-0300's
-- per-item override, kept apart from `prices` so that nothing reading a channel's prices reads a
-- list's. `[]` is none, which every existing placement reads as. Nothing queries into it: the
-- compiler reads whole placements. Not personal data.
--
-- Forward-only and additive, applied idempotently on every boot (ADR-0017).

ALTER TABLE catalog_placements ADD COLUMN IF NOT EXISTS list_prices jsonb NOT NULL DEFAULT '[]'::jsonb;
