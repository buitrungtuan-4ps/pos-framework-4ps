-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.
--
-- The cloud's schema (ADR-0350): what an empty database is built to. Each table stands with its keys,
-- indexes, row-level policy and grants. Until the file FROZEN stands beside this one a correction is made
-- here; from then on a change is a numbered file after it.
--
-- A tenant-scoped session is the role `app_tenant` with `app.tenant_id` set, and sees its own tenant's rows
-- only. The cloud's own role owns the tables and is not subject to the policies.

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'app_tenant') THEN
        CREATE ROLE app_tenant NOLOGIN;
    END IF;
END;
$$;

-- One row per single-use device activation code, stored as a hash, for one device slot.
-- ADR-0050.
CREATE TABLE activation_codes (
    code_hash bytea NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    device_id text NOT NULL,
    status text DEFAULT 'issued'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    redeemed_at timestamp with time zone,
    CONSTRAINT activation_codes_pkey PRIMARY KEY (code_hash)
);
CREATE INDEX activation_codes_issued_slot ON activation_codes USING btree (tenant_id, store_id, device_id) WHERE (status = 'issued'::text);

-- One row per single-use, time-limited console invitation, with the token's hash.
-- ADR-0067. Holds personal data (email).
CREATE TABLE admin_invites (
    id text NOT NULL,
    email text NOT NULL,
    name text NOT NULL,
    role text NOT NULL,
    token_hash bytea NOT NULL,
    invited_by text NOT NULL,
    expires_at bigint NOT NULL,
    accepted_at bigint,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT admin_invites_role_vocab CHECK ((role = ANY (ARRAY['owner'::text, 'admin'::text, 'ops'::text, 'viewer'::text]))),
    CONSTRAINT admin_invites_pkey PRIMARY KEY (id),
    CONSTRAINT admin_invites_token_hash_key UNIQUE (token_hash)
);
CREATE INDEX admin_invites_email ON admin_invites USING btree (lower(email));

-- One row per single-use console recovery code, stored as a hash.
-- ADR-0067.
CREATE TABLE admin_recovery_codes (
    id text NOT NULL,
    admin_id text NOT NULL,
    code_hash bytea NOT NULL,
    used_at bigint,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT admin_recovery_codes_pkey PRIMARY KEY (id),
    CONSTRAINT admin_recovery_codes_unique UNIQUE (admin_id, code_hash)
);
CREATE INDEX admin_recovery_codes_admin ON admin_recovery_codes USING btree (admin_id);

-- One row per signed-in console session, with its admin, client IP, user agent and sliding expiry.
-- ADR-0034, ADR-0067.
CREATE TABLE admin_sessions (
    token_hash bytea NOT NULL,
    expires_at bigint NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    admin_id text,
    ip text,
    user_agent text,
    absolute_expires_at bigint,
    idle_ttl_ms bigint,
    CONSTRAINT admin_sessions_pkey PRIMARY KEY (token_hash)
);
CREATE INDEX admin_sessions_admin ON admin_sessions USING btree (admin_id);
CREATE INDEX admin_sessions_expiry ON admin_sessions USING btree (expires_at);

-- One row per named console admin: email, password hash, TOTP secret, role and status.
-- ADR-0067. Holds personal data.
CREATE TABLE admin_users (
    id text NOT NULL,
    email text NOT NULL,
    name text NOT NULL,
    role text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    password_phc text NOT NULL,
    totp_secret bytea NOT NULL,
    last_used_totp_step bigint,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT admin_users_role_vocab CHECK ((role = ANY (ARRAY['owner'::text, 'admin'::text, 'ops'::text, 'viewer'::text]))),
    CONSTRAINT admin_users_status_vocab CHECK ((status = ANY (ARRAY['active'::text, 'suspended'::text]))),
    CONSTRAINT admin_users_pkey PRIMARY KEY (id)
);
CREATE UNIQUE INDEX admin_users_email_key ON admin_users USING btree (lower(email));

-- One row per operational alert, open until its condition clears.
-- ADR-0073. No personal data in the detail.
CREATE TABLE alerts (
    id text NOT NULL,
    tenant_id text,
    kind text NOT NULL,
    dedup_key text DEFAULT ''::text NOT NULL,
    severity text NOT NULL,
    summary text NOT NULL,
    detail jsonb NOT NULL,
    first_seen_at bigint NOT NULL,
    last_seen_at bigint NOT NULL,
    resolved_at bigint,
    acknowledged_at bigint,
    CONSTRAINT alerts_pkey PRIMARY KEY (id)
);
CREATE INDEX alerts_active ON alerts USING btree (last_seen_at DESC) WHERE (resolved_at IS NULL);
CREATE INDEX alerts_by_tenant_last_seen ON alerts USING btree (tenant_id, last_seen_at DESC);
CREATE UNIQUE INDEX alerts_open_key ON alerts USING btree (COALESCE(tenant_id, ''::text), kind, dedup_key) WHERE (resolved_at IS NULL);
ALTER TABLE alerts ENABLE ROW LEVEL SECURITY;
CREATE POLICY alerts_tenant_isolation ON alerts USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE alerts TO app_tenant;

-- One row per scoped API key, with its secret hash, tenant, partner label and allowed networks; a key
-- bound to a store serves only that store.
-- ADR-0037, ADR-0287.
CREATE TABLE api_keys (
    id text NOT NULL,
    tenant_id text NOT NULL,
    secret_hash bytea NOT NULL,
    scopes text[] NOT NULL,
    revoked boolean DEFAULT false NOT NULL,
    expires_at bigint,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    store_id text,
    label text,
    allowed_networks text[] DEFAULT '{}'::text[] NOT NULL,
    CONSTRAINT api_keys_pkey PRIMARY KEY (id)
);
CREATE INDEX api_keys_store ON api_keys USING btree (store_id) WHERE (store_id IS NOT NULL);
CREATE INDEX api_keys_tenant ON api_keys USING btree (tenant_id);

-- One append-only row per console change: who did what, to which entity, with before and after.
-- ADR-0069. Holds personal data (admin email).
CREATE TABLE audit_log (
    id text NOT NULL,
    tenant_id text,
    actor_admin_id text NOT NULL,
    actor_email text NOT NULL,
    actor_role text NOT NULL,
    action text NOT NULL,
    entity_type text NOT NULL,
    entity_id text NOT NULL,
    before jsonb,
    after jsonb,
    request_id text,
    at bigint NOT NULL,
    CONSTRAINT audit_log_pkey PRIMARY KEY (id)
);
CREATE INDEX audit_log_by_entity ON audit_log USING btree (tenant_id, entity_type, entity_id, at DESC);
CREATE INDEX audit_log_by_tenant_at ON audit_log USING btree (tenant_id, at DESC);
CREATE INDEX audit_log_by_tenant_newest ON audit_log USING btree (tenant_id, at DESC, id DESC);
ALTER TABLE audit_log ENABLE ROW LEVEL SECURITY;
CREATE POLICY audit_log_tenant_isolation ON audit_log USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT ON TABLE audit_log TO app_tenant;

-- One row per brand of a tenant; archived, never deleted.
-- ADR-0065.
CREATE TABLE brands (
    brand_id text NOT NULL,
    tenant_id text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT brands_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT brands_pkey PRIMARY KEY (brand_id)
);
CREATE INDEX brands_by_tenant ON brands USING btree (tenant_id);
ALTER TABLE brands ENABLE ROW LEVEL SECURITY;
CREATE POLICY brands_tenant_isolation ON brands USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE brands TO app_tenant;

-- One row per authored promotion campaign, published to stores as configuration.
-- ADR-0077.
CREATE TABLE campaigns (
    tenant_id text NOT NULL,
    campaign_id text NOT NULL,
    campaign jsonb NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT campaigns_pkey PRIMARY KEY (tenant_id, campaign_id)
);
CREATE INDEX campaigns_by_tenant ON campaigns USING btree (tenant_id);
ALTER TABLE campaigns ENABLE ROW LEVEL SECURITY;
CREATE POLICY campaigns_tenant_isolation ON campaigns USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE campaigns TO app_tenant;

-- One row per course, in service order.
-- ADR-0130.
CREATE TABLE catalog_courses (
    course_id text NOT NULL,
    tenant_id text NOT NULL,
    name text NOT NULL,
    sort integer DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT catalog_courses_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT catalog_courses_pkey PRIMARY KEY (course_id)
);
CREATE INDEX catalog_courses_by_tenant ON catalog_courses USING btree (tenant_id);
ALTER TABLE catalog_courses ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_courses_tenant_isolation ON catalog_courses USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE catalog_courses TO app_tenant;

-- One row per category a screen groups items by, optionally nested and ordered among its siblings.
-- ADR-0066, ADR-0288, ADR-0312.
CREATE TABLE catalog_display_categories (
    display_category_id text NOT NULL,
    tenant_id text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    parent_display_category_id text,
    sort integer DEFAULT 0 NOT NULL,
    CONSTRAINT catalog_display_categories_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT catalog_display_categories_pkey PRIMARY KEY (display_category_id)
);
CREATE INDEX catalog_display_categories_by_tenant ON catalog_display_categories USING btree (tenant_id);
ALTER TABLE catalog_display_categories ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_display_categories_tenant_isolation ON catalog_display_categories USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE catalog_display_categories TO app_tenant;

-- One row per display sub-category within a display category.
-- ADR-0066.
CREATE TABLE catalog_display_subcategories (
    display_subcategory_id text NOT NULL,
    tenant_id text NOT NULL,
    display_category_id text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT catalog_display_subcategories_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT catalog_display_subcategories_pkey PRIMARY KEY (display_subcategory_id)
);
CREATE INDEX catalog_display_subcategories_by_tenant ON catalog_display_subcategories USING btree (tenant_id);
ALTER TABLE catalog_display_subcategories ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_display_subcategories_tenant_isolation ON catalog_display_subcategories USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE catalog_display_subcategories TO app_tenant;

-- One row per operational item category, for reporting and kitchen grouping.
-- ADR-0066.
CREATE TABLE catalog_item_categories (
    item_category_id text NOT NULL,
    tenant_id text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT catalog_item_categories_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT catalog_item_categories_pkey PRIMARY KEY (item_category_id)
);
CREATE INDEX catalog_item_categories_by_tenant ON catalog_item_categories USING btree (tenant_id);
ALTER TABLE catalog_item_categories ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_item_categories_tenant_isolation ON catalog_item_categories USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE catalog_item_categories TO app_tenant;

-- One row per operational item sub-category within a category.
-- ADR-0066.
CREATE TABLE catalog_item_subcategories (
    item_subcategory_id text NOT NULL,
    tenant_id text NOT NULL,
    item_category_id text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT catalog_item_subcategories_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT catalog_item_subcategories_pkey PRIMARY KEY (item_subcategory_id)
);
CREATE INDEX catalog_item_subcategories_by_tenant ON catalog_item_subcategories USING btree (tenant_id);
ALTER TABLE catalog_item_subcategories ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_item_subcategories_tenant_isolation ON catalog_item_subcategories USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE catalog_item_subcategories TO app_tenant;

