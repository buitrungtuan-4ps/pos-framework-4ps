// What the console asks a route for, as query or path parameters. These are not wire shapes: the
// OpenAPI document types each parameter as a plain string or number, while the names below say which
// values the server accepts and refuses anything else by name (ADR-0177 decision 6 replaces the
// mirrored *bodies*; a query is built here, not read back).

/** The four levels of the config tree (ADR-0033), in inheritance order: a config write's path. */
export type ConfigLevel = "tenant" | "brand" | "store" | "device";
export const CONFIG_LEVELS: readonly ConfigLevel[] = ["tenant", "brand", "store", "device"];
