-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- 0118 — scoped grants, and how a tenant's grants combine at a store
-- ([ADR-0294](../../../../docs/adr/0294-one-role-catalogue-scoped-grants-and-a-denial-that-names-the-missing-permission.md)
-- decision 2, as [ADR-0296](../../../../docs/adr/0296-how-a-persons-grants-combine-at-a-store-is-a-tenant-setting-union-by-default.md)
-- amends it).
--
-- `grants`: a principal holds a role at a scope. The principal is an employee (`EMPLOYEE`); an API
-- key, a service account, is a later slice and would be another `principal_kind`. The scope is
-- `TENANT` (no id), `COUNTRY` (an ISO 3166-1 alpha-2 code, reaching the stores whose published
-- locale names it), `STORE_GROUP` or `STORE` (a ULID). The assignments of 0024 and 0077 stay as
-- they are and read as grants at the scope they name.
--
-- A grant is revoked, not deleted: `revoke_time` and `revoked_by` say when and by whom, so the
-- table is its own trail beside the audit log. A principal holds a role at a scope at most once
-- while it is active (a partial unique index); a revoked one may be granted again.
--
-- `tenant_grant_resolution`: `UNION` or `MOST_SPECIFIC`. A tenant without a row is `UNION`, ADR-0158
-- decision 3's rule, so no existing person loses a right when this migration runs.
--
-- No foreign keys, as the assignment tables have none: the route checks every id, and RLS
-- partitions the tables a key would cross. No personal data: ids, a scope, and the admin ids who
-- granted and revoked.
--
-- Forward-only and additive, applied idempotently on every boot (ADR-0017).

CREATE TABLE IF NOT EXISTS grants (
    grant_id         text        PRIMARY KEY,
    tenant_id        text        NOT NULL,
    principal_kind   text        NOT NULL,
    principal_id     text        NOT NULL,
    role_template_id text        NOT NULL,
    scope_kind       text        NOT NULL,
    scope_id         text,
    created_by       text        NOT NULL,
    create_time      timestamptz NOT NULL DEFAULT now(),
    revoked_by       text,
    revoke_time      timestamptz,
    CONSTRAINT grants_principal_kind CHECK (principal_kind IN ('EMPLOYEE')),
    CONSTRAINT grants_scope_kind
        CHECK (scope_kind IN ('TENANT', 'COUNTRY', 'STORE_GROUP', 'STORE')),
    CONSTRAINT grants_scope_id_unless_tenant
        CHECK ((scope_kind = 'TENANT') = (scope_id IS NULL)),
    CONSTRAINT grants_revoked_together
        CHECK ((revoke_time IS NULL) = (revoked_by IS NULL))
);

CREATE UNIQUE INDEX IF NOT EXISTS grants_one_active
    ON grants (tenant_id, principal_kind, principal_id, role_template_id, scope_kind,
               COALESCE(scope_id, ''))
    WHERE revoke_time IS NULL;
-- A store's roster reads a tenant's active grants by scope; a person's, by principal.
CREATE INDEX IF NOT EXISTS grants_active_by_scope
    ON grants (tenant_id, scope_kind, scope_id) WHERE revoke_time IS NULL;
CREATE INDEX IF NOT EXISTS grants_by_principal
    ON grants (tenant_id, principal_kind, principal_id);

ALTER TABLE grants ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS grants_tenant_isolation ON grants;
CREATE POLICY grants_tenant_isolation ON grants
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT, INSERT, UPDATE ON grants TO app_tenant;

CREATE TABLE IF NOT EXISTS tenant_grant_resolution (
    tenant_id        text        PRIMARY KEY,
    grant_resolution text        NOT NULL,
    updated_by       text        NOT NULL,
    update_time      timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT tenant_grant_resolution_value
        CHECK (grant_resolution IN ('UNION', 'MOST_SPECIFIC'))
);

ALTER TABLE tenant_grant_resolution ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS tenant_grant_resolution_tenant_isolation ON tenant_grant_resolution;
CREATE POLICY tenant_grant_resolution_tenant_isolation ON tenant_grant_resolution
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT, INSERT, UPDATE ON tenant_grant_resolution TO app_tenant;