-- One row per item of a tenant's product master, with its tax class, category, names, image, course,
-- codes and combo settings.
-- ADR-0066, ADR-0074, ADR-0075, ADR-0130, ADR-0222, ADR-0295.
CREATE TABLE catalog_items (
    menu_item_id text NOT NULL,
    tenant_id text NOT NULL,
    name text NOT NULL,
    tax_class_id text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    item_category_id text,
    item_subcategory_id text,
    name_translations jsonb DEFAULT '{}'::jsonb NOT NULL,
    image_ref text,
    course_id text,
    codes jsonb DEFAULT '{}'::jsonb NOT NULL,
    kind text DEFAULT 'ITEM_KIND_UNSPECIFIED'::text NOT NULL,
    combo_tax_mode text,
    combo_component_void text,
    CONSTRAINT catalog_items_combo_component_void CHECK (((combo_component_void IS NULL) OR (combo_component_void = ANY (ARRAY['COMBO_COMPONENT_VOID_REFUSE'::text, 'COMBO_COMPONENT_VOID_REPRICE_WITHOUT_COMPONENT'::text])))),
    CONSTRAINT catalog_items_combo_tax_mode CHECK (((combo_tax_mode IS NULL) OR (combo_tax_mode = ANY (ARRAY['COMBO_TAX_MODE_ALLOCATE_BY_STANDALONE_PRICE'::text, 'COMBO_TAX_MODE_COMBO_ITEM_RATE'::text])))),
    CONSTRAINT catalog_items_kind CHECK ((kind = ANY (ARRAY['ITEM_KIND_UNSPECIFIED'::text, 'ITEM_KIND_COMBO'::text]))),
    CONSTRAINT catalog_items_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT catalog_items_pkey PRIMARY KEY (menu_item_id)
);
CREATE INDEX catalog_items_by_tenant ON catalog_items USING btree (tenant_id);
CREATE INDEX catalog_items_by_tenant_name ON catalog_items USING btree (tenant_id, name, menu_item_id);
CREATE INDEX catalog_items_by_tenant_newest ON catalog_items USING btree (tenant_id, created_at DESC, menu_item_id DESC);
ALTER TABLE catalog_items ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_items_tenant_isolation ON catalog_items USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE catalog_items TO app_tenant;

-- One row per item's button in a sales channel's screen layout.
-- ADR-0066.
CREATE TABLE catalog_layout_buttons (
    tenant_id text NOT NULL,
    sales_channel text NOT NULL,
    menu_item_id text NOT NULL,
    display_category_id text NOT NULL,
    display_subcategory_id text,
    label text NOT NULL,
    grid_column integer,
    grid_row integer,
    sort integer DEFAULT 0 NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT catalog_layout_buttons_pkey PRIMARY KEY (tenant_id, sales_channel, menu_item_id)
);
CREATE INDEX catalog_layout_buttons_by_tenant_channel ON catalog_layout_buttons USING btree (tenant_id, sales_channel);
ALTER TABLE catalog_layout_buttons ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_layout_buttons_tenant_isolation ON catalog_layout_buttons USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE catalog_layout_buttons TO app_tenant;

-- One row per menu, channel and price list: how its prices derive from a base channel.
-- ADR-0292, ADR-0300.
CREATE TABLE catalog_menu_price_rules (
    tenant_id text NOT NULL,
    menu_id text NOT NULL,
    sales_channel text NOT NULL,
    base_sales_channel text NOT NULL,
    adjust_mode text DEFAULT 'PRICE_ADJUST_MODE_UNSPECIFIED'::text NOT NULL,
    amount bigint,
    bps integer,
    rounding_step bigint DEFAULT 0 NOT NULL,
    price_list_code text DEFAULT ''::text NOT NULL,
    CONSTRAINT catalog_menu_price_rules_base CHECK ((base_sales_channel <> sales_channel)),
    CONSTRAINT catalog_menu_price_rules_mode CHECK ((adjust_mode = ANY (ARRAY['PRICE_ADJUST_MODE_UNSPECIFIED'::text, 'PRICE_ADJUST_MODE_NONE'::text, 'PRICE_ADJUST_MODE_PLUS_AMOUNT'::text, 'PRICE_ADJUST_MODE_PLUS_PERCENT'::text]))),
    CONSTRAINT catalog_menu_price_rules_step CHECK ((rounding_step >= 0)),
    CONSTRAINT catalog_menu_price_rules_pkey PRIMARY KEY (menu_id, sales_channel, price_list_code)
);
CREATE INDEX catalog_menu_price_rules_by_tenant ON catalog_menu_price_rules USING btree (tenant_id);
ALTER TABLE catalog_menu_price_rules ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_menu_price_rules_tenant_isolation ON catalog_menu_price_rules USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE catalog_menu_price_rules TO app_tenant;

-- One row per section of a menu, used to organise placements while authoring.
-- ADR-0066.
CREATE TABLE catalog_menu_sections (
    menu_section_id text NOT NULL,
    tenant_id text NOT NULL,
    menu_id text NOT NULL,
    name text NOT NULL,
    sort integer DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT catalog_menu_sections_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT catalog_menu_sections_pkey PRIMARY KEY (menu_section_id)
);
CREATE INDEX catalog_menu_sections_by_menu ON catalog_menu_sections USING btree (tenant_id, menu_id);
ALTER TABLE catalog_menu_sections ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_menu_sections_tenant_isolation ON catalog_menu_sections USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE catalog_menu_sections TO app_tenant;

-- One row per menu, which may inherit from a parent menu.
-- ADR-0066.
CREATE TABLE catalog_menus (
    menu_id text NOT NULL,
    tenant_id text NOT NULL,
    name text NOT NULL,
    parent_menu_id text,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT catalog_menus_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT catalog_menus_pkey PRIMARY KEY (menu_id)
);
CREATE INDEX catalog_menus_by_tenant ON catalog_menus USING btree (tenant_id);
ALTER TABLE catalog_menus ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_menus_tenant_isolation ON catalog_menus USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE catalog_menus TO app_tenant;

-- One row per item a modifier group is attached to, with that item's overrides.
-- ADR-0291.
CREATE TABLE catalog_modifier_group_assignments (
    tenant_id text NOT NULL,
    modifier_group_id text NOT NULL,
    menu_item_id text NOT NULL,
    min_select integer,
    max_select integer,
    sort integer DEFAULT 0 NOT NULL,
    option_overrides jsonb DEFAULT '[]'::jsonb NOT NULL,
    CONSTRAINT catalog_modifier_group_assignments_pkey PRIMARY KEY (modifier_group_id, menu_item_id)
);
CREATE INDEX catalog_modifier_group_assignments_by_tenant ON catalog_modifier_group_assignments USING btree (tenant_id);
ALTER TABLE catalog_modifier_group_assignments ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_modifier_group_assignments_tenant_isolation ON catalog_modifier_group_assignments USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE catalog_modifier_group_assignments TO app_tenant;

-- One row per option of a modifier group: the item offered and what belongs to that link.
-- ADR-0291, ADR-0295. No personal data.
CREATE TABLE catalog_modifier_group_options (
    tenant_id text NOT NULL,
    modifier_group_id text NOT NULL,
    menu_item_id text NOT NULL,
    price_mode text DEFAULT 'OPTION_PRICE_MODE_UNSPECIFIED'::text NOT NULL,
    price_amount bigint,
    price_bps integer,
    preselected boolean DEFAULT false NOT NULL,
    max_quantity integer DEFAULT 1 NOT NULL,
    sort integer DEFAULT 0 NOT NULL,
    allocation_price bigint,
    CONSTRAINT catalog_modifier_group_options_allocation_price CHECK (((allocation_price IS NULL) OR (allocation_price > 0))),
    CONSTRAINT catalog_modifier_group_options_price_mode CHECK ((price_mode = ANY (ARRAY['OPTION_PRICE_MODE_UNSPECIFIED'::text, 'OPTION_PRICE_MODE_INHERIT'::text, 'OPTION_PRICE_MODE_FIXED'::text, 'OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT'::text, 'OPTION_PRICE_MODE_ITEM_PLUS_PERCENT'::text, 'OPTION_PRICE_MODE_FREE'::text]))),
    CONSTRAINT catalog_modifier_group_options_quantity CHECK (((max_quantity >= 1) AND (max_quantity <= 99))),
    CONSTRAINT catalog_modifier_group_options_pkey PRIMARY KEY (modifier_group_id, menu_item_id)
);
CREATE INDEX catalog_modifier_group_options_by_tenant ON catalog_modifier_group_options USING btree (tenant_id);
ALTER TABLE catalog_modifier_group_options ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_modifier_group_options_tenant_isolation ON catalog_modifier_group_options USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE catalog_modifier_group_options TO app_tenant;

-- One row per modifier or option group: its selection rule, pricing mode and names.
-- ADR-0066, ADR-0063, ADR-0291.
CREATE TABLE catalog_modifier_groups (
    modifier_group_id text NOT NULL,
    tenant_id text NOT NULL,
    name text NOT NULL,
    min_select integer DEFAULT 0 NOT NULL,
    max_select integer DEFAULT 0 NOT NULL,
    member_item_ids jsonb DEFAULT '[]'::jsonb NOT NULL,
    attached_item_ids jsonb DEFAULT '[]'::jsonb NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    pricing_mode text DEFAULT 'GROUP_PRICING_MODE_UNSPECIFIED'::text NOT NULL,
    split boolean DEFAULT false NOT NULL,
    kitchen_only boolean DEFAULT false NOT NULL,
    name_translations jsonb DEFAULT '{}'::jsonb NOT NULL,
    CONSTRAINT catalog_modifier_groups_pricing_mode CHECK ((pricing_mode = ANY (ARRAY['GROUP_PRICING_MODE_UNSPECIFIED'::text, 'GROUP_PRICING_MODE_SUM'::text, 'GROUP_PRICING_MODE_MAX'::text, 'GROUP_PRICING_MODE_AVERAGE_ROUND_UP'::text]))),
    CONSTRAINT catalog_modifier_groups_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT catalog_modifier_groups_pkey PRIMARY KEY (modifier_group_id)
);
CREATE INDEX catalog_modifier_groups_by_tenant ON catalog_modifier_groups USING btree (tenant_id);
ALTER TABLE catalog_modifier_groups ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_modifier_groups_tenant_isolation ON catalog_modifier_groups USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE catalog_modifier_groups TO app_tenant;

-- One row per item on a menu, with its channel and price-list prices and availability windows.
-- ADR-0066, ADR-0292, ADR-0302.
CREATE TABLE catalog_placements (
    tenant_id text NOT NULL,
    menu_id text NOT NULL,
    menu_item_id text NOT NULL,
    prices jsonb NOT NULL,
    available boolean DEFAULT true NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    menu_section_id text,
    availability jsonb DEFAULT '[]'::jsonb NOT NULL,
    list_prices jsonb DEFAULT '[]'::jsonb NOT NULL,
    CONSTRAINT catalog_placements_pkey PRIMARY KEY (menu_id, menu_item_id)
);
CREATE INDEX catalog_placements_by_menu ON catalog_placements USING btree (tenant_id, menu_id);
ALTER TABLE catalog_placements ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_placements_tenant_isolation ON catalog_placements USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE catalog_placements TO app_tenant;

-- One row per named tax class that items belong to.
-- ADR-0066.
CREATE TABLE catalog_tax_classes (
    tax_class_id text NOT NULL,
    tenant_id text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT catalog_tax_classes_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT catalog_tax_classes_pkey PRIMARY KEY (tax_class_id)
);
CREATE INDEX catalog_tax_classes_by_tenant ON catalog_tax_classes USING btree (tenant_id);
ALTER TABLE catalog_tax_classes ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_tax_classes_tenant_isolation ON catalog_tax_classes USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE catalog_tax_classes TO app_tenant;

-- One row per tenant, giving its tax-rate table as a whole a version for conditional saves.
-- ADR-0094, ADR-0095.
CREATE TABLE catalog_tax_rate_versions (
    tenant_id text NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT catalog_tax_rate_versions_pkey PRIMARY KEY (tenant_id)
);
ALTER TABLE catalog_tax_rate_versions ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_tax_rate_versions_tenant_isolation ON catalog_tax_rate_versions USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE catalog_tax_rate_versions TO app_tenant;

