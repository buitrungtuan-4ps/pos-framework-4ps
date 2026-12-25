// What the console passes to a route call that is not a wire body: query and path parameters, and
// the choices a call turns into one. The OpenAPI document types each parameter as a plain string or
// number, while the names below say which values the server accepts and refuses anything else by
// name (ADR-0177 decision 6 replaces the mirrored *bodies*; a query is built here, not read back).

/** What a caller asks of a page: how many rows, from where (ADR-0098). */
export interface PageRequest {
  readonly limit: number;
  readonly offset?: number;
}

/**
 * Which end of the trail a page of `GET /admin/audit` starts from. The server refuses anything else
 * by name.
 *
 * Named for the trail, not `asc`/`desc` like the item read: there the direction is relative to a
 * named `sort` field, and this route has none — so "ascending" would mean something different on
 * each route while spelling the same. `newest` is what the read has always returned and the default
 * here too, so a caller that does not ask keeps what it had.
 *
 * Only the *paged* read takes it. On the windowed read `limit` already means "the most recent this
 * many", so an order there would have two readings; the server refuses it rather than guessing.
 */
export type TrailOrder = "newest" | "oldest";

/**
 * The filters `GET /admin/audit` accepts. Every field is optional; an absent field does not filter.
 * `tenantId` absent is the fleet-wide read (every tenant, including tenant-global entries).
 */
export interface AuditFilter {
  readonly tenantId?: string;
  readonly entityType?: string;
  readonly entityId?: string;
  readonly action?: string;
  readonly actorAdminId?: string;
  /**
   * The most recent this many entries — a *window*, not a page size (ADR-0069).
   *
   * The server defaults it to 200 and clamps it at 500. `listAuditPage` reuses the same field as
   * the page size, which is why the paged form on this route is asked for by naming an offset:
   * `?limit=` was already spoken for here before paging existed (ADR-0098).
   */
  readonly limit?: number;
}

/**
 * Where a new assignment grants its role, as the People screen's "Where" chooses it. The client turns
 * it into the document's `AssignmentScope` fields.
 */
export type AssignmentTarget =
  | { readonly kind: "store"; readonly storeId: string }
  | { readonly kind: "group"; readonly groupId: string }
  | { readonly kind: "tenant" };
