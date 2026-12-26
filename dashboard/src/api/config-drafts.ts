// A store's saved, unpublished node bodies (ADR-0331): a node's `PUT` with `publish: false` saves
// one after every check its publish runs. These read, preview, discard and publish them. A draft the
// node was published since is refused `409` `CONFIG_DRAFT_STALE` unless the publish accepts it
// (decision 5). Nothing here is personal data: node bodies, an admin id and a time.

import { requestJson, requestVoid } from "./client";
import type { ConfigDraft, NodePreview, PublishedConfig } from "./schemas";

const storeQuery = (tenantId: string, storeId: string) =>
  `tenant_id=${encodeURIComponent(tenantId)}&store_id=${encodeURIComponent(storeId)}`;

/** A store's drafts, each with whether it is stale. */
export const listConfigDrafts = (tenantId: string, storeId: string): Promise<ConfigDraft[]> =>
  requestJson<{ drafts: ConfigDraft[] }>("GET", `/admin/config/drafts?${storeQuery(tenantId, storeId)}`).then(
    (read) => read.drafts,
  );

/** The dry run of publishing the store's draft of `node`; `unchanged` when it has none. */
export const previewDraft = (tenantId: string, storeId: string, node: string): Promise<NodePreview> =>
  requestJson<NodePreview>("POST", "/admin/config/preview", {
    tenant_id: tenantId,
    store_id: storeId,
    node,
    draft: true,
  });

/** Discards the store's draft of `node`. */
export const discardConfigDraft = (tenantId: string, storeId: string, node: string): Promise<void> =>
  requestVoid("DELETE", `/admin/config/drafts?${storeQuery(tenantId, storeId)}&node=${encodeURIComponent(node)}`);

/** Publishes the store's draft of `node` through the node's own checks. */
export const publishConfigDraft = (
  tenantId: string,
  storeId: string,
  node: string,
  acceptStale = false,
): Promise<PublishedConfig> =>
  requestJson<PublishedConfig>("POST", "/admin/config/drafts/publish", {
    tenant_id: tenantId,
    store_id: storeId,
    node,
    accept_stale: acceptStale,
  });