-- One row per tax class and sales channel: the rate in basis points and its invoice components.
-- ADR-0074, ADR-0104, ADR-0105.
CREATE TABLE catalog_tax_rates (
    tenant_id text NOT NULL,
    tax_class_id text NOT NULL,
    sales_channel text NOT NULL,
    rate_bps integer NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    components jsonb DEFAULT '[]'::jsonb NOT NULL,
    CONSTRAINT catalog_tax_rates_bps CHECK (((rate_bps >= 0) AND (rate_bps <= 10000))),
    CONSTRAINT catalog_tax_rates_pkey PRIMARY KEY (tenant_id, tax_class_id, sales_channel)
);
CREATE INDEX catalog_tax_rates_by_tenant ON catalog_tax_rates USING btree (tenant_id);
ALTER TABLE catalog_tax_rates ENABLE ROW LEVEL SECURITY;
CREATE POLICY catalog_tax_rates_tenant_isolation ON catalog_tax_rates USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE catalog_tax_rates TO app_tenant;

-- One row per offered chain head refused for contradicting a recorded one.
-- ADR-0131. No personal data.
CREATE TABLE chain_anchor_conflicts (
    conflict_id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    chain_seq bigint NOT NULL,
    held_head text NOT NULL,
    offered_head text NOT NULL,
    offered_event_id text NOT NULL,
    noticed_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT chain_anchor_conflicts_pkey PRIMARY KEY (conflict_id)
);
CREATE INDEX chain_anchor_conflicts_by_store ON chain_anchor_conflicts USING btree (tenant_id, store_id, noticed_at DESC);
CREATE INDEX chain_anchor_conflicts_by_tenant ON chain_anchor_conflicts USING btree (tenant_id, noticed_at DESC);
ALTER TABLE chain_anchor_conflicts ENABLE ROW LEVEL SECURITY;
CREATE POLICY chain_anchor_conflicts_tenant_isolation ON chain_anchor_conflicts USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT ON TABLE chain_anchor_conflicts TO app_tenant;

-- One row per event-chain head a store published, one per chain length.
-- ADR-0131. No personal data.
CREATE TABLE chain_anchors (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    chain_seq bigint NOT NULL,
    chain_head text NOT NULL,
    unchained bigint NOT NULL,
    observed_at bigint NOT NULL,
    recorded_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT chain_anchors_pkey PRIMARY KEY (tenant_id, store_id, chain_seq)
);
CREATE INDEX chain_anchors_head ON chain_anchors USING btree (tenant_id, store_id, chain_seq DESC);
ALTER TABLE chain_anchors ENABLE ROW LEVEL SECURITY;
CREATE POLICY chain_anchors_tenant_isolation ON chain_anchors USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT ON TABLE chain_anchors TO app_tenant;

-- One row per store in a batch publish: applied, skipped or failed.
-- ADR-0122.
CREATE TABLE config_batch_results (
    tenant_id text NOT NULL,
    batch_id text NOT NULL,
    store_id text NOT NULL,
    outcome text NOT NULL,
    detail text,
    version_id text,
    at bigint NOT NULL,
    CONSTRAINT config_batch_results_outcome CHECK ((outcome = ANY (ARRAY['applied'::text, 'skipped'::text, 'failed'::text]))),
    CONSTRAINT config_batch_results_pkey PRIMARY KEY (tenant_id, batch_id, store_id)
);
CREATE INDEX config_batch_results_by_store ON config_batch_results USING btree (tenant_id, store_id, at DESC);
ALTER TABLE config_batch_results ENABLE ROW LEVEL SECURITY;
CREATE POLICY config_batch_results_tenant_isolation ON config_batch_results USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE config_batch_results TO app_tenant;

-- One row per batch publish to a store group: what, by whom and when.
-- ADR-0122.
CREATE TABLE config_batches (
    tenant_id text NOT NULL,
    batch_id text NOT NULL,
    group_id text NOT NULL,
    node text NOT NULL,
    arguments jsonb NOT NULL,
    actor_email text NOT NULL,
    started_at bigint NOT NULL,
    finished_at bigint,
    CONSTRAINT config_batches_pkey PRIMARY KEY (tenant_id, batch_id)
);
CREATE INDEX config_batches_by_group ON config_batches USING btree (tenant_id, group_id, started_at DESC);
ALTER TABLE config_batches ENABLE ROW LEVEL SECURITY;
CREATE POLICY config_batches_tenant_isolation ON config_batches USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE config_batches TO app_tenant;

-- One row per saved, unpublished configuration node of a store.
-- ADR-0331. Deleted on publish, discard or store archive; holds business contact details.
CREATE TABLE config_node_drafts (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    node text NOT NULL,
    doc jsonb NOT NULL,
    update_time timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT config_node_drafts_pkey PRIMARY KEY (tenant_id, store_id, node)
);
ALTER TABLE config_node_drafts ENABLE ROW LEVEL SECURITY;
CREATE POLICY config_node_drafts_tenant_isolation ON config_node_drafts USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE config_node_drafts TO app_tenant;

-- One row per published configuration version of a store.
-- ADR-0306, ADR-0368. The newest K + 1, and as many a person published as config_history.versions_kept says.
-- Only the current one holds staff names, codes and PIN hashes (ADR-0362).
CREATE TABLE config_tree_versions (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    seq bigint NOT NULL,
    version_id text NOT NULL,
    effective jsonb NOT NULL,
    nodes jsonb DEFAULT '[]'::jsonb NOT NULL,
    automatic boolean DEFAULT false NOT NULL,
    CONSTRAINT config_tree_versions_pkey PRIMARY KEY (tenant_id, store_id, seq),
    CONSTRAINT config_tree_versions_tenant_id_store_id_version_id_key UNIQUE (tenant_id, store_id, version_id)
);
ALTER TABLE config_tree_versions ENABLE ROW LEVEL SECURITY;
CREATE POLICY config_tree_versions_tenant_isolation ON config_tree_versions USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE ON TABLE config_tree_versions TO app_tenant;
GRANT UPDATE (effective) ON TABLE config_tree_versions TO app_tenant;

-- One row per store: its authored configuration layers and the head of its published versions.
-- ADR-0033, ADR-0306.
CREATE TABLE config_trees (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    state jsonb NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    head_version_id text,
    head_seq bigint DEFAULT 0 NOT NULL,
    node_versions jsonb DEFAULT '{}'::jsonb NOT NULL,
    CONSTRAINT config_trees_pkey PRIMARY KEY (tenant_id, store_id)
);
ALTER TABLE config_trees ENABLE ROW LEVEL SECURITY;
CREATE POLICY config_trees_tenant_isolation ON config_trees USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE config_trees TO app_tenant;

-- One row per store and subject: a store whose events name the subject (named), or one the Data
-- Protection contact asked to erase it (not named), with the store's latest answer and when it came. An
-- answer_time with no answer is a store that did not say what it did. ADR-0206, ADR-0359. Ids only.
CREATE TABLE custom_subjects (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    subject_id text NOT NULL,
    first_time timestamp with time zone NOT NULL,
    masked_time timestamp with time zone,
    named boolean DEFAULT true NOT NULL,
    answer text,
    answer_time timestamp with time zone,
    CONSTRAINT custom_subjects_pkey PRIMARY KEY (tenant_id, store_id, subject_id)
);
CREATE INDEX custom_subjects_by_subject ON custom_subjects USING btree (tenant_id, subject_id);
ALTER TABLE custom_subjects ENABLE ROW LEVEL SECURITY;
CREATE POLICY custom_subjects_tenant_isolation ON custom_subjects USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT ON TABLE custom_subjects TO app_tenant;

-- One row per store: the last event folded into custom_values and custom_subjects.
-- ADR-0194, ADR-0206.
CREATE TABLE custom_value_cursors (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    event_id text NOT NULL,
    "position" bigint NOT NULL,
    update_time timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT custom_value_cursors_pkey PRIMARY KEY (tenant_id, store_id)
);
ALTER TABLE custom_value_cursors ENABLE ROW LEVEL SECURITY;
CREATE POLICY custom_value_cursors_tenant_isolation ON custom_value_cursors USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT ON TABLE custom_value_cursors TO app_tenant;

-- One row per object and custom field: its current value, folded from store events.
-- ADR-0194, ADR-0206. No personal values.
CREATE TABLE custom_values (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    object_id text NOT NULL,
    custom_field_id text NOT NULL,
    object text,
    object_type_id text,
    value jsonb NOT NULL,
    subject_id text,
    package_version_id text NOT NULL,
    update_time timestamp with time zone NOT NULL,
    CONSTRAINT custom_values_pkey PRIMARY KEY (tenant_id, store_id, object_id, custom_field_id)
);
CREATE INDEX custom_values_by_object ON custom_values USING btree (tenant_id, object, custom_field_id) WHERE (object IS NOT NULL);
CREATE INDEX custom_values_by_object_type ON custom_values USING btree (tenant_id, object_type_id, custom_field_id) WHERE (object_type_id IS NOT NULL);
ALTER TABLE custom_values ENABLE ROW LEVEL SECURITY;
CREATE POLICY custom_values_tenant_isolation ON custom_values USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT ON TABLE custom_values TO app_tenant;

-- One row per claim an unassigned box opens to be bound to a device slot and collect its credential.
-- ADR-0148.
CREATE TABLE device_claims (
    claim_id text NOT NULL,
    user_code_hash bytea NOT NULL,
    secret_hash bytea NOT NULL,
    status text DEFAULT 'pending'::text NOT NULL,
    tenant_id text,
    store_id text,
    device_id text,
    credential_id text,
    expires_at bigint NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    bound_at timestamp with time zone,
    collected_at timestamp with time zone,
    CONSTRAINT device_claims_status CHECK ((status = ANY (ARRAY['pending'::text, 'bound'::text, 'collected'::text]))),
    CONSTRAINT device_claims_pkey PRIMARY KEY (claim_id),
    CONSTRAINT device_claims_user_code_hash_key UNIQUE (user_code_hash)
);

-- One row per activated device's long-lived credential, with only the secret's hash.
-- ADR-0050.
CREATE TABLE device_credentials (
    id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    device_id text NOT NULL,
    secret_hash bytea NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT device_credentials_pkey PRIMARY KEY (id)
);
CREATE INDEX device_credentials_slot ON device_credentials USING btree (tenant_id, store_id, device_id);

-- One row per device a store proposes and an admin approves or rejects, with the settings an operator
-- gives a printer or till.
-- ADR-0041, ADR-0100, ADR-0112, ADR-0160, ADR-0165, ADR-0167, ADR-0201.
CREATE TABLE device_proposals (
    id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    kind text NOT NULL,
    name text NOT NULL,
    address text NOT NULL,
    status text DEFAULT 'pending'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    resolved_at timestamp with time zone,
    connection text,
    station_id text,
    agent_device_id text,
    drawer_attached boolean DEFAULT false NOT NULL,
    paper_width text,
    cuts_paper boolean,
    receipt_printer_id text,
    receipt_language text,
    receipt_second_language text,
    opening_float_minor bigint,
    device_class text,
    CONSTRAINT device_proposals_pkey PRIMARY KEY (id)
);
CREATE INDEX device_proposals_agent ON device_proposals USING btree (tenant_id, agent_device_id) WHERE (agent_device_id IS NOT NULL);
CREATE INDEX device_proposals_pending ON device_proposals USING btree (tenant_id, created_at) WHERE (status = 'pending'::text);
CREATE INDEX device_proposals_tenant ON device_proposals USING btree (tenant_id);
ALTER TABLE device_proposals ENABLE ROW LEVEL SECURITY;
CREATE POLICY device_proposals_tenant_isolation ON device_proposals USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE device_proposals TO app_tenant;

-- One row per device identity: its name, kind and store.
-- ADR-0065.
CREATE TABLE devices (
    device_id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    name text NOT NULL,
    kind text DEFAULT 'unknown'::text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT devices_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT devices_pkey PRIMARY KEY (device_id)
);
CREATE INDEX devices_by_store ON devices USING btree (tenant_id, store_id);
ALTER TABLE devices ENABLE ROW LEVEL SECURITY;
CREATE POLICY devices_tenant_isolation ON devices USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE devices TO app_tenant;

