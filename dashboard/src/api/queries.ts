// What the console asks a route for, as query or path parameters. These are not wire shapes: the
// OpenAPI document types each parameter as a plain string or number, while the names below say which
// values the server accepts and refuses anything else by name (ADR-0177 decision 6 replaces the
// mirrored *bodies*; a query is built here, not read back).

/** The four levels of the config tree (ADR-0033), in inheritance order: a config write's path. */
export type ConfigLevel = "tenant" | "brand" | "store" | "device";
export const CONFIG_LEVELS: readonly ConfigLevel[] = ["tenant", "brand", "store", "device"];

/**
 * How `GET /admin/catalog/items` orders a page. The server refuses anything else by name.
 *
 * `newest` is the order the unpaged read has always used and the default here too, so a screen that
 * does not sort keeps what it had.
 */
export type ItemSort = "newest" | "name" | "status";

/** What a page of the item master should contain and how it should be ordered (ADR-0098 B3-3). */
export interface ItemListFilter {
  /** Case-insensitive substring the name or any per-locale name must contain. */
  readonly q?: string;
  readonly sort?: ItemSort;
  readonly order?: "asc" | "desc";
}
