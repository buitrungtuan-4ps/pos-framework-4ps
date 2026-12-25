-- Copyright (c) 2026 Pizza 4P's. All rights reserved.
-- Proprietary and confidential. Internal use only. See LICENSE.

-- A store's published configuration versions move out of its config_trees row into a table of
-- their own (ADR-0306). Until now `config_trees.state` held the four layers and every version ever
-- published, each with its whole effective document, so every store poll parsed the lot and every
-- publish rewrote it. From here the row keeps the layers, K and the head; each version is one row
-- here, written once by the publish that made it and deleted when the store's
-- `config_history.versions_kept` setting no longer keeps it.
--
-- `seq` is the version's place in the tree's publish order, from 1. `version_id` is the
-- ConfigVersionId, unique per tree, which is what a store and the console name. `nodes` is the list
-- of top-level node keys the version wrote (`PublishedVersion.nodes`): an empty list means the
-- version said nothing about any node, not that it wrote none.
CREATE TABLE IF NOT EXISTS config_tree_versions (
    tenant_id  text   NOT NULL,
    store_id   text   NOT NULL,
    seq        bigint NOT NULL,
    version_id text   NOT NULL,
    effective  jsonb  NOT NULL,
    nodes      jsonb  NOT NULL DEFAULT '[]'::jsonb,
    PRIMARY KEY (tenant_id, store_id, seq),
    UNIQUE (tenant_id, store_id, version_id)
);

-- Keyed and RLS-isolated by tenant, exactly as config_trees (0004).
ALTER TABLE config_tree_versions ENABLE ROW LEVEL SECURITY;
DROP POLICY IF EXISTS config_tree_versions_tenant_isolation ON config_tree_versions;
CREATE POLICY config_tree_versions_tenant_isolation ON config_tree_versions
    USING (tenant_id = current_setting('app.tenant_id', true));
GRANT SELECT, INSERT, DELETE ON config_tree_versions TO app_tenant;

-- The head: the current version's id (null before the first publish), how many versions the tree
-- has published, and each node with the newest version that named it.
ALTER TABLE config_trees ADD COLUMN IF NOT EXISTS head_version_id text;
ALTER TABLE config_trees ADD COLUMN IF NOT EXISTS head_seq bigint NOT NULL DEFAULT 0;
ALTER TABLE config_trees ADD COLUMN IF NOT EXISTS node_versions jsonb NOT NULL DEFAULT '{}'::jsonb;

-- Every version every row holds, copied in publish order. Nothing is removed from a row below
-- before it is here, in this same transaction: the runner sends the file as one batch, which
-- PostgreSQL runs as one transaction. It runs on every boot (ADR-0017), and after the first it
-- finds no row with a history left and changes nothing; the cloud no longer writes one.
INSERT INTO config_tree_versions (tenant_id, store_id, seq, version_id, effective, nodes)
SELECT tree.tenant_id,
       tree.store_id,
       entry.seq,
       entry.version ->> 'id',
       COALESCE(entry.version -> 'effective', 'null'::jsonb),
       CASE jsonb_typeof(entry.version -> 'nodes')
            WHEN 'array' THEN entry.version -> 'nodes'
            ELSE '[]'::jsonb
       END
  FROM config_trees AS tree
 CROSS JOIN LATERAL jsonb_array_elements(tree.state -> 'history')
       WITH ORDINALITY AS entry(version, seq)
 WHERE jsonb_typeof(tree.state -> 'history') = 'array'
ON CONFLICT DO NOTHING;

-- The head of each row the copy above read, and the row without its history.
UPDATE config_trees AS tree
   SET head_seq = jsonb_array_length(tree.state -> 'history'),
       head_version_id = tree.state -> 'history' -> -1 ->> 'id',
       node_versions = COALESCE((
           SELECT jsonb_object_agg(dated.node, dated.version_id)
             FROM (
                   SELECT DISTINCT ON (named.node) named.node, named.version_id
                     FROM (
                           SELECT node.value AS node, entry.version ->> 'id' AS version_id,
                                  entry.seq
                             FROM jsonb_array_elements(tree.state -> 'history')
                                  WITH ORDINALITY AS entry(version, seq)
                            CROSS JOIN LATERAL jsonb_array_elements_text(
                                  CASE jsonb_typeof(entry.version -> 'nodes')
                                       WHEN 'array' THEN entry.version -> 'nodes'
                                       ELSE '[]'::jsonb
                                  END) AS node(value)
                     ) AS named
                    ORDER BY named.node, named.seq DESC
             ) AS dated
       ), '{}'::jsonb),
       state = tree.state - 'history'
 WHERE jsonb_typeof(tree.state -> 'history') = 'array'
   AND jsonb_array_length(tree.state -> 'history') > 0;

-- A row whose history was an empty list keeps its head as it is and loses the empty key.
UPDATE config_trees AS tree
   SET state = tree.state - 'history'
 WHERE tree.state ? 'history';