-- One row per invoice correction a store manager asked for, awaiting or holding a decision.
-- ADR-0250. Kept with the tenant's e-invoices; people by id only.
CREATE TABLE einvoice_correction_requests (
    tenant_id text NOT NULL,
    request_id text NOT NULL,
    store_id text NOT NULL,
    bill_id text NOT NULL,
    amount_minor bigint NOT NULL,
    currency_code text NOT NULL,
    kind text NOT NULL,
    reason_code_id text,
    requested_by text,
    requested_time_ms bigint NOT NULL,
    status text NOT NULL,
    decided_by_user_id text,
    decided_time_ms bigint,
    CONSTRAINT einvoice_correction_requests_pkey PRIMARY KEY (tenant_id, request_id)
);
CREATE INDEX einvoice_correction_requests_by_status ON einvoice_correction_requests USING btree (tenant_id, status, requested_time_ms);
ALTER TABLE einvoice_correction_requests ENABLE ROW LEVEL SECURITY;
CREATE POLICY einvoice_correction_requests_tenant_isolation ON einvoice_correction_requests USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE einvoice_correction_requests TO app_tenant;

-- One row per store: where the last event the e-invoice feed has read stands in the log.
-- ADR-0241, ADR-0349.
CREATE TABLE einvoice_feed_cursors (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    event_id text NOT NULL,
    "position" bigint NOT NULL,
    CONSTRAINT einvoice_feed_cursors_pkey PRIMARY KEY (tenant_id, store_id)
);
ALTER TABLE einvoice_feed_cursors ENABLE ROW LEVEL SECURITY;
CREATE POLICY einvoice_feed_cursors_tenant_isolation ON einvoice_feed_cursors USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE einvoice_feed_cursors TO app_tenant;

-- One row per voided bill whose invoice has not arrived, or waits for the vendor's number: the void is
-- applied when it does, or has it.
-- ADR-0349, ADR-0251. No personal data.
CREATE TABLE einvoice_held_voids (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    bill_id text NOT NULL,
    void_event_id text NOT NULL,
    applied_kind text,
    held_at_ms bigint NOT NULL,
    waits_for_number boolean NOT NULL,
    CONSTRAINT einvoice_held_voids_pkey PRIMARY KEY (tenant_id, store_id, bill_id)
);
CREATE INDEX einvoice_held_voids_waiting ON einvoice_held_voids USING btree (tenant_id, store_id, held_at_ms) WHERE (waits_for_number);
ALTER TABLE einvoice_held_voids ENABLE ROW LEVEL SECURITY;
CREATE POLICY einvoice_held_voids_tenant_isolation ON einvoice_held_voids USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE einvoice_held_voids TO app_tenant;

-- At most one row: while it is there no e-invoice is submitted, no correction numbered and no symbol
-- recorded, because this database was recovered to an earlier minute.
-- ADR-0388. Written by deploy/recovery/restore.sh, removed by `pos-cloud einvoice release`.
CREATE TABLE einvoice_hold (
    held boolean DEFAULT true NOT NULL,
    reason text NOT NULL,
    since timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT einvoice_hold_pkey PRIMARY KEY (held),
    CONSTRAINT einvoice_hold_one_row CHECK (held)
);

-- One row per correction symbol whose last number the provider knew and this database had lost: the
-- next number follows it. No personal data.
-- ADR-0388.
CREATE TABLE einvoice_number_floors (
    tenant_id text NOT NULL,
    symbol text NOT NULL,
    last_number text NOT NULL,
    CONSTRAINT einvoice_number_floors_pkey PRIMARY KEY (tenant_id, symbol)
);
ALTER TABLE einvoice_number_floors ENABLE ROW LEVEL SECURITY;
CREATE POLICY einvoice_number_floors_tenant_isolation ON einvoice_number_floors USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE einvoice_number_floors TO app_tenant;

-- One row per e-invoice a store issued or the cloud recorded as a correction, with its submission
-- state.
-- ADR-0241, ADR-0225, ADR-0245. Kept with the invoice; buyer named by subject id only.
CREATE TABLE einvoice_submissions (
    tenant_id text NOT NULL,
    invoice_id text NOT NULL,
    store_id text NOT NULL,
    bill_id text NOT NULL,
    invoice_number text NOT NULL,
    kind text NOT NULL,
    issued_on text NOT NULL,
    total_minor bigint NOT NULL,
    currency text NOT NULL,
    buyer_subject_id text,
    connection_id text,
    corrects_invoice_number text,
    state text NOT NULL,
    failed_attempts integer DEFAULT 0 NOT NULL,
    next_attempt_ms bigint NOT NULL,
    authority_reference text,
    refusal text,
    recorded_at_ms bigint NOT NULL,
    updated_at_ms bigint NOT NULL,
    CONSTRAINT einvoice_submissions_pkey PRIMARY KEY (tenant_id, invoice_id)
);
CREATE INDEX einvoice_submissions_by_bill ON einvoice_submissions USING btree (tenant_id, store_id, bill_id);
CREATE INDEX einvoice_submissions_by_store ON einvoice_submissions USING btree (tenant_id, store_id, recorded_at_ms);
CREATE INDEX einvoice_submissions_due ON einvoice_submissions USING btree (next_attempt_ms) WHERE (state = ANY (ARRAY['PENDING'::text, 'RETRYING'::text]));
CREATE INDEX einvoice_submissions_unsubmitted ON einvoice_submissions USING btree (tenant_id, issued_on) WHERE (state <> 'SUBMITTED'::text);
CREATE UNIQUE INDEX einvoice_submissions_number ON einvoice_submissions USING btree (tenant_id, invoice_number);
ALTER TABLE einvoice_submissions ENABLE ROW LEVEL SECURITY;
CREATE POLICY einvoice_submissions_tenant_isolation ON einvoice_submissions USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE einvoice_submissions TO app_tenant;

-- One row per e-invoice symbol given to a tenant's store or corrections, never reused.
-- ADR-0240. Kept for good. No personal data.
CREATE TABLE einvoice_symbols (
    tenant_id text NOT NULL,
    symbol text NOT NULL,
    store_id text,
    lease_generation bigint,
    source text NOT NULL,
    recorded_at_ms bigint NOT NULL,
    CONSTRAINT einvoice_symbols_pkey PRIMARY KEY (tenant_id, symbol)
);
ALTER TABLE einvoice_symbols ENABLE ROW LEVEL SECURITY;
CREATE POLICY einvoice_symbols_tenant_isolation ON einvoice_symbols USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT ON TABLE einvoice_symbols TO app_tenant;

-- One row per employee's role across a store group or every store of the tenant.
-- ADR-0158, ADR-0122.
CREATE TABLE employee_scope_assignments (
    assignment_id text NOT NULL,
    tenant_id text NOT NULL,
    employee_id text NOT NULL,
    role_template_id text NOT NULL,
    scope_kind text NOT NULL,
    store_group_id text,
    create_time timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT employee_scope_assignments_group_iff_store_group CHECK (((scope_kind = 'STORE_GROUP'::text) = (store_group_id IS NOT NULL))),
    CONSTRAINT employee_scope_assignments_scope_kind CHECK ((scope_kind = ANY (ARRAY['STORE_GROUP'::text, 'TENANT'::text]))),
    CONSTRAINT employee_scope_assignments_pkey PRIMARY KEY (assignment_id)
);
CREATE INDEX employee_scope_assignments_by_employee ON employee_scope_assignments USING btree (tenant_id, employee_id);
CREATE INDEX employee_scope_assignments_by_scope ON employee_scope_assignments USING btree (tenant_id, scope_kind, store_group_id);
CREATE UNIQUE INDEX employee_scope_assignments_one_per_group ON employee_scope_assignments USING btree (tenant_id, employee_id, store_group_id) WHERE (scope_kind = 'STORE_GROUP'::text);
CREATE UNIQUE INDEX employee_scope_assignments_one_tenant_wide ON employee_scope_assignments USING btree (tenant_id, employee_id) WHERE (scope_kind = 'TENANT'::text);
ALTER TABLE employee_scope_assignments ENABLE ROW LEVEL SECURITY;
CREATE POLICY employee_scope_assignments_tenant_isolation ON employee_scope_assignments USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE ON TABLE employee_scope_assignments TO app_tenant;

-- One row per employee's role at one store.
-- ADR-0070.
CREATE TABLE employee_store_assignments (
    id text NOT NULL,
    tenant_id text NOT NULL,
    employee_id text NOT NULL,
    store_id text NOT NULL,
    role_template_id text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT employee_store_assignments_pkey PRIMARY KEY (id)
);
CREATE INDEX employee_store_assignments_by_employee ON employee_store_assignments USING btree (tenant_id, employee_id);
CREATE INDEX employee_store_assignments_by_store ON employee_store_assignments USING btree (tenant_id, store_id);
CREATE UNIQUE INDEX employee_store_assignments_unique ON employee_store_assignments USING btree (tenant_id, employee_id, store_id);
ALTER TABLE employee_store_assignments ENABLE ROW LEVEL SECURITY;
CREATE POLICY employee_store_assignments_tenant_isolation ON employee_store_assignments USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE ON TABLE employee_store_assignments TO app_tenant;

-- One row per store employee of a tenant: name, staff code, status and PIN hash; archived, never
-- deleted.
-- ADR-0070, ADR-0035. Holds personal data.
CREATE TABLE employees (
    id text NOT NULL,
    tenant_id text NOT NULL,
    code text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    pin_phc text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    archived_at timestamp with time zone,
    masked_at timestamp with time zone,
    CONSTRAINT employees_archived_at CHECK (((status = 'archived'::text) = (archived_at IS NOT NULL))),
    CONSTRAINT employees_masked_stay_archived CHECK (((masked_at IS NULL) OR (status = 'archived'::text))),
    CONSTRAINT employees_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT employees_pkey PRIMARY KEY (id)
);
CREATE INDEX employees_by_tenant ON employees USING btree (tenant_id);
CREATE INDEX employees_by_tenant_name ON employees USING btree (tenant_id, name, id);
CREATE INDEX employees_by_tenant_newest ON employees USING btree (tenant_id, created_at DESC, id DESC);
CREATE INDEX employees_unmasked_by_archived ON employees USING btree (tenant_id, archived_at) WHERE ((status = 'archived'::text) AND (masked_at IS NULL));
CREATE UNIQUE INDEX employees_code_key ON employees USING btree (tenant_id, code);
ALTER TABLE employees ENABLE ROW LEVEL SECURITY;
CREATE POLICY employees_tenant_isolation ON employees USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE employees TO app_tenant;

-- One row per archived month restored and kept hot until a set time.
-- ADR-0308.
CREATE TABLE event_archive_holds (
    month date NOT NULL,
    hold_until date NOT NULL,
    restored_time_ms bigint,
    CONSTRAINT event_archive_holds_month_check CHECK ((EXTRACT(day FROM month) = (1)::numeric)),
    CONSTRAINT event_archive_holds_pkey PRIMARY KEY (month)
);

-- One row per store and business day whose events the cloud is short of, and the store cannot send
-- again. Goes when the day is found whole; one nobody acknowledged goes too once it is no longer compared.
-- ADR-0381. No personal data.
CREATE TABLE event_day_gaps (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    business_date date NOT NULL,
    store_events bigint NOT NULL,
    cloud_events bigint NOT NULL,
    noticed_at_ms bigint NOT NULL,
    acknowledged_at_ms bigint,
    acknowledged_reason text,
    CONSTRAINT event_day_gaps_pkey PRIMARY KEY (tenant_id, store_id, business_date)
);
ALTER TABLE event_day_gaps ENABLE ROW LEVEL SECURITY;
CREATE POLICY event_day_gaps_tenant_isolation ON event_day_gaps USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE event_day_gaps TO app_tenant;

