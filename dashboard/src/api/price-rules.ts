// A menu's channel price rules (ADR-0292): one channel's prices follow a base channel's, plus an
// amount or a percentage, rounded to a step; a rule may instead price a delivery app's own price
// list under the channel (ADR-0300). Typed from the generated OpenAPI schema (ADR-0177).

import { requestJson, requestVoid } from "./client";
import type { components } from "./generated/admin";

/** One channel's rule on one menu. */
export type MenuPriceRule = components["schemas"]["MenuPriceRule"];

/** What a `PUT` writes for one channel: the fields its mode takes, and nothing else. */
export type PriceRuleBody = {
  /** The price list it prices under the channel (ADR-0300); absent for the channel's own prices. */
  price_list_code?: string;
  base_sales_channel: string;
  adjust_mode: string;
  amount?: number;
  bps?: number;
  rounding_step: number;
};

/** `GET …/price-rules`: the menu's own rules, by channel. */
export const listPriceRules = (tenantId: string, menuId: string) =>
  requestJson<MenuPriceRule[]>(
    "GET",
    `/admin/catalog/menus/${encodeURIComponent(menuId)}/price-rules?tenant_id=${encodeURIComponent(tenantId)}`,
  );

/** `PUT …/price-rules/{channel}`: sets the channel's rule, replacing any it had. */
export const putPriceRule = (tenantId: string, menuId: string, channel: string, body: PriceRuleBody) =>
  requestJson<MenuPriceRule>("PUT", `/admin/catalog/menus/${encodeURIComponent(menuId)}/price-rules/${encodeURIComponent(channel)}`, {
    tenant_id: tenantId,
    ...body,
  });

/**
 * `DELETE …/price-rules/{channel}`: the channel sells only what is typed for it again, or, with
 * `priceList`, that list sells at the channel's prices (ADR-0300).
 */
export const deletePriceRule = (tenantId: string, menuId: string, channel: string, priceList?: string) =>
  requestVoid(
    "DELETE",
    `/admin/catalog/menus/${encodeURIComponent(menuId)}/price-rules/${encodeURIComponent(channel)}?tenant_id=${encodeURIComponent(tenantId)}${
      priceList === undefined || priceList === "" ? "" : `&price_list_code=${encodeURIComponent(priceList)}`
    }`,
  );
