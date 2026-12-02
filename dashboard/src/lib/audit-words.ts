// An audit action as a sentence (UX Phase 1, ux-hq #32, ux-global #8).
//
// The audit trail and each screen's history listed what happened by its code —
// `config.integrations.publish`, `floor.table.update` — which an owner reads as noise. A code is
// `<what>.<verb>`, so the console says it as a verb and a noun, "Published integrations" /
// "Đã áp dụng tích hợp", from two short tables. A code whose verb or noun this console has no words
// for keeps its code, so a new action is never hidden, only untranslated; the code stays in the
// entry's details either way.

import { type MessageKey, t } from "../i18n";

const VERBS: Readonly<Record<string, MessageKey>> = {
  create: "audit.verb.create",
  created: "audit.verb.create",
  generate: "audit.verb.create",
  update: "audit.verb.update",
  save: "audit.verb.update",
  delete: "audit.verb.delete",
  remove: "audit.verb.delete",
  publish: "audit.verb.publish",
  set: "audit.verb.set",
  revoke: "audit.verb.revoke",
  import: "audit.verb.import",
  export: "audit.verb.export",
  upload: "audit.verb.upload",
  acknowledge: "audit.verb.acknowledge",
  resolve: "audit.verb.resolve",
  rollback: "audit.verb.rollback",
  cancel: "audit.verb.cancel",
  cancelled: "audit.verb.cancel",
  schedule: "audit.verb.schedule",
  scheduled: "audit.verb.schedule",
  invite: "audit.verb.invite",
};

/** What an action was done to, by the code's leading parts, `config.` dropped. */
const NOUNS: Readonly<Record<string, MessageKey>> = {
  admin: "audit.noun.admin",
  alert: "audit.noun.alert",
  api_key: "audit.noun.api_key",
  assignment: "audit.noun.assignment",
  brand: "audit.noun.brand",
  campaign: "audit.noun.campaign",
  campaigns: "audit.noun.campaign",
  capabilities: "audit.noun.capabilities",
  catalog: "audit.noun.menu",
  config: "audit.noun.config",
  channels: "audit.noun.channels",
  course: "audit.noun.course",
  device: "audit.noun.device",
  devices: "audit.noun.device",
  device_terminal: "audit.noun.terminal",
  display_category: "audit.noun.display_category",
  einvoice: "audit.noun.einvoice",
  einvoice_symbol: "audit.noun.einvoice_symbol",
  employee: "audit.noun.employee",
  fee: "audit.noun.fee",
  floor: "audit.noun.floor",
  "floor.area": "audit.noun.area",
  "floor.table": "audit.noun.table",
  integrations: "audit.noun.integrations",
  "integrations.connection": "audit.noun.integrations",
  inventory: "audit.noun.inventory",
  "inventory.ingredient": "audit.noun.ingredient",
  "inventory.recipe": "audit.noun.recipe",
  "inventory.supplier": "audit.noun.supplier",
  item_category: "audit.noun.item_category",
  "kitchen.routing": "audit.noun.kitchen_routing",
  "kitchen.station": "audit.noun.kitchen_station",
  layout_button: "audit.noun.layout_button",
  locale: "audit.noun.locale",
  media: "audit.noun.media",
  menu: "audit.noun.menu",
  menu_item: "audit.noun.menu_item",
  menu_section: "audit.noun.menu_section",
  modifier_group: "audit.noun.modifier_group",
  "packages.version": "audit.noun.package_version",
  permissions: "audit.noun.permissions",
  placement: "audit.noun.placement",
  qr: "audit.noun.qr",
  reason_codes: "audit.noun.reason_codes",
  role: "audit.noun.role",
  setting: "audit.noun.setting",
  store: "audit.noun.store",
  store_group: "audit.noun.store_group",
  store_profile: "audit.noun.store_profile",
  tax: "audit.noun.tax_rates",
  tax_class: "audit.noun.tax_class",
  tax_rate: "audit.noun.tax_rates",
  tender: "audit.noun.tender",
  translations: "audit.noun.translations",
  vendors: "audit.noun.vendors",
};

/** `action` as a sentence in the console's language, or the code itself where it has no words. */
export function auditSentence(action: string): string {
  const parts = action.split(".");
  const verb = VERBS[parts[parts.length - 1] ?? ""];
  const what = parts.slice(parts[0] === "config" && parts.length > 2 ? 1 : 0, -1).join(".");
  const noun = NOUNS[what];
  return verb !== undefined && noun !== undefined ? t("audit.sentence", { verb: t(verb), what: t(noun) }) : action;
}
