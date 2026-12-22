-- An API key names its partner and may name the networks it is used from (ADR-0287 decision 2).
--
-- `label` is the organisation or system the key is for, never a person; NULL on a key issued
-- before labels existed. `allowed_networks` holds CIDR blocks in their canonical `address/prefix`
-- spelling, written by the cloud after parsing; empty means any address, which is what every
-- existing key keeps. Plain text rather than `cidr[]`: the cloud parses and compares them itself,
-- and the column is only ever read back whole with its key.
ALTER TABLE api_keys ADD COLUMN IF NOT EXISTS label text;
ALTER TABLE api_keys ADD COLUMN IF NOT EXISTS allowed_networks text[] NOT NULL DEFAULT '{}';