-- One row per store-month of events written to the object store and verified.
-- ADR-0308, ADR-0149.
CREATE TABLE event_archive_runs (
    run_id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    month date NOT NULL,
    events bigint NOT NULL,
    parts integer NOT NULL,
    manifest_key text NOT NULL,
    max_receipt_number bigint,
    archived_time_ms bigint NOT NULL,
    deleted_time_ms bigint,
    CONSTRAINT event_archive_runs_month_check CHECK ((EXTRACT(day FROM month) = (1)::numeric)),
    CONSTRAINT event_archive_runs_pkey PRIMARY KEY (run_id)
);
CREATE INDEX event_archive_runs_store_month ON event_archive_runs USING btree (store_id, month);

-- One event per row awaiting onward publish, as the EventStore port requires.
-- ADR-0026.
CREATE TABLE event_outbox (
    "position" bigint NOT NULL,
    store_id text NOT NULL,
    envelope json NOT NULL,
    CONSTRAINT event_outbox_pkey PRIMARY KEY ("position")
);
CREATE INDEX event_outbox_store ON event_outbox USING btree (store_id, "position");
ALTER TABLE event_outbox ALTER COLUMN "position" ADD GENERATED ALWAYS AS IDENTITY ( SEQUENCE NAME event_outbox_position_seq START WITH 1 INCREMENT BY 1 NO MINVALUE NO MAXVALUE CACHE 1
);

-- One row per scope (cell, country, tenant or both): how long events are kept.
-- ADR-0308.
CREATE TABLE event_retention_policies (
    tenant_id text,
    country_code text,
    hot_months integer,
    archive_keep_months integer,
    updated_time_ms bigint NOT NULL,
    updated_by text NOT NULL,
    CONSTRAINT event_retention_policies_archive_keep_months_check CHECK (((archive_keep_months IS NULL) OR ((archive_keep_months >= 1) AND (archive_keep_months <= 1200)))),
    CONSTRAINT event_retention_policies_country_code_check CHECK (((country_code IS NULL) OR (country_code ~ '^[A-Z]{2}$'::text))),
    CONSTRAINT event_retention_policies_hot_months_check CHECK (((hot_months IS NULL) OR ((hot_months >= 1) AND (hot_months <= 240))))
);
CREATE UNIQUE INDEX event_retention_policies_scope ON event_retention_policies USING btree (COALESCE(tenant_id, ''::text), COALESCE(country_code, ''::text));

-- One row per event from a store: the append-only cloud event log, partitioned by month.
-- ADR-0022, ADR-0026, ADR-0308. No rows are archived or deleted without a retention policy.
-- `position` is the order events arrived in, from one sequence; 0 only on a row restored from an
-- archive, which every reader had passed (ADR-0349, ADR-0351). The sequence caches nothing: a cached
-- range would hand a store's later append a lower position over another connection.
CREATE SEQUENCE events_position_seq AS bigint CACHE 1;
GRANT USAGE ON SEQUENCE events_position_seq TO app_tenant;
CREATE TABLE events (
    business_date date NOT NULL,
    event_id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    envelope json NOT NULL,
    ingested_at timestamp with time zone DEFAULT now() NOT NULL,
    "position" bigint NOT NULL,
    CONSTRAINT events_position_check CHECK (("position" >= 0)),
    CONSTRAINT events_pkey PRIMARY KEY (business_date, event_id)
)
PARTITION BY RANGE (business_date);
CREATE INDEX events_store_event ON events USING btree (store_id, event_id);
CREATE INDEX events_store_position ON events USING btree (store_id, "position", event_id);
CREATE INDEX events_tenant_store_date ON events USING btree (tenant_id, store_id, business_date);
ALTER TABLE events ENABLE ROW LEVEL SECURITY;
CREATE POLICY events_tenant_isolation ON events USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT ON TABLE events TO app_tenant;
-- Partition of events for a row whose month has no partition of its own.
-- ADR-0022.
CREATE TABLE events_default PARTITION OF events DEFAULT;

-- One row per fee rule at tenant, brand or store scope.
-- ADR-0159. No personal data.
CREATE TABLE fee_rules (
    tenant_id text NOT NULL,
    scope text NOT NULL,
    scope_id text NOT NULL,
    fee_id text NOT NULL,
    doc jsonb NOT NULL,
    update_time timestamp with time zone NOT NULL,
    updated_by text NOT NULL,
    CONSTRAINT fee_rules_pkey PRIMARY KEY (tenant_id, scope, scope_id, fee_id)
);
ALTER TABLE fee_rules ENABLE ROW LEVEL SECURITY;
CREATE POLICY fee_rules_tenant_isolation ON fee_rules USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE fee_rules TO app_tenant;

-- One row per area of a store's floor, optionally inside another area; archived, never deleted.
-- ADR-0072, ADR-0211.
CREATE TABLE floor_areas (
    id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    parent_area_id text,
    CONSTRAINT floor_areas_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT floor_areas_pkey PRIMARY KEY (id)
);
CREATE INDEX floor_areas_by_parent ON floor_areas USING btree (tenant_id, parent_area_id);
CREATE INDEX floor_areas_by_store ON floor_areas USING btree (tenant_id, store_id);
ALTER TABLE floor_areas ENABLE ROW LEVEL SECURITY;
CREATE POLICY floor_areas_tenant_isolation ON floor_areas USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE floor_areas TO app_tenant;

-- One row per table in a floor area; archived, never deleted.
-- ADR-0072.
CREATE TABLE floor_tables (
    id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    area_id text NOT NULL,
    label text NOT NULL,
    seats integer DEFAULT 0 NOT NULL,
    grid_column integer,
    grid_row integer,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT floor_tables_seats CHECK ((seats >= 0)),
    CONSTRAINT floor_tables_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT floor_tables_pkey PRIMARY KEY (id)
);
CREATE INDEX floor_tables_by_area ON floor_tables USING btree (tenant_id, area_id);
CREATE INDEX floor_tables_by_store ON floor_tables USING btree (tenant_id, store_id);
ALTER TABLE floor_tables ENABLE ROW LEVEL SECURITY;
CREATE POLICY floor_tables_tenant_isolation ON floor_tables USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE floor_tables TO app_tenant;

-- One row per idempotency key of a gateway call, with the answer to repeat.
-- ADR-0198. Kept 24 hours.
CREATE TABLE gateway_calls (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    idempotency_key text NOT NULL,
    gateway_endpoint_id text NOT NULL,
    answer jsonb NOT NULL,
    kept_at_ms bigint NOT NULL,
    CONSTRAINT gateway_calls_pkey PRIMARY KEY (tenant_id, store_id, idempotency_key)
);
CREATE INDEX gateway_calls_by_age ON gateway_calls USING btree (tenant_id, store_id, kept_at_ms);
ALTER TABLE gateway_calls ENABLE ROW LEVEL SECURITY;
CREATE POLICY gateway_calls_tenant_isolation ON gateway_calls USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE gateway_calls TO app_tenant;

-- One row per HTTPS target that a tenant's stores call through the cloud, with sealed secret headers.
-- ADR-0198.
CREATE TABLE gateway_endpoints (
    tenant_id text NOT NULL,
    entity_id text NOT NULL,
    doc jsonb NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT gateway_endpoints_pkey PRIMARY KEY (tenant_id, entity_id)
);
ALTER TABLE gateway_endpoints ENABLE ROW LEVEL SECURITY;
CREATE POLICY gateway_endpoints_tenant_isolation ON gateway_endpoints USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE gateway_endpoints TO app_tenant;

-- One row per role held by an employee at a tenant, country, store-group or store scope; revoked, not
-- deleted.
-- ADR-0294, ADR-0296. No personal data.
CREATE TABLE grants (
    grant_id text NOT NULL,
    tenant_id text NOT NULL,
    principal_kind text NOT NULL,
    principal_id text NOT NULL,
    role_template_id text NOT NULL,
    scope_kind text NOT NULL,
    scope_id text,
    created_by text NOT NULL,
    create_time timestamp with time zone DEFAULT now() NOT NULL,
    revoked_by text,
    revoke_time timestamp with time zone,
    CONSTRAINT grants_principal_kind CHECK ((principal_kind = 'EMPLOYEE'::text)),
    CONSTRAINT grants_revoked_together CHECK (((revoke_time IS NULL) = (revoked_by IS NULL))),
    CONSTRAINT grants_scope_id_unless_tenant CHECK (((scope_kind = 'TENANT'::text) = (scope_id IS NULL))),
    CONSTRAINT grants_scope_kind CHECK ((scope_kind = ANY (ARRAY['TENANT'::text, 'COUNTRY'::text, 'STORE_GROUP'::text, 'STORE'::text]))),
    CONSTRAINT grants_pkey PRIMARY KEY (grant_id)
);
CREATE INDEX grants_active_by_scope ON grants USING btree (tenant_id, scope_kind, scope_id) WHERE (revoke_time IS NULL);
CREATE INDEX grants_by_principal ON grants USING btree (tenant_id, principal_kind, principal_id);
CREATE UNIQUE INDEX grants_one_active ON grants USING btree (tenant_id, principal_kind, principal_id, role_template_id, scope_kind, COALESCE(scope_id, ''::text)) WHERE (revoke_time IS NULL);
ALTER TABLE grants ENABLE ROW LEVEL SECURITY;
CREATE POLICY grants_tenant_isolation ON grants USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE grants TO app_tenant;

-- One row per tenant's connection to a vendor, with its settings and sealed secrets.
-- ADR-0153.
CREATE TABLE integration_connections (
    tenant_id text NOT NULL,
    entity_id text NOT NULL,
    doc jsonb NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT integration_connections_pkey PRIMARY KEY (tenant_id, entity_id)
);
ALTER TABLE integration_connections ENABLE ROW LEVEL SECURITY;
CREATE POLICY integration_connections_tenant_isolation ON integration_connections USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE integration_connections TO app_tenant;

-- One row per test or incoming webhook of an integration connection, with its outcome.
-- ADR-0270. Newest 20 per connection; no personal data.
CREATE TABLE integration_runs (
    tenant_id text NOT NULL,
    connection_id text NOT NULL,
    run_seq bigserial NOT NULL,
    run_time_ms bigint NOT NULL,
    kind text NOT NULL,
    outcome text NOT NULL,
    reason text,
    CONSTRAINT integration_runs_pkey PRIMARY KEY (tenant_id, connection_id, run_seq)
);
ALTER TABLE integration_runs ENABLE ROW LEVEL SECURITY;
CREATE POLICY integration_runs_tenant_isolation ON integration_runs USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE ON TABLE integration_runs TO app_tenant;
GRANT USAGE ON SEQUENCE integration_runs_run_seq_seq TO app_tenant;

-- One row per ingredient, recipe or supplier record of a tenant.
-- ADR-0079.
CREATE TABLE inventory_items (
    tenant_id text NOT NULL,
    kind text NOT NULL,
    entity_id text NOT NULL,
    doc jsonb NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT inventory_items_pkey PRIMARY KEY (tenant_id, kind, entity_id)
);
CREATE INDEX inventory_items_by_kind ON inventory_items USING btree (tenant_id, kind);
ALTER TABLE inventory_items ENABLE ROW LEVEL SECURITY;
CREATE POLICY inventory_items_tenant_isolation ON inventory_items USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE inventory_items TO app_tenant;

-- One row per kitchen station of a store, with backup, lateness limit and ticket language; archived,
-- never deleted.
-- ADR-0072, ADR-0160.
CREATE TABLE kitchen_stations (
    id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    name text NOT NULL,
    backup_station_id text,
    is_default boolean DEFAULT false NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    late_after_seconds integer,
    ticket_language text,
    CONSTRAINT kitchen_stations_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT kitchen_stations_pkey PRIMARY KEY (id)
);
CREATE INDEX kitchen_stations_by_store ON kitchen_stations USING btree (tenant_id, store_id);
ALTER TABLE kitchen_stations ENABLE ROW LEVEL SECURITY;
CREATE POLICY kitchen_stations_tenant_isolation ON kitchen_stations USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE kitchen_stations TO app_tenant;

