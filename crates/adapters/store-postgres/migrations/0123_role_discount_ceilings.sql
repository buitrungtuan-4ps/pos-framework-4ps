-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0123 — a role's discount ceiling, per currency
-- ([ADR-0303](../../../../docs/adr/0303-a-roles-discount-ceiling-is-set-per-currency.md)
-- decisions 1 and 2).
--
-- `discount_ceiling_minor` (0065) is one figure that every store reads in its own currency, so
-- 100,000 is 100,000 ₫ in one country and ₹1,000.00 in another. `discount_ceilings` is a list of
-- `{ "currency_code", "amount_minor" }`, at most one per currency, and a store's roster takes the
-- entry for its own currency. The old column stays: it is the ceiling in any currency the list does
-- not name.
--
-- Nothing is converted or copied: every role reads `[]` and keeps exactly the ceiling it has.
-- The route checks each entry (an ISO 4217 code, a non-negative integer, no currency twice, 32 at
-- most); the column only refuses what is not a list, so no write path can store an object or a
-- scalar. Additive; forward-only and idempotent on every boot (ADR-0017).

ALTER TABLE role_templates
    ADD COLUMN IF NOT EXISTS discount_ceilings jsonb NOT NULL DEFAULT '[]'::jsonb;

ALTER TABLE role_templates
    DROP CONSTRAINT IF EXISTS role_templates_discount_ceilings_list;
ALTER TABLE role_templates
    ADD CONSTRAINT role_templates_discount_ceilings_list
    CHECK (jsonb_typeof(discount_ceilings) = 'array');
