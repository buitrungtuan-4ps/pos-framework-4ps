-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.

-- A store's saved, unpublished node bodies
-- ([ADR-0331](../../../../docs/adr/0331-a-stores-form-driven-config-nodes-keep-a-saved-draft-until-it-is-published.md)).
--
-- One row is one draft of one form-driven node at one store: `locale`, `store_profile`,
-- `channels`, `tender`, `qr`, `vendors` or `capabilities`. `pos-cloud` refuses any other node
-- before it writes, so the column has no check constraint (naming-and-api.md §6, as 0072).
--
--   * `doc` — the whole draft as `jsonb`: the node route's request body without the tenant and
--             store, the version it was saved against, who saved it (an admin id) and when.
--             `pos-cloud-config` does the (de)serialisation; no cloud-domain type leaks into the
--             adapter.
--
-- Saving again replaces the row. A row is deleted when its draft is published or discarded, or when
-- its store is archived; it never expires otherwise (ADR-0331 decision 7). At most seven rows per
-- store.
--
-- A `store_profile` draft holds the same legal name, address, tax number and contact lines the
-- published node holds, so the rows are classified like `config_trees` (0004). No field is logged.
--
-- Tenant-scoped like the rest of the config data: RLS on `app.tenant_id`, CRUD granted to
-- `app_tenant`, the trusted pool owner bypassing RLS. Forward-only and additive, applied
-- idempotently on every boot (ADR-0017). Greenfield: no backfill.

CREATE TABLE IF NOT EXISTS config_node_drafts (
    tenant_id   text        NOT NULL,
    store_id    text        NOT NULL,
    node        text        NOT NULL,
    doc         jsonb       NOT NULL,
    update_time timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (tenant_id, store_id, node)
);

ALTER TABLE config_node_drafts ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS config_node_drafts_tenant_isolation ON config_node_drafts;
CREATE POLICY config_node_drafts_tenant_isolation ON config_node_drafts
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT, INSERT, UPDATE, DELETE ON config_node_drafts TO app_tenant;