-- One row per uploaded image, holding its thumbnail and detail renditions; never edited.
-- ADR-0042, ADR-0075.
CREATE TABLE media_assets (
    media_id text NOT NULL,
    tenant_id text NOT NULL,
    content_type text NOT NULL,
    thumbnail bytea NOT NULL,
    detail bytea NOT NULL,
    detail_bytes integer NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT media_assets_detail_bytes CHECK ((detail_bytes >= 0)),
    CONSTRAINT media_assets_pkey PRIMARY KEY (media_id)
);
CREATE INDEX media_assets_by_tenant ON media_assets USING btree (tenant_id, created_at DESC);
CREATE INDEX media_assets_by_tenant_newest ON media_assets USING btree (tenant_id, created_at DESC, media_id DESC);
ALTER TABLE media_assets ENABLE ROW LEVEL SECURITY;
CREATE POLICY media_assets_tenant_isolation ON media_assets USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE ON TABLE media_assets TO app_tenant;

-- One row per order a sales channel offered for a store, with its outcome once the store reports it.
-- expires_at is set as the order is queued and null where the store lets orders wait for ever; handed_at is
-- when a pull first gave it to the store, after which it is never expired here. refusal_due_at is when a
-- refusal its delivery vendor (vendor_id) has yet to be told was recorded. ADR-0348, ADR-0377.
CREATE TABLE order_queue (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    sales_channel text NOT NULL,
    external_reference text NOT NULL,
    queued_id text NOT NULL,
    payload jsonb NOT NULL,
    status text DEFAULT 'pending'::text NOT NULL,
    outcome jsonb,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    expires_at timestamp with time zone,
    handed_at timestamp with time zone,
    vendor_id text,
    refusal_due_at timestamp with time zone,
    CONSTRAINT order_queue_pkey PRIMARY KEY (tenant_id, store_id, sales_channel, external_reference)
);
CREATE INDEX order_queue_by_store_order ON order_queue USING btree (tenant_id, store_id, ((outcome ->> 'order_id'::text))) WHERE (status = 'reported'::text);
CREATE INDEX order_queue_expired ON order_queue USING btree (expires_at) WHERE ((outcome ->> 'status'::text) = 'expired'::text);
CREATE INDEX order_queue_overdue ON order_queue USING btree (expires_at) WHERE ((status = 'pending'::text) AND (handed_at IS NULL));
CREATE INDEX order_queue_refusals_due ON order_queue USING btree (refusal_due_at) WHERE (refusal_due_at IS NOT NULL);
CREATE INDEX order_queue_pending ON order_queue USING btree (tenant_id, store_id, status, created_at);
CREATE UNIQUE INDEX order_queue_tenant_queued ON order_queue USING btree (tenant_id, queued_id);
ALTER TABLE order_queue ENABLE ROW LEVEL SECURITY;
CREATE POLICY order_queue_tenant_isolation ON order_queue USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE order_queue TO app_tenant;

-- One row per store with orders the daily sweep removed while they still waited.
-- ADR-0367. Raises an alert for a day. Counts only.
CREATE TABLE unserved_orders (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    orders bigint NOT NULL,
    last_time timestamp with time zone NOT NULL,
    CONSTRAINT unserved_orders_pkey PRIMARY KEY (tenant_id, store_id)
);
ALTER TABLE unserved_orders ENABLE ROW LEVEL SECURITY;
CREATE POLICY unserved_orders_tenant_isolation ON unserved_orders USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT ON TABLE unserved_orders TO app_tenant;

-- One row per release and target: size and digest of the binary held in the object store; immutable.
-- ADR-0088, ADR-0047.
CREATE TABLE ota_releases (
    release text NOT NULL,
    target text NOT NULL,
    size_bytes bigint NOT NULL,
    sha256 text NOT NULL,
    recorded_at bigint NOT NULL,
    CONSTRAINT ota_releases_pkey PRIMARY KEY (release, target)
);
CREATE INDEX ota_releases_by_recorded_at ON ota_releases USING btree (recorded_at DESC);

-- One row per published, unchanging version of a package.
-- ADR-0189.
CREATE TABLE package_versions (
    tenant_id text NOT NULL,
    package_version_id text NOT NULL,
    package_id text NOT NULL,
    doc jsonb NOT NULL,
    create_time timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT package_versions_pkey PRIMARY KEY (tenant_id, package_version_id)
);
CREATE INDEX package_versions_by_package ON package_versions USING btree (tenant_id, package_id, package_version_id);
ALTER TABLE package_versions ENABLE ROW LEVEL SECURITY;
CREATE POLICY package_versions_tenant_isolation ON package_versions USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT ON TABLE package_versions TO app_tenant;

-- One row per customization package of a tenant.
-- ADR-0189.
CREATE TABLE packages (
    tenant_id text NOT NULL,
    package_id text NOT NULL,
    doc jsonb NOT NULL,
    create_time timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT packages_pkey PRIMARY KEY (tenant_id, package_id)
);
ALTER TABLE packages ENABLE ROW LEVEL SECURITY;
CREATE POLICY packages_tenant_isolation ON packages USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT ON TABLE packages TO app_tenant;

-- One row per store whose people the cloud is to publish again: role grants or the store's status changed.
-- ADR-0158, ADR-0362.
CREATE TABLE people_republishes (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    reason text NOT NULL,
    enqueued_time timestamp with time zone NOT NULL,
    CONSTRAINT people_republishes_pkey PRIMARY KEY (tenant_id, store_id)
);
ALTER TABLE people_republishes ENABLE ROW LEVEL SECURITY;
CREATE POLICY people_republishes_tenant_isolation ON people_republishes USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE people_republishes TO app_tenant;

-- One row per guest QR order: what staff have done with it, for the guest's order status.
-- ADR-0317, ADR-0282. Deleted when unchanged for operational_retention_days. Ids only.
CREATE TABLE qr_order_progress (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    order_id text NOT NULL,
    confirmed_ms bigint,
    refused_reason text,
    sent_ms bigint,
    joined_order_id text,
    joined_ms bigint,
    updated_ms bigint NOT NULL,
    CONSTRAINT qr_order_progress_pkey PRIMARY KEY (tenant_id, store_id, order_id)
);
CREATE INDEX qr_order_progress_joined ON qr_order_progress USING btree (tenant_id, store_id, joined_order_id) WHERE (joined_order_id IS NOT NULL);
CREATE INDEX qr_order_progress_updated ON qr_order_progress USING btree (updated_ms);
ALTER TABLE qr_order_progress ENABLE ROW LEVEL SECURITY;
CREATE POLICY qr_order_progress_tenant_isolation ON qr_order_progress USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE qr_order_progress TO app_tenant;

-- One row per store and item: its newest sold-out or restored mark, for the guest QR menu.
-- ADR-0316. No personal data.
CREATE TABLE qr_sold_out (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    menu_item_id text NOT NULL,
    sold_out boolean NOT NULL,
    chain_seq bigint,
    event_time_ms bigint NOT NULL,
    event_id text NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT qr_sold_out_pkey PRIMARY KEY (tenant_id, store_id, menu_item_id)
);
ALTER TABLE qr_sold_out ENABLE ROW LEVEL SECURITY;
CREATE POLICY qr_sold_out_tenant_isolation ON qr_sold_out USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE qr_sold_out TO app_tenant;

-- One row per store, table and budget: the counters that limit guest QR orders and reads.
-- ADR-0317. No personal data.
CREATE TABLE qr_table_counts (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    table_id text NOT NULL,
    budget text NOT NULL,
    window_ms bigint NOT NULL,
    current_start_ms bigint NOT NULL,
    current_count integer NOT NULL,
    previous_count integer NOT NULL,
    CONSTRAINT qr_table_counts_pkey PRIMARY KEY (tenant_id, store_id, table_id, budget)
);
ALTER TABLE qr_table_counts ENABLE ROW LEVEL SECURITY;
CREATE POLICY qr_table_counts_tenant_isolation ON qr_table_counts USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE qr_table_counts TO app_tenant;

-- One row per reason a void, discount, refund or other correction must cite.
-- ADR-0115.
CREATE TABLE reason_codes (
    tenant_id text NOT NULL,
    entity_id text NOT NULL,
    doc jsonb NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT reason_codes_pkey PRIMARY KEY (tenant_id, entity_id)
);
ALTER TABLE reason_codes ENABLE ROW LEVEL SECURITY;
CREATE POLICY reason_codes_tenant_isolation ON reason_codes USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE reason_codes TO app_tenant;

-- One append-only row per reconciliation of a store's events: how many ids were offered and missing.
-- ADR-0040, ADR-0078.
CREATE TABLE reconcile_runs (
    run_id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    candidates_offered integer NOT NULL,
    missing_found integer NOT NULL,
    events_resent integer NOT NULL,
    ran_at bigint NOT NULL,
    CONSTRAINT reconcile_runs_pkey PRIMARY KEY (run_id)
);
CREATE INDEX reconcile_runs_resent ON reconcile_runs USING btree (ran_at) WHERE (events_resent > 0);
CREATE INDEX reconcile_runs_by_store ON reconcile_runs USING btree (tenant_id, store_id, ran_at DESC);
ALTER TABLE reconcile_runs ENABLE ROW LEVEL SECURITY;
CREATE POLICY reconcile_runs_tenant_isolation ON reconcile_runs USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT ON TABLE reconcile_runs TO app_tenant;

-- One row per release: several configuration writes to many stores, scheduled as one decision.
-- ADR-0125.
CREATE TABLE releases (
    id text NOT NULL,
    tenant_id text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'DRAFT'::text NOT NULL,
    target_group_id text,
    wall_clock_date text,
    wall_clock_time text,
    instant_at timestamp with time zone,
    created_by text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    kind text DEFAULT 'RELEASE'::text NOT NULL,
    target_brand_id text,
    target_store_id text,
    checked_nodes text[],
    target_country_code text,
    CONSTRAINT releases_pkey PRIMARY KEY (tenant_id, id)
);
CREATE INDEX releases_by_tenant ON releases USING btree (tenant_id, created_at DESC);
CREATE INDEX releases_in_flight ON releases USING btree (status) WHERE (status = ANY (ARRAY['SCHEDULED'::text, 'APPLYING'::text]));
-- One job for the pending changes at work in a chain at a time (ADR-0382 decision 5).
CREATE UNIQUE INDEX releases_changes_at_work ON releases USING btree (tenant_id) WHERE ((kind = 'CHANGES'::text) AND (status = ANY (ARRAY['CHECKING'::text, 'APPLYING'::text])));
ALTER TABLE releases ENABLE ROW LEVEL SECURITY;
CREATE POLICY releases_tenant_isolation ON releases USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE releases TO app_tenant;

-- One row per store a check of the pending changes covers, and when that store was checked.
-- ADR-0382.
CREATE TABLE release_stores (
    tenant_id text NOT NULL,
    release_id text NOT NULL,
    store_id text NOT NULL,
    checked_at timestamp with time zone,
    refusal text,
    CONSTRAINT release_stores_pkey PRIMARY KEY (tenant_id, release_id, store_id)
);
ALTER TABLE release_stores ENABLE ROW LEVEL SECURITY;
CREATE POLICY release_stores_tenant_isolation ON release_stores USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE release_stores TO app_tenant;

-- One row per named staff role: permissions granted directly or with approval, and discount ceilings;
-- archived, never deleted.
-- ADR-0070, ADR-0158, ADR-0303.
CREATE TABLE role_templates (
    id text NOT NULL,
    tenant_id text NOT NULL,
    name text NOT NULL,
    permissions jsonb DEFAULT '[]'::jsonb NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    discount_ceiling_minor bigint,
    permissions_with_approval jsonb DEFAULT '[]'::jsonb NOT NULL,
    discount_ceilings jsonb DEFAULT '[]'::jsonb NOT NULL,
    CONSTRAINT role_templates_discount_ceiling_not_negative CHECK (((discount_ceiling_minor IS NULL) OR (discount_ceiling_minor >= 0))),
    CONSTRAINT role_templates_discount_ceilings_list CHECK ((jsonb_typeof(discount_ceilings) = 'array'::text)),
    CONSTRAINT role_templates_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT role_templates_pkey PRIMARY KEY (id)
);
CREATE INDEX role_templates_by_tenant ON role_templates USING btree (tenant_id);
CREATE UNIQUE INDEX role_templates_name_key ON role_templates USING btree (tenant_id, name);
ALTER TABLE role_templates ENABLE ROW LEVEL SECURITY;
CREATE POLICY role_templates_tenant_isolation ON role_templates USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE role_templates TO app_tenant;

