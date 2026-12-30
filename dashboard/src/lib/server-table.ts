// A table whose rows the server pages, searches and sorts (ADR-0098): the read, and the props that
// make the kit's DataTable ask for the next one.
//
// A chain of a thousand stores is read twelve rows at a time, whatever the table shows of them. The
// search waits for a pause in typing, and a page that the set has shrunk away from steps back to the
// last one there is, so an archive on the last page does not leave an empty table over a count.

import { onCleanup } from "solid-js";

import type { ListFilter, PageRequest } from "../api/queries";
import type { Page } from "../api/schemas";
import { type AdminResource, createAdminResource, type ResourceOptions } from "./resource";

/** How many rows these tables show at a time. */
const ROWS = 12;

/** How long after the last keystroke the search is asked for. */
const SEARCH_PAUSE_MS = 250;

export type ServerTable<T> = {
  /** The page on screen: its state, its refusal and `refetch`, which a write calls. */
  readonly resource: AdminResource<Page<T>>;
  /** Reads the page starting at `offset`: DataTable's `onPage`. */
  readonly onPage: (offset: number) => void;
  /** What else DataTable needs to sort and search through the server. */
  readonly asks: {
    readonly pageSize: number;
    readonly onSort: (field: string, descending: boolean) => void;
    readonly onQuery: (text: string) => void;
  };
};

/** The table over `read`, for the tenant in context. */
export function createServerTable<T>(
  read: (tenant: string, page: PageRequest, filter: ListFilter) => Promise<Page<T>>,
  options: Omit<ResourceOptions, "scope"> = {},
): ServerTable<T> {
  // A page, a search and an order describe one tenant's rows, so another tenant starts afresh.
  let describing = "";
  let offset = 0;
  let filter: ListFilter = {};
  let typing: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(typing));

  const resource = createAdminResource(
    async (tenant) => {
      if (tenant !== describing) {
        clearTimeout(typing);
        describing = tenant;
        offset = 0;
        filter = {};
      }
      const page = await read(tenant, { limit: ROWS, offset }, filter);
      if (page.items.length > 0 || page.total === 0) {
        return page;
      }
      offset = Math.floor((page.total - 1) / ROWS) * ROWS;
      return read(tenant, { limit: ROWS, offset }, filter);
    },
    { ...options, scope: "tenant" },
  );

  return {
    resource,
    onPage: (next) => {
      offset = next;
      void resource.refetch();
    },
    asks: {
      pageSize: ROWS,
      onSort: (sort, descending) => {
        offset = 0;
        filter = { ...filter, sort, order: descending ? "desc" : "asc" };
        void resource.refetch();
      },
      onQuery: (text) => {
        clearTimeout(typing);
        typing = setTimeout(() => {
          offset = 0;
          filter = { ...filter, q: text.trim() || undefined };
          void resource.refetch();
        }, SEARCH_PAUSE_MS);
      },
    },
  };
}