-- One row per store and business date: each report's figures for that day.
-- ADR-0305.
CREATE TABLE rollup_days (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    business_date date NOT NULL,
    activity jsonb,
    revenue jsonb,
    cash jsonb,
    vendors jsonb,
    written_position bigint DEFAULT 0 NOT NULL,
    to_check boolean DEFAULT true NOT NULL,
    check_asked boolean DEFAULT false NOT NULL,
    currency_code text GENERATED ALWAYS AS (revenue ->> 'currency_code'::text) STORED,
    bills bigint GENERATED ALWAYS AS ((revenue ->> 'bills'::text)::bigint) STORED,
    net bigint GENERATED ALWAYS AS ((revenue ->> 'net'::text)::bigint) STORED,
    CONSTRAINT rollup_days_pkey PRIMARY KEY (tenant_id, store_id, business_date) INCLUDE (currency_code, bills, net)
);
CREATE INDEX rollup_days_to_check ON rollup_days USING btree (tenant_id, store_id, business_date) WHERE to_check;
ALTER TABLE rollup_days ENABLE ROW LEVEL SECURITY;
CREATE POLICY rollup_days_tenant_isolation ON rollup_days USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT ON TABLE rollup_days TO app_tenant;

-- One row per closed day whose figures are not what the log gives, or could not be checked: the figures that
-- differ, and what a person said of it.
-- ADR-0385.
CREATE TABLE rollup_differences (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    business_date date NOT NULL,
    checkable boolean NOT NULL,
    figures jsonb NOT NULL,
    found_at_ms bigint NOT NULL,
    acknowledged_at_ms bigint,
    acknowledged_reason text,
    CONSTRAINT rollup_differences_pkey PRIMARY KEY (tenant_id, store_id, business_date)
);
ALTER TABLE rollup_differences ENABLE ROW LEVEL SECURITY;
CREATE POLICY rollup_differences_tenant_isolation ON rollup_differences USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT ON TABLE rollup_differences TO app_tenant;

-- One row per store, day and rollup pass: the ids of the events the pass counted, 16 bytes each. id_day is
-- the UTC day inside the id, in days since 1970-01-01. A day's rows are joined into rows of at most 4,096 ids.
-- ADR-0384.
CREATE TABLE rollup_folded (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    id_day integer NOT NULL,
    row_id bigint GENERATED ALWAYS AS IDENTITY,
    event_ids bytea NOT NULL,
    CONSTRAINT rollup_folded_pkey PRIMARY KEY (tenant_id, store_id, id_day, row_id)
);
ALTER TABLE rollup_folded ENABLE ROW LEVEL SECURITY;
CREATE POLICY rollup_folded_tenant_isolation ON rollup_folded USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT ON TABLE rollup_folded TO app_tenant;

-- One row per store: the rollup projector's cursor and the state it carries between events.
-- ADR-0305.
CREATE TABLE rollup_heads (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    cursor_event_id text NOT NULL,
    cursor_position bigint NOT NULL,
    head jsonb NOT NULL,
    update_time timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT rollup_heads_pkey PRIMARY KEY (tenant_id, store_id)
);
ALTER TABLE rollup_heads ENABLE ROW LEVEL SECURITY;
CREATE POLICY rollup_heads_tenant_isolation ON rollup_heads USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT ON TABLE rollup_heads TO app_tenant;

-- One row per settled bill or order that a later event may still correct.
-- ADR-0305. Deleted by the retention sweep.
CREATE TABLE rollup_kept (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    kind text NOT NULL,
    kept_id text NOT NULL,
    business_date date NOT NULL,
    value jsonb NOT NULL,
    update_time timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT rollup_kept_kind_known CHECK ((kind = ANY (ARRAY['BILL'::text, 'ORDER'::text]))),
    CONSTRAINT rollup_kept_pkey PRIMARY KEY (tenant_id, store_id, kind, kept_id)
);
CREATE INDEX rollup_kept_by_business_date ON rollup_kept USING btree (tenant_id, store_id, business_date);
ALTER TABLE rollup_kept ENABLE ROW LEVEL SECURITY;
CREATE POLICY rollup_kept_tenant_isolation ON rollup_kept USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT ON TABLE rollup_kept TO app_tenant;

-- One row per configuration node to publish to a store at a set time, alone or as part of a release.
-- ADR-0077, ADR-0125.
CREATE TABLE scheduled_publishes (
    id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    node_key text NOT NULL,
    node_value jsonb,
    effective_at timestamp with time zone NOT NULL,
    status text DEFAULT 'PENDING'::text NOT NULL,
    created_by text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    applied_version_id text,
    release_id text,
    failure text,
    resolved_timezone text,
    value_digest text,
    field_count integer,
    CONSTRAINT scheduled_publishes_value CHECK (((node_value IS NOT NULL) OR (status <> 'PENDING'::text))),
    CONSTRAINT scheduled_publishes_pkey PRIMARY KEY (tenant_id, id)
);
CREATE INDEX scheduled_publishes_by_release ON scheduled_publishes USING btree (tenant_id, release_id, node_key, store_id) WHERE (release_id IS NOT NULL);
CREATE INDEX scheduled_publishes_by_store ON scheduled_publishes USING btree (tenant_id, store_id);
CREATE INDEX scheduled_publishes_due ON scheduled_publishes USING btree (effective_at) WHERE (status = 'PENDING'::text);
ALTER TABLE scheduled_publishes ENABLE ROW LEVEL SECURITY;
CREATE POLICY scheduled_publishes_tenant_isolation ON scheduled_publishes USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE scheduled_publishes TO app_tenant;

-- One row per setting value at tenant, brand, store-group or store scope.
-- ADR-0160. No personal data.
CREATE TABLE setting_values (
    tenant_id text NOT NULL,
    setting_key text NOT NULL,
    scope text NOT NULL,
    scope_id text NOT NULL,
    doc jsonb NOT NULL,
    update_time timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT setting_values_pkey PRIMARY KEY (tenant_id, setting_key, scope, scope_id)
);
ALTER TABLE setting_values ENABLE ROW LEVEL SECURITY;
CREATE POLICY setting_values_tenant_isolation ON setting_values USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE setting_values TO app_tenant;

-- One row per rule routing a fired item or course to a kitchen station.
-- ADR-0072.
CREATE TABLE station_routing_rules (
    id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    station_id text NOT NULL,
    menu_item_id text,
    course_id text,
    sort integer DEFAULT 0 NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT station_routing_rules_pkey PRIMARY KEY (id)
);
CREATE INDEX station_routing_rules_by_store ON station_routing_rules USING btree (tenant_id, store_id);
ALTER TABLE station_routing_rules ENABLE ROW LEVEL SECURITY;
CREATE POLICY station_routing_rules_tenant_isolation ON station_routing_rules USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE ON TABLE station_routing_rules TO app_tenant;

-- One row per store: the key that seals its archives, stored wrapped.
-- ADR-0124.
CREATE TABLE store_archive_keys (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    wrapped_key text NOT NULL,
    minted_at bigint NOT NULL,
    rotated_at bigint,
    CONSTRAINT store_archive_keys_pkey PRIMARY KEY (tenant_id, store_id)
);
ALTER TABLE store_archive_keys ENABLE ROW LEVEL SECURITY;
CREATE POLICY store_archive_keys_tenant_isolation ON store_archive_keys USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE store_archive_keys TO app_tenant;

-- One row per sealed store database archive held in the object store.
-- ADR-0124. Kept for the archive window; the archives hold personal data.
CREATE TABLE store_archives (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    taken_at bigint NOT NULL,
    object_key text NOT NULL,
    size_bytes bigint NOT NULL,
    sha256 text NOT NULL,
    received_at bigint NOT NULL,
    CONSTRAINT store_archives_pkey PRIMARY KEY (tenant_id, store_id, taken_at)
);
CREATE INDEX store_archives_by_age ON store_archives USING btree (tenant_id, taken_at);
CREATE INDEX store_archives_by_store ON store_archives USING btree (tenant_id, store_id, taken_at DESC);
CREATE INDEX store_archives_by_taken_at ON store_archives USING btree (taken_at);
ALTER TABLE store_archives ENABLE ROW LEVEL SECURITY;
CREATE POLICY store_archives_tenant_isolation ON store_archives USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE store_archives TO app_tenant;

-- One row per store in a store group.
-- ADR-0122.
CREATE TABLE store_group_members (
    tenant_id text NOT NULL,
    group_id text NOT NULL,
    store_id text NOT NULL,
    CONSTRAINT store_group_members_pkey PRIMARY KEY (tenant_id, group_id, store_id)
);
CREATE INDEX store_group_members_by_store ON store_group_members USING btree (tenant_id, store_id);
ALTER TABLE store_group_members ENABLE ROW LEVEL SECURITY;
CREATE POLICY store_group_members_tenant_isolation ON store_group_members USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE store_group_members TO app_tenant;

-- One row per named group of stores that configuration can be published to.
-- ADR-0122.
CREATE TABLE store_groups (
    tenant_id text NOT NULL,
    group_id text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT store_groups_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT store_groups_pkey PRIMARY KEY (tenant_id, group_id)
);
ALTER TABLE store_groups ENABLE ROW LEVEL SECURITY;
CREATE POLICY store_groups_tenant_isolation ON store_groups USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE store_groups TO app_tenant;

-- One row per store: the newest intermediate certificate issued to its server.
-- ADR-0281. Replaced on reissue. No personal data.
CREATE TABLE store_lan_intermediates (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    root_version integer NOT NULL,
    cert_der bytea NOT NULL,
    issued_at_ms bigint NOT NULL,
    not_after_ms bigint NOT NULL,
    CONSTRAINT store_lan_intermediates_pkey PRIMARY KEY (tenant_id, store_id)
);
ALTER TABLE store_lan_intermediates ENABLE ROW LEVEL SECURITY;

-- One row per version of the store-LAN root certificate, with its private key wrapped.
-- ADR-0281, ADR-0217. Kept while any device may trust it. No personal data.
CREATE TABLE store_lan_roots (
    root_version integer NOT NULL,
    cert_der bytea NOT NULL,
    keeper_version integer NOT NULL,
    wrapped_key bytea NOT NULL,
    organisation text NOT NULL,
    created_at_ms bigint NOT NULL,
    not_after_ms bigint NOT NULL,
    CONSTRAINT store_lan_roots_keeper_version_check CHECK ((keeper_version > 0)),
    CONSTRAINT store_lan_roots_root_version_check CHECK ((root_version > 0)),
    CONSTRAINT store_lan_roots_pkey PRIMARY KEY (root_version)
);
ALTER TABLE store_lan_roots ENABLE ROW LEVEL SECURITY;

-- One row per store: the authoritative lease generation, where its edge runs and the state of its last
-- handover.
-- ADR-0108, ADR-0110, ADR-0114.
CREATE TABLE store_lease (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    generation bigint NOT NULL,
    issued_at bigint NOT NULL,
    edge_placement text DEFAULT 'EDGE_PLACEMENT_IN_STORE'::text NOT NULL,
    superseded_generation bigint,
    retired_at bigint,
    retired_by text,
    region_country text,
    region_label text,
    CONSTRAINT store_lease_edge_placement CHECK ((edge_placement = ANY (ARRAY['EDGE_PLACEMENT_IN_STORE'::text, 'EDGE_PLACEMENT_HOSTED_BY_OPERATOR'::text, 'EDGE_PLACEMENT_HOSTED_BY_PLATFORM'::text]))),
    CONSTRAINT store_lease_pkey PRIMARY KEY (tenant_id, store_id)
);

-- One row per store: what it last reported (contact, versions, backlog, lease, print agents, package,
-- configuration delivery, LAN and disk).
-- ADR-0068, ADR-0078, ADR-0108, ADR-0112, ADR-0189, ADR-0195, ADR-0281, ADR-0284.
CREATE TABLE store_liveness (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    last_seen_at bigint NOT NULL,
    config_version_held text,
    last_config_pull_at bigint,
    installed_version text,
    self_test_ok boolean,
    reported_at bigint,
    outbox_depth bigint,
    outbox_reported_at bigint,
    all_sent_until bigint,
    all_sent_event_id text,
    all_sent_position bigint,
    lease_generation bigint,
    lease_reported_at bigint,
    print_agents jsonb,
    print_agents_reported_at bigint,
    package_version_id text,
    package_refused_config_version_id text,
    package_refused_version_id text,
    package_refusal_reason text,
    package_reported_at bigint,
    config_delivery text,
    config_wake_samples integer,
    config_wake_p95_ms bigint,
    config_wake_max_ms bigint,
    config_wake_reported_at bigint,
    device_reads jsonb,
    device_reads_reported_at bigint,
    disk_free_bytes bigint,
    disk_total_bytes bigint,
    disk_reported_at bigint,
    lan_http_devices integer,
    lan_https_devices integer,
    lan_devices_reported_at bigint,
    country_report jsonb,
    country_reported_at bigint,
    CONSTRAINT store_liveness_pkey PRIMARY KEY (tenant_id, store_id)
);
ALTER TABLE store_liveness ENABLE ROW LEVEL SECURITY;
CREATE POLICY store_liveness_tenant_isolation ON store_liveness USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE store_liveness TO app_tenant;

-- One row per store with events in the cloud's log. An append holds it to its commit, so a store's
-- positions become visible in order. It keeps the highest event id, and how many events arrived below it
-- and when the last did.
-- ADR-0349. No personal data.
CREATE TABLE store_log_heads (
    store_id text NOT NULL,
    tenant_id text NOT NULL,
    highest_event_id text,
    late_events bigint DEFAULT 0 NOT NULL,
    last_late_time timestamp with time zone,
    last_position bigint DEFAULT 0 NOT NULL,
    CONSTRAINT store_log_heads_pkey PRIMARY KEY (store_id)
);
ALTER TABLE store_log_heads ENABLE ROW LEVEL SECURITY;
CREATE POLICY store_log_heads_tenant_isolation ON store_log_heads USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE store_log_heads TO app_tenant;

-- One row per store: the reason given for its data resting in a country other than its own.
-- ADR-0114.
CREATE TABLE store_region_acknowledgement (
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    profile_country text NOT NULL,
    region_country text NOT NULL,
    reason text NOT NULL,
    acknowledged_at bigint NOT NULL,
    CONSTRAINT store_region_acknowledgement_pkey PRIMARY KEY (tenant_id, store_id)
);
ALTER TABLE store_region_acknowledgement ENABLE ROW LEVEL SECURITY;
CREATE POLICY store_region_acknowledgement_tenant_isolation ON store_region_acknowledgement USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE store_region_acknowledgement TO app_tenant;

-- One row per store of a tenant, optionally under a brand; archived, never deleted.
-- ADR-0065.
CREATE TABLE stores (
    store_id text NOT NULL,
    tenant_id text NOT NULL,
    brand_id text,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT stores_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT stores_pkey PRIMARY KEY (store_id)
);
CREATE INDEX stores_by_brand ON stores USING btree (brand_id);
CREATE INDEX stores_by_tenant ON stores USING btree (tenant_id);
CREATE INDEX stores_by_tenant_name ON stores USING btree (tenant_id, name, store_id);
CREATE INDEX stores_by_tenant_newest ON stores USING btree (tenant_id, created_at DESC, store_id DESC);
ALTER TABLE stores ENABLE ROW LEVEL SECURITY;
CREATE POLICY stores_tenant_isolation ON stores USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE stores TO app_tenant;

-- One row per person's record, where events carry only its subject id; the retention sweep masks its
-- fields.
-- ADR-0035, ADR-0206, ADR-0215. Holds personal data, masked at expiry.
CREATE TABLE subjects (
    subject_id text NOT NULL,
    tenant_id text NOT NULL,
    collected_at bigint NOT NULL,
    fields jsonb NOT NULL,
    masked_at bigint,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    store_id text,
    retain_until bigint,
    CONSTRAINT subjects_pkey PRIMARY KEY (subject_id)
);
CREATE INDEX subjects_unmasked_by_collected ON subjects USING btree (collected_at) WHERE (masked_at IS NULL);
CREATE INDEX subjects_unmasked_by_retain_until ON subjects USING btree (retain_until) WHERE ((masked_at IS NULL) AND (retain_until IS NOT NULL));
ALTER TABLE subjects ENABLE ROW LEVEL SECURITY;
CREATE POLICY subjects_tenant_isolation ON subjects USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE subjects TO app_tenant;

-- The single super-admin credential: password hash and TOTP secret.
-- ADR-0034.
CREATE TABLE super_admin (
    id boolean DEFAULT true NOT NULL,
    password_phc text NOT NULL,
    totp_secret bytea NOT NULL,
    last_used_totp_step bigint,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT super_admin_single_row CHECK (id),
    CONSTRAINT super_admin_pkey PRIMARY KEY (id)
);

-- One row per cloud background task: when it last ran and how that run went.
-- ADR-0068.
CREATE TABLE task_health (
    task text NOT NULL,
    last_tick_at bigint NOT NULL,
    detail jsonb DEFAULT '{}'::jsonb NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT task_health_pkey PRIMARY KEY (task)
);

-- One row per tenant: how its grants combine at a store.
-- ADR-0294, ADR-0296, ADR-0158.
CREATE TABLE tenant_grant_resolution (
    tenant_id text NOT NULL,
    grant_resolution text NOT NULL,
    updated_by text NOT NULL,
    update_time timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT tenant_grant_resolution_value CHECK ((grant_resolution = ANY (ARRAY['UNION'::text, 'MOST_SPECIFIC'::text]))),
    CONSTRAINT tenant_grant_resolution_pkey PRIMARY KEY (tenant_id)
);
ALTER TABLE tenant_grant_resolution ENABLE ROW LEVEL SECURITY;
CREATE POLICY tenant_grant_resolution_tenant_isolation ON tenant_grant_resolution USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,UPDATE ON TABLE tenant_grant_resolution TO app_tenant;

-- One row per version of a tenant's encryption key, stored wrapped.
-- ADR-0217. Kept while anything is sealed under it. No personal data.
CREATE TABLE tenant_keys (
    tenant_id text NOT NULL,
    key_version integer NOT NULL,
    keeper_version integer NOT NULL,
    wrapped bytea NOT NULL,
    created_at_ms bigint NOT NULL,
    CONSTRAINT tenant_keys_keeper_version_check CHECK ((keeper_version > 0)),
    CONSTRAINT tenant_keys_key_version_check CHECK ((key_version > 0)),
    CONSTRAINT tenant_keys_pkey PRIMARY KEY (tenant_id, key_version)
);
ALTER TABLE tenant_keys ENABLE ROW LEVEL SECURITY;

-- One row per tenant, the root of the organisation registry; archived, never deleted.
-- ADR-0065.
CREATE TABLE tenants (
    tenant_id text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT tenants_status CHECK ((status = ANY (ARRAY['active'::text, 'archived'::text]))),
    CONSTRAINT tenants_pkey PRIMARY KEY (tenant_id)
);

-- One row per tenant: its grid of localized menu and content strings.
-- ADR-0043, ADR-0020.
CREATE TABLE translations (
    tenant_id text NOT NULL,
    grid jsonb NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT translations_pkey PRIMARY KEY (tenant_id)
);
ALTER TABLE translations ENABLE ROW LEVEL SECURITY;
CREATE POLICY translations_tenant_isolation ON translations USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE translations TO app_tenant;

-- One row per voucher code minted for a campaign.
-- ADR-0077.
CREATE TABLE vouchers (
    tenant_id text NOT NULL,
    voucher_id text NOT NULL,
    campaign_id text NOT NULL,
    code text NOT NULL,
    status text DEFAULT 'ACTIVE'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT vouchers_code_unique UNIQUE (tenant_id, code),
    CONSTRAINT vouchers_pkey PRIMARY KEY (tenant_id, voucher_id)
);
CREATE INDEX vouchers_by_campaign ON vouchers USING btree (tenant_id, campaign_id);
CREATE INDEX vouchers_by_campaign_newest ON vouchers USING btree (tenant_id, campaign_id, created_at DESC, voucher_id DESC);
ALTER TABLE vouchers ENABLE ROW LEVEL SECURITY;
CREATE POLICY vouchers_tenant_isolation ON vouchers USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE vouchers TO app_tenant;

-- One row per webhook subscription: target URL, signing secret, event types and delivery cursor.
-- ADR-0032, ADR-0083.
CREATE TABLE webhook_endpoints (
    id text NOT NULL,
    tenant_id text NOT NULL,
    store_id text NOT NULL,
    url text NOT NULL,
    secret text NOT NULL,
    cursor_event_id text,
    cursor_position bigint,
    disabled boolean DEFAULT false NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    event_types text[] DEFAULT '{}'::text[] NOT NULL,
    CONSTRAINT webhook_endpoints_cursor CHECK (((cursor_event_id IS NULL) = (cursor_position IS NULL))),
    CONSTRAINT webhook_endpoints_pkey PRIMARY KEY (id)
);
CREATE INDEX webhook_endpoints_enabled ON webhook_endpoints USING btree (id) WHERE (disabled = false);
CREATE INDEX webhook_endpoints_tenant ON webhook_endpoints USING btree (tenant_id);
ALTER TABLE webhook_endpoints ENABLE ROW LEVEL SECURITY;
CREATE POLICY webhook_endpoints_tenant_isolation ON webhook_endpoints USING ((tenant_id = current_setting('app.tenant_id'::text, true)));
GRANT SELECT,INSERT,DELETE,UPDATE ON TABLE webhook_endpoints TO app_tenant;

-- Creates the monthly partition of events that covers the given date, if it does not exist.
-- ADR-0022.
CREATE FUNCTION create_events_partition(month date) RETURNS void
    LANGUAGE plpgsql
    AS $$
DECLARE
    start_of_month date := date_trunc('month', month)::date;
    next_month     date := (date_trunc('month', month) + interval '1 month')::date;
    partition_name text := format('events_p_%s', to_char(start_of_month, 'YYYY_MM'));
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_class WHERE relname = partition_name) THEN
        EXECUTE format(
            'CREATE TABLE %I PARTITION OF events FOR VALUES FROM (%L) TO (%L)',
            partition_name, start_of_month, next_month
        );
    END IF;
END;
$$;

-- References between tables, once every table stands.
ALTER TABLE admin_invites ADD CONSTRAINT admin_invites_invited_by_fkey FOREIGN KEY (invited_by) REFERENCES admin_users(id);
ALTER TABLE admin_recovery_codes ADD CONSTRAINT admin_recovery_codes_admin_id_fkey FOREIGN KEY (admin_id) REFERENCES admin_users(id) ON DELETE CASCADE;
ALTER TABLE admin_sessions ADD CONSTRAINT admin_sessions_admin_id_fkey FOREIGN KEY (admin_id) REFERENCES admin_users(id) ON DELETE CASCADE;
ALTER TABLE integration_runs ADD CONSTRAINT integration_runs_tenant_id_connection_id_fkey FOREIGN KEY (tenant_id, connection_id) REFERENCES integration_connections(tenant_id, entity_id) ON DELETE CASCADE;
