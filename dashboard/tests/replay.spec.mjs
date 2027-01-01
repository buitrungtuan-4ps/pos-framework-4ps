// The browser half of the console's step gate: walk each declared flow in a real browser, against a
// real cloud.
//
// [ADR-0109](../../docs/adr/0109-counting-the-taps-an-operator-makes.md) decided **replay, not
// search**: this does not look for the cheapest path through the console. It clicks exactly the
// steps `scripts/step-tasks.mjs` names, in order, and asserts the flow reaches its stated outcome.
//
// That shape is what catches the hole the static gate cannot see. Insert a required picker into the
// cohort publish and the declared clicks no longer end in a report — the last lands on a
// screen that refuses — so this goes red **with the declaration untouched**.
//
// # The rules it follows
//
// * **A step's element is `[data-step="<action>"]`, first match.** The static gate has already
//   proved that element calls the action it names, so "first" is a rule rather than a discovery.
// * **A picker is one step.** The budget counts choosing in a combobox as a single click, so the
//   harness presses the trigger and takes the first option rather than counting two. Picking by
//   position keeps the harness from encoding a second opinion about what the operator would choose.
// * **A field is typed into, not clicked.** `setChannelAmount` sits on a money input; the operator's
//   act there is entering a number, so the harness fills it.
// * **A nav or link step is `[data-nav="<screen>"]`.** The sidebar entry and the one in-app link a
//   flow follows carry the same attribute, so both kinds of step click the same way.
// * **It opens nothing that is not declared** ([ADR-0378](../../docs/adr/0378-the-console-click-gate-counts-menu-headings-and-row-menus.md)).
//   A flow starts on the store overview with the menu as a first visit finds it: one group open, the
//   rest closed. A menu heading and a row's action menu are clicks a person makes, so they are declared
//   steps, and a step that a closed heading hides fails here.
// * **A precondition is not a click.** Signing in, choosing the working context, and typing a name
//   into the wizard's first field are how the harness reaches the starting line — the budget counts
//   clicks from the screen with the flow already available. They live in `PRECONDITIONS`, not in the
//   declaration.
// * **A skipped flow says why, and the set is checked.** The last test asserts the skipped set is
//   exactly the declared one, so coverage cannot shrink one quiet flow at a time.

import { expect, test } from "@playwright/test";

import { TASKS } from "../scripts/step-tasks.mjs";
import { faultsOfTheConsole } from "./axe.mjs";
import { seedFixtures, startCloud, stopCloud, totp } from "./cloud.mjs";

/** The cloud, the signed-in browser state and the fixtures every test shares. */
let cloud;
let fixtures;
let session;

test.beforeAll(async ({ browser }) => {
  cloud = await startCloud();

  // The run's one sign-in, through the login screen, because a TOTP code is spent when it is
  // accepted (ADR-0034) — a second sign-in inside the same thirty seconds is refused, and rightly.
  // The session it produces is what every test reuses and what writes the fixtures.
  // The console is opened over https (`consoleURL`), whose certificate is the run's own.
  const context = await browser.newContext({ ignoreHTTPSErrors: true });
  const page = await context.newPage();
  await page.goto(`${cloud.consoleURL}/login`);
  await page.locator('input[autocomplete="current-password"]').fill(cloud.password);
  await page.locator('input[autocomplete="one-time-code"]').fill(totp(cloud.secret));
  await page.getByRole("button", { name: /sign in/i }).click();
  // Attached, not visible: the sidebar is an accordion and most entries start inside a closed
  // group. What this asserts is that the shell rendered at all, which is what a refused sign-in
  // would not produce.
  await expect(
    page.locator('[data-nav="stores"]'),
    "the console never came up after signing in — the login screen refused, or the shell did not render",
  ).toBeAttached();

  session = await context.storageState();
  const [cookie] = await context.cookies();
  cloud.useSession(`${cookie.name}=${cookie.value}`);
  await context.close();

  fixtures = await seedFixtures(cloud);
});

test.afterAll(async () => {
  await stopCloud();
});

/** A browser already signed in, opened on the seeded working context (ADR-0120 carries it in the URL). */
async function openConsole(browser) {
  const context = await browser.newContext({ storageState: session, ignoreHTTPSErrors: true });
  const page = await context.newPage();
  await page.goto(
    `${cloud.consoleURL}/t/${fixtures.tenant.tenant_id}?store=${fixtures.store.store_id}`,
  );
  await expect(page.locator('[data-nav="stores"]')).toBeAttached();
  return { context, page };
}

/**
 * Opens the sidebar group holding `screen`, when that group is closed.
 *
 * For the tests below that check a screen and count nothing. A declared flow never comes through here:
 * `walk` clicks only its declared steps.
 */
async function openNavGroupFor(page, screen) {
  const entry = page.locator(`[data-nav="${screen}"]`).first();
  // Decide only once the entry exists. A role-gated entry (owner and admin only, such as Packages)
  // is drawn when `whoami` answers; deciding before that read "not under Kỹ thuật" and then waited
  // for a group toggle inside the still-closed Kỹ thuật section, which never became visible.
  await entry.waitFor({ state: "attached" });
  if (await entry.isVisible()) {
    return;
  }
  // An engineer's screen sits in a group under the collapsed "Kỹ thuật" heading, opened first.
  const technical = page.locator('[data-nav-section="technical"]');
  if ((await technical.locator(`[data-nav="${screen}"]`).count()) > 0) {
    const heading = technical.locator("> button[aria-expanded]");
    if ((await heading.getAttribute("aria-expanded")) === "false") {
      await heading.click();
    }
    if (await entry.isVisible()) {
      return;
    }
  }
  // The nearest ancestor that holds a list: the shell wraps each group as a container with the
  // toggle and the `<ul>` of entries side by side, so this is the group whatever element it is.
  const group = entry.locator("xpath=ancestor::*[ul][1]");
  await group.locator("button[aria-expanded]").first().click();
  await expect(entry).toBeVisible();
}

/** Clicks the heading or the row's menu a step opens; `false` when the step is another kind. */
async function pressOpener(page, step, description) {
  let target;
  if (step.heading !== undefined) {
    target = page.locator(`[data-nav-section="${step.heading}"] > button[aria-expanded]`);
  } else if (step.group !== undefined) {
    target = page.locator(`button[aria-controls="nav-group-${step.group}"]`);
  } else if (step.rowMenu !== undefined) {
    // The first row's menu, not the screen's: a list screen also carries menus on its panels.
    target = page.locator("tbody button[data-row-actions]").first();
  } else {
    return false;
  }
  await expect(target, `${description} opens a heading or a menu that is not on the screen`).toBeVisible();
  await expect(target, `${description} opens what is already open — the declaration counts a click nobody needs`).toHaveAttribute("aria-expanded", "false");
  await target.click();
  return true;
}

/** Clicks the sidebar entry or the in-app link to `screen`, which must be in view. */
async function pressEntry(page, screen, description) {
  const entry = page.locator(`[data-nav="${screen}"]`).first();
  await expect(
    entry,
    `${description} clicks the entry for \`${screen}\`, and it is not in view — a menu heading nobody declared hides it, or it moved`,
  ).toBeVisible();
  await entry.click();
}

/** How long a picker has to fill, and to close, before the harness goes on. */
const SETTLE_MS = 3_000;

/** Clicks the step's element, in the way that element is operated. */
async function press(page, action, description, value) {
  // `value` names which of several controls sharing an action (the catalog tabs); without one the
  // first match is the rule, because the controls are interchangeable.
  const selector =
    value === undefined ? `[data-step="${action}"]` : `[data-step="${action}"][data-step-value="${value}"]`;
  const target = page.locator(selector).first();
  await expect(
    target,
    `${description} clicks \`${action}\`${value === undefined ? "" : ` (${value})`}, and nothing on screen offers it — a menu hides it, the flow grew a step, or the declaration is stale`,
  ).toBeVisible();
  const tag = await target.evaluate((node) => node.tagName.toLowerCase());
  if (tag === "input") {
    // A money field: the act is entering an amount, and 150 000 is simply a different price from
    // the seeded one, so the save has something to write.
    await target.fill("150000");
    return;
  }
  if (tag === "select") {
    // A native picker: opening it and choosing are the one step. The first real choice, once loaded.
    const choice = target.locator('option:not([value=""])').first();
    await choice.waitFor({ state: "attached" });
    await target.selectOption(await choice.getAttribute("value"));
    return;
  }
  // Asked *before* the click, for two reasons. It is what the control says about itself, rather
  // than a guess from what appeared afterwards — and a locator read is not free: `getAttribute`
  // waits for its element, so asking after a click that navigated or re-rendered would block on an
  // element that no longer exists until the whole test times out.
  const opensAPicker = (await target.getAttribute("aria-haspopup")) === "listbox";
  await target.click();
  // A combobox trigger opens a listbox instead of doing the thing; choosing is the same step.
  //
  // Gated on the trigger's own `aria-haspopup` rather than on what appeared, because what appears
  // is a race.
  // `ComboboxField` paints its popup the instant it is clicked and fills it when the options land:
  // until then `shown()` is empty and the popup renders `emptyLabel` — a bare `<p>`, with no
  // `[role="listbox"]` anywhere in it. A count taken at that moment is zero on any runner slower
  // than the one this was written on, the helper concludes the control was not a combobox, and the
  // popup is left open over whatever the next step means to click.
  //
  // That is the failure this gate has been producing: the click after it retries against
  // `<p>Nothing matches that search</p>`, then against `<li role="option">Airport branches</li>`
  // once the data arrives, for the whole two-minute timeout, and the run blames a control that was
  // never broken.
  if (opensAPicker) {
    const options = page.locator('[role="listbox"] [role="option"]');
    // Wait for the rows rather than counting them. A combobox with nothing to offer is a real
    // state — a cohort with no shops in it — so this is best-effort and the branch below handles
    // the empty case rather than failing here, where the message would be about a timeout.
    await options
      .first()
      .waitFor({ state: "visible", timeout: SETTLE_MS })
      .catch(() => {});
    if ((await options.count()) === 0) {
      // Nothing to choose, and a popup that must not be left covering the next control. Escape is
      // what an operator would press, and `ComboboxField` handles it — but only from the search
      // box, which is focused on open, so this is the same path a person takes.
      await page.keyboard.press("Escape");
      await page
        .locator('[role="combobox"]')
        .waitFor({ state: "hidden", timeout: SETTLE_MS })
        .catch(() => {});
      return;
    }
    await options.first().click();
    // And then wait for it to close, which is the half this was missing.
    //
    // The listbox is painted over the rest of the form, so while it is still on screen it
    // intercepts pointer events for whatever sits under it — including the next step's button.
    // Playwright does not fail that click; it retries it, for the full two-minute test timeout,
    // and the run ends with `<li role="option">Airport branches</li> ... intercepts pointer
    // events` repeated 230 times. It reads as the *next* control being broken, which is the
    // wrong place to look entirely.
    //
    // Whether it bites depends on how quickly the runner repaints, so it failed in CI and not
    // on a developer's machine — the shape every intermittent failure in this harness has had.
    await page
      .locator('[role="listbox"]')
      .waitFor({ state: "hidden", timeout: SETTLE_MS })
      .catch(() => {
        // A listbox that stays open is a real fault, but not this helper's to diagnose: the
        // step that follows will fail on its own terms, and with a better message than a
        // timeout here.
      });
  }
}

/**
 * What a flow needs typed between its clicks, keyed by task and by the step it follows.
 *
 * Typing is not clicking, and the budget counts clicks: the wizard needs a name before it can
 * create a store, exactly as the till's shift flow needs a float in the box before Open. Kept here
 * rather than in the declaration for that reason — it is how the harness reaches the next click,
 * not part of the map.
 */
const AFTER_STEP = {
  "Publish a new package's first version from the designer": async (page, index) => {
    if (index === 3) {
      // The new-package dialog's one field is the package's name.
      await page.locator('[data-step="setPackageName"]').fill("Designer replay");
    } else if (index === 4) {
      // A new package opens a blank draft, whose version needs a name before it publishes.
      await page.locator('[data-step="setVersionLabel"]').fill("First");
    }
  },
  "Publish one menu to a whole cohort of shops": async (page, index) => {
    if (index === 2) {
      // The new release's first field is its name.
      await page.getByRole("textbox", { name: /^(Tên|Name)\b/ }).first().fill("Thực đơn mới (replay)");
    } else if (index === 5) {
      // The menu step took the picker's first row, and which menu that is depends on what other
      // tests have created: the quote replay's own menu carries option links that this store's
      // release cannot take, and the publish gate (#1628) rightly refuses it. The flow publishes
      // the seeded menu, so choose that one by name; the tap count is the same.
      await page.locator('[data-step="setMenuId"]').first().click();
      await page.locator('[role="listbox"] [role="option"]', { hasText: fixtures.menu.name }).first().click();
      await page.locator('[role="listbox"]').waitFor({ state: "hidden" });
    }
  },
  "Provision a new store and get its installer": async (page, index) => {
    if (index === 2) {
      // Step 3 followed the link into the wizard; its first field is the shop's name.
      await page.locator('input[type="text"]').first().fill("Xuân Thuỷ");
    }
  },
};

/**
 * What a flow needs in place before its first click, keyed by task.
 *
 * A precondition, not a click (see the top of this file). The fee flow's sample bill is made from
 * the store's published menu, and the seed cannot publish one: `PublishBar` marks a menu published
 * once any publish has landed, so a menu published at seed time would hand the price flow its
 * outcome before its own publish ran. The menu is published here instead, as an operator would have
 * published it before writing a fee — and `walk` runs this, so every test that walks the flow has it.
 */
/** Writes the tenant's package pin, setting by setting, as the Packages screen does. */
async function pinPackage(fields) {
  for (const [field, value] of Object.entries(fields)) {
    await cloud.call("PUT", "/admin/settings", {
      tenant_id: fixtures.tenant.tenant_id,
      setting_key: `package.${field}`,
      scope: "SETTING_SCOPE_TENANT",
      scope_id: fixtures.tenant.tenant_id,
      value,
    });
  }
}

/** Leaves the seeded menu's channels with typed prices only. */
async function clearPriceRules() {
  const path = `/admin/catalog/menus/${fixtures.menu.menu_id}/price-rules`;
  const rules = await cloud.call("GET", `${path}?tenant_id=${fixtures.tenant.tenant_id}`);
  for (const rule of rules) {
    await cloud.call("DELETE", `${path}/${rule.sales_channel}?tenant_id=${fixtures.tenant.tenant_id}`);
  }
}

/** Writes a role that grants nothing, as the role editor would. */
async function addRole(name) {
  await cloud.call("POST", "/admin/roles", {
    tenant_id: fixtures.tenant.tenant_id,
    name,
    permissions: [],
    permissions_with_approval: [],
    discount_ceiling_minor: null,
  });
}

/** The seeded package versions' ids, oldest first. */
const versionIds = () => fixtures.versions.map((version) => version.content.package_version_id);

/** The seeded option group's id and the item it is on, once its precondition has made them. */
let sizeGroupId = null;
let calzone = null;

/** Waits until `path` lists something: the cloud reads a store's events every half minute. */
async function untilListed(path) {
  await expect.poll(async () => (await cloud.call("GET", path)).length, { timeout: 75_000 }).toBeGreaterThan(0);
}

const PRECONDITIONS = {
  // A setting saved and not applied, one no other test reads. The take-away rule an earlier flow
  // wrote goes first: the seeded store has no tax rate for take-away, so its menu would be refused.
  "Apply everything that is pending": async () => {
    await clearPriceRules();
    await cloud.call("PUT", "/admin/settings", {
      tenant_id: fixtures.tenant.tenant_id,
      setting_key: "qr.status_shows_reason",
      scope: "SETTING_SCOPE_STORE",
      scope_id: fixtures.store.store_id,
      value: true,
      publish: false,
    });
  },
  // The invoice and the request the seeded store sent (`seedFixtures`) have been read from its log.
  "Correct an issued e-invoice": () => untilListed(`/admin/einvoices?tenant_id=${fixtures.tenant.tenant_id}`),
  "Approve a store's correction request": () =>
    untilListed(`/admin/einvoices/correction-requests?tenant_id=${fixtures.tenant.tenant_id}&status=PENDING`),
  // A role to give, and to archive.
  "Add a person, give them a role and publish it to the store": () => addRole("Replay cashier"),
  "Archive a role": () => addRole("Replay seasonal cashier"),
  // A Size group whose one option is priced as its item, attached to a calzone (ADR-0291):
  // the flow gives that option a price of its own.
  "Give an option a price of its own and save its group": async () => {
    // Once per run: the flow and the read-back test both walk it, and the second edits the same group.
    if (sizeGroupId !== null) {
      return;
    }
    const tenant_id = fixtures.tenant.tenant_id;
    const large = await cloud.call("POST", "/admin/catalog/items", {
      tenant_id,
      name: "Large",
      name_translations: {},
      tax_class_id: fixtures.item.tax_class_id,
      item_category_id: null,
      item_subcategory_id: null,
      image_ref: null,
    });
    // Neither item is on a menu, so the shared menu stays free of option links: a menu with them is
    // refused to the seeded store, which reports no release (ADR-0291 decision 12), and the
    // flows after this one publish it.
    calzone = await cloud.call("POST", "/admin/catalog/items", {
      tenant_id,
      name: "Calzone",
      name_translations: {},
      tax_class_id: fixtures.item.tax_class_id,
      item_category_id: null,
      item_subcategory_id: null,
      image_ref: null,
    });
    const group = await cloud.call("POST", "/admin/catalog/modifier-groups", {
      tenant_id,
      name: "Size",
      min_select: 1,
      max_select: 1,
      member_item_ids: [large.menu_item_id],
      attached_item_ids: [calzone.menu_item_id],
    });
    sizeGroupId = group.modifier_group_id;
  },
  // The menu's channels start with typed prices only, whichever walk of this flow ran before, so
  // the rule the flow adds is take-away's (the first free channel after dine-in).
  "Make a channel's prices follow dine-in plus an amount": () => clearPriceRules(),
  // A partner's key to rotate (ADR-0287).
  "Rotate a partner's API key": async () => {
    await cloud.call("POST", "/admin/api-keys", {
      tenant_id: fixtures.tenant.tenant_id,
      scopes: ["place_orders"],
      label: "Fake Partner",
      allowed_networks: ["203.0.113.0/24"],
    });
  },
  // Every store already runs the newer version, so there is an earlier one to roll back to.
  "Roll every store back to an earlier package version": async () => {
    await pinPackage({ locked_version_id: versionIds()[1], mode: "PACKAGE_MODE_LOCKED" });
  },
  // A version is pinned that the seeded store, which has never reported a release, cannot be
  // vouched for: the store waits, and says why.
  "See why a store does not run its pinned package version yet": async () => {
    await pinPackage({ locked_version_id: versionIds()[1], mode: "PACKAGE_MODE_LOCKED" });
  },
  // The tenant lets stores choose, and this store has not chosen yet.
  "Choose the package version one store runs": async () => {
    const [march, april] = versionIds();
    await pinPackage({
      allowed_version_ids: [march, april],
      default_version_id: march,
      mode: "PACKAGE_MODE_CHOOSE",
    });
  },
  "Add a fee, try it on a sample bill and publish it": async () => {
    await cloud.call("POST", "/admin/catalog/publish", {
      tenant_id: fixtures.tenant.tenant_id,
      store_id: fixtures.store.store_id,
      menu_id: fixtures.menu.menu_id,
    });
  },
};

const replayed = TASKS.filter((declared) => declared.unreplayable === undefined);
const skipped = TASKS.filter((declared) => declared.unreplayable !== undefined);

/**
 * Walks a declared flow's steps, in the order and by the means the declaration names.
 *
 * `upTo` stops after that many steps, for a test that needs the screen a flow reaches rather than
 * the flow's own outcome. It defaults to the whole declaration, which is what the replay wants.
 */
async function walk(page, declared, upTo = declared.steps.length) {
  await PRECONDITIONS[declared.task]?.();
  for (const [index, step] of declared.steps.slice(0, upTo).entries()) {
    const description = `step ${index + 1} of "${declared.task}"`;
    if (step.nav !== undefined || step.link !== undefined) {
      await pressEntry(page, step.nav ?? step.link.to, description);
    } else if (!(await pressOpener(page, step, description))) {
      await press(page, step.action, description, step.value);
    }
    await AFTER_STEP[declared.task]?.(page, index);
  }
}

for (const declared of replayed) {
  test(declared.task, async ({ browser }) => {
    const { context, page } = await openConsole(browser);

    await walk(page, declared);

    await expect(
      page.locator(`[data-outcome="${declared.outcome.mark}"]`).first(),
      `"${declared.task}" ran its ${declared.steps.length} declared clicks and never reached \`data-outcome="${declared.outcome.mark}"\` — the flow needs a click nobody declared, or it no longer works`,
    ).toBeVisible();
    await context.close();
  });
}

// The option-group editor saves what the operator chose (ADR-0291): the declared flow ends on the
// saved line, and this reads the group back from the cloud to see the option priced on the link —
// FIXED at the 150 000 the harness typed — rather than trusting the line alone.
test("an option priced in the editor is stored on the link", async ({ browser }) => {
  const declared = replayed.find((task) => task.task.startsWith("Give an option a price"));
  expect(declared, "the option-price flow is declared").toBeDefined();
  const { context, page } = await openConsole(browser);
  await walk(page, declared);
  await expect(page.locator('[data-outcome="option-group-saved"]').first()).toBeVisible();
  const groups = await cloud.call(
    "GET",
    `/admin/catalog/modifier-groups?tenant_id=${fixtures.tenant.tenant_id}`,
  );
  const size = groups.filter((group) => group.modifier_group_id === sizeGroupId);
  expect(size).toHaveLength(1);
  expect(size[0].options).toEqual([
    expect.objectContaining({ price_mode: "OPTION_PRICE_MODE_FIXED", price_amount: 150_000 }),
  ]);
  expect(size[0].assignments).toEqual([
    expect.objectContaining({ menu_item_id: calzone.menu_item_id }),
  ]);
  await context.close();
});

// A channel price rule saved in the console is stored as typed (ADR-0292): the declared flow ends on
// the saved line, and this reads the rule back — take-away following dine-in plus the 150 000 the
// harness typed — then removes it, so the shared menu is left as the flows after it expect.
test("a channel price rule saved in the console is stored as typed", async ({ browser }) => {
  const declared = replayed.find((task) => task.task.startsWith("Make a channel's prices follow"));
  expect(declared, "the channel-price flow is declared").toBeDefined();
  const { context, page } = await openConsole(browser);
  await walk(page, declared);
  await expect(page.locator('[data-outcome="price-rule-saved"]').first()).toBeVisible();
  const path = `/admin/catalog/menus/${fixtures.menu.menu_id}/price-rules`;
  const rules = await cloud.call("GET", `${path}?tenant_id=${fixtures.tenant.tenant_id}`);
  expect(rules).toEqual([
    expect.objectContaining({
      sales_channel: "SALES_CHANNEL_TAKEAWAY",
      base_sales_channel: "SALES_CHANNEL_DINE_IN",
      adjust_mode: "PRICE_ADJUST_MODE_PLUS_AMOUNT",
      amount: 150_000,
    }),
  ]);
  await cloud.call("DELETE", `${path}/SALES_CHANNEL_TAKEAWAY?tenant_id=${fixtures.tenant.tenant_id}`);
  await context.close();
});

// The option-group preview is priced by POS Cloud through pos-core (#1650), and this asserts the
// number it shows. On a menu of its own, never published, so its option links cannot trip the
// publish gate (#1628) for the flows that publish the shared menu: a "Quattro" at 150,000₫ with a
// "Crust" group whose "Thick" option is its item's 30,000₫ plus 10,000₫ — 40,000₫, and 190,000₫ for
// the line. Switching the option to free while the drawer is open re-prices the unsaved draft.
test("the option-group preview shows what POS Cloud prices the unsaved draft at", async ({ browser }) => {
  const tenant_id = fixtures.tenant.tenant_id;
  const item = (name) =>
    cloud.call("POST", "/admin/catalog/items", {
      tenant_id,
      name,
      name_translations: {},
      tax_class_id: fixtures.item.tax_class_id,
      item_category_id: null,
      item_subcategory_id: null,
      image_ref: null,
    });
  const menu = await cloud.call("POST", "/admin/catalog/menus", { tenant_id, name: "Quote preview", parent_menu_id: null });
  const place = (menuItemId, amount) =>
    cloud.call("POST", `/admin/catalog/menus/${menu.menu_id}/placements`, {
      tenant_id,
      menu_id: menu.menu_id,
      menu_item_id: menuItemId,
      menu_section_id: null,
      prices: [{ sales_channel: "SALES_CHANNEL_DINE_IN", unit_price: { currency_code: "VND", amount_minor: amount } }],
      available: true,
    });
  const quattro = await item("Quattro");
  const thick = await item("Thick");
  await place(quattro.menu_item_id, 150_000);
  await place(thick.menu_item_id, 30_000);
  await cloud.call("POST", "/admin/catalog/modifier-groups", {
    tenant_id,
    name: "Crust",
    min_select: 0,
    max_select: 1,
    member_item_ids: [thick.menu_item_id],
    attached_item_ids: [quattro.menu_item_id],
    options: [{ menu_item_id: thick.menu_item_id, price_mode: "OPTION_PRICE_MODE_ITEM_PLUS_AMOUNT", price_amount: 10_000, max_quantity: 1, sort: 0 }],
    assignments: [{ menu_item_id: quattro.menu_item_id, sort: 0 }],
  });

  const declared = replayed.find((task) => task.task.startsWith("Give an option a price"));
  const { context, page } = await openConsole(browser);
  // The catalog and its Modifiers tab, as the option-price flow reaches them.
  await walk(page, declared, 3);
  await page.locator("tr", { hasText: "Crust" }).locator('[data-step="openEditGroup"]').click();
  const drawer = page.locator('[role="dialog"]').first();
  await drawer.locator("select").first().selectOption({ label: "Quote preview" });

  const price = drawer.locator(`[data-option-row="${thick.menu_item_id}"] [data-preview="option-price"]`);
  await expect(price, "POS Cloud priced the option on the Quattro").toHaveText(/\+ 40,000.* · 190,000.* on Quattro/);
  await drawer
    .locator(`[data-option-row="${thick.menu_item_id}"] [data-step-value="OPTION_PRICE_MODE_FREE"]`)
    .click();
  await expect(price, "the unsaved change is priced again").toHaveText(/\+ 0.* · 150,000.* on Quattro/);
  await context.close();
});

// A picker whose options arrive late does not swallow the next step's click.
//
// This is the failure this gate kept producing, and the reason it is a test rather than a retry.
// `ComboboxField` paints its popup the moment the trigger is clicked and fills it when the options
// land; until then it renders `emptyLabel` — a bare `<p>`, with no `[role="listbox"]` in it. The
// harness counted options at that instant, got zero, concluded the control was not a picker, and
// walked on. The popup stayed open, absolutely positioned over the rest of the form, and the *next*
// step's click hit it instead of its own button. Playwright does not fail an intercepted click; it
// retries, for the full test timeout, and the run blames a control that was never broken.
//
// The cohort picker's options come from `GET /admin/store-groups`, so delaying that response
// reproduces on any machine what a loaded CI runner produced by itself. The delay is under the
// harness's own settle budget, because the point is that waiting is enough — not that the flow
// survives an outage.
test("a picker whose options arrive late does not swallow the next click", async ({ browser }) => {
  const declared = replayed.find((task) => task.task === "Publish one menu to a whole cohort of shops");
  expect(declared, "the cohort publish flow is the one with a served picker in it").toBeDefined();

  const { context, page } = await openConsole(browser);
  await page.route(/\/admin\/store-groups\?/, async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 1_200));
    await route.continue();
  });

  await walk(page, declared);

  await expect(
    page.locator(`[data-outcome="${declared.outcome.mark}"]`).first(),
    "the flow reached its outcome with the cohort list served late, so no popup was left over the next control",
  ).toBeVisible();
  await context.close();
});

// A placement's sale windows (ADR-0292 decision 3) are saved from its editor and cleared again.
//
// The seeded placement takes a weekday breakfast window, and POS Cloud must hold exactly the mask
// and minutes the editor showed. The window is then removed and the save sends `[]`, which clears
// it, so the seeded menu is left as it was: a placement with a window is refused by the publish
// gate for a store on an older release, and the flows after this one publish that menu.
test("a placement's sale windows are saved and cleared from its editor", async ({ browser }) => {
  const declared = replayed.find((task) => task.task.startsWith("Change an item's price"));
  const stored = async () => {
    const rows = await cloud.call(
      "GET",
      `/admin/catalog/menus/${fixtures.menu.menu_id}/placements?tenant_id=${fixtures.tenant.tenant_id}`,
    );
    return rows.find((row) => row.menu_item_id === fixtures.item.menu_item_id)?.availability ?? [];
  };
  const { context, page } = await openConsole(browser);
  // The catalog's Menus tab as the price flow reaches it, then the seeded menu and its placement by
  // name: the flow takes the first menu, and other tests add menus of their own.
  await walk(page, declared, 3);
  await page.locator("tr", { hasText: fixtures.menu.name }).locator('[data-step="openMenuDetail"]').click();
  const row = page.locator("tr", { hasText: fixtures.item.name });
  await row.locator('[data-step="openEditPlacement"]').click();
  let editor = page.locator('[role="dialog"]').first();
  await editor.locator('[data-sale-windows="add"]').click();
  const window = editor.locator('[data-sale-window="0"]');
  const days = window.locator('input[type="checkbox"]');
  await days.nth(5).uncheck();
  await days.nth(6).uncheck();
  await window.locator('input[type="time"]').nth(0).fill("06:00");
  await window.locator('input[type="time"]').nth(1).fill("10:30");
  await editor.locator('[data-step="savePlacement"]').click();
  await expect(row, "the table says when the item is sold").toContainText("06:00–10:30");
  expect(await stored(), "POS Cloud holds Monday to Friday, 06:00 to 10:30").toEqual([
    { days: 0b001_1111, start_minute: 360, end_minute: 630 },
  ]);

  await row.locator('[data-step="openEditPlacement"]').click();
  editor = page.locator('[role="dialog"]').first();
  await editor.locator('[data-sale-windows="remove"]').click();
  await editor.locator('[data-step="savePlacement"]').click();
  await expect(row, "with no window the item is sold whenever the menu is").not.toContainText("06:00");
  expect(await stored(), "the save sent an empty list, which clears the stored window").toEqual([]);
  await context.close();
});

// A price in a two-decimal currency is typed as the price, not as its minor units.
//
// [ADR-0135](../../docs/adr/0135-the-console-reads-money-the-way-the-till-does.md): `MoneyField`
// used to edit `amount_minor` directly, so ₹261.45 was authored by typing `26145` — every decimal
// point the operator pressed was dropped on the way in. The field now reads the exponent the
// platform publishes.
//
// The unit tests in `money.test.tsx` pin the arithmetic with the exponent handed straight in. What
// only a browser against a real cloud can show is the chain between: `Shell` mounts, reads
// `GET /admin/countries`, and the field on the far side of four clicks knows what the rupee is. So
// this asserts the one thing that was impossible before — that a typed decimal survives — rather
// than re-testing the formatter.
//
// It stops at the field and does not save. Whether the cloud accepts a placement priced in a
// currency other than the store's own is a separate question from whether the operator can type the
// price, and answering it here would make a money test fail for a reason that is not about money.
test("a price in a two-decimal currency is typed as the price", async ({ browser }) => {
  const declared = replayed.find((task) => task.task.startsWith("Change an item's price"));
  expect(declared, "the price-change flow is the one that reaches a money field").toBeDefined();

  const { context, page } = await openConsole(browser);
  // The first five declared clicks end on the placement editor, which is where the money is.
  await walk(page, declared, 5);

  // Scoped to the open drawer, and found by the option it carries rather than by its label, so the
  // test depends on neither the language the console booted in nor what else is on the screen.
  const editor = page.locator('[role="dialog"]').first();
  await expect(editor, "the fifth click opens the placement editor").toBeVisible();
  const currency = editor
    .locator("select")
    .filter({ has: page.locator('option[value="INR"]') })
    .first();
  await expect(
    currency,
    "the currency picker offers INR, which it takes from the compiled country list",
  ).toBeVisible();
  await currency.selectOption("INR");

  const amount = editor.locator('[data-step="setChannelAmount"]').first();
  await amount.fill("261.45");
  // Blur, because that is when the field drops the draft and redraws from what it actually emitted.
  // Asserting before it would only prove the input kept the characters typed into it.
  await amount.blur();
  await expect(
    amount,
    "₹261.45 was typed and the field settled on it — before ADR-0135 the decimal point was stripped and the field read 26,145",
  ).toHaveValue("261.45");

  await expect(amount, "a currency with decimals asks for a keypad that has one").toHaveAttribute(
    "inputmode",
    "decimal",
  );
  await context.close();
});

// A fee is tried on a sample bill before it is saved (ADR-0159's consequences).
//
// The declared flow asserts where it ends — the publish report — and walks past the sample bill on
// the way. This one stops on the bill, so a preview that draws nothing, or draws a refusal, fails
// here rather than passing unseen under a save that worked anyway. What it asserts is that the bill
// came back from the cloud and carries the fee that was typed (the harness types `150000` as its
// name): the arithmetic is `pos_core`'s and is tested there and in the cloud's own suite.
test("a fee is tried on a sample bill before it is saved", async ({ browser }) => {
  const declared = replayed.find((task) => task.task.startsWith("Add a fee"));
  expect(declared, "the fee flow is the one with a sample bill in it").toBeDefined();

  const { context, page } = await openConsole(browser);
  // Every declared click but the last, which would save: the one before it shows the bill.
  await walk(page, declared, declared.steps.length - 1);

  const bill = page.locator('[data-preview="sample-bill"]').first();
  await expect(bill, "the last click asked for a sample bill, and none was drawn").toBeVisible();
  await expect(bill, "the sample bill carries the fee the editor holds").toContainText("150000");
  await context.close();
});

// The screen designer is drag and drop (ADR-0190): a component dragged from the palette lands in
// the slot it is dropped on, and the version the designer publishes carries the screen as built.
// The step gate counts clicks, and a drag is not one, so this is its own test.
test("a screen is built by dragging a component onto it, and published", async ({ browser }) => {
  const designer = replayed.find((task) => task.task.startsWith("Publish a new package"));
  expect(designer, "the designer flow names the package and version this test builds on").toBeDefined();
  const { context, page } = await openConsole(browser);
  // The designer flow up to its last click: a new package with a named, empty draft.
  await walk(page, designer, designer.steps.length - 1);

  await page.locator('[data-step="setScreenId"]').fill("welcome");
  await page.locator('[data-step="addScreen"]').click();
  // A drag scrolls nothing: the palette's entry and the slot it is dropped on are both in view,
  // on a screen as tall as a console's usually is.
  await page.setViewportSize({ width: 1440, height: 1400 });
  await page.locator('[data-component-id="page_header"]').dragTo(page.locator('[data-drop-slot=":0"]'));
  await page.locator('[data-node-path="0"] button').first().click();
  await page.getByLabel(/^Title \(required\)/).fill("welcome.title");
  await page.locator('[data-step="publishDraft"]').click();
  await expect(page.locator('[data-outcome="package-version-published"]').first()).toBeVisible();

  const packages = await cloud.call("GET", `/admin/packages?tenant_id=${fixtures.tenant.tenant_id}`);
  const built = packages.filter((entry) => entry.name === "Designer replay").at(-1);
  const versions = await cloud.call(
    "GET",
    `/admin/packages/${built.package_id}/versions?tenant_id=${fixtures.tenant.tenant_id}`,
  );
  expect(versions.at(-1).content.screens).toEqual([
    {
      body: {
        screen_id: "welcome",
        root: {
          component_id: "screen_frame",
          children: [{ component_id: "page_header", properties: { title_key: "welcome.title" } }],
        },
      },
    },
  ]);
  await context.close();
});

// The floor plan is drag and drop (roadmap-v3 B8.2): a table dragged onto a cell of its area's grid
// is saved at that cell. A drag is not a click, so the step gate cannot count it; this test is its
// browser half.
test("a table dragged onto the floor plan is saved where it was dropped", async ({ browser }) => {
  const scope = { tenant_id: fixtures.tenant.tenant_id, store_id: fixtures.store.store_id };
  const area = await cloud.call("POST", "/admin/floor/areas", { ...scope, name: "Terrace" });
  const areaId = area.id;
  await cloud.call("POST", "/admin/floor/tables", { ...scope, area_id: areaId, name: "T1", seats: 4, grid_column: null, grid_row: null });
  const { context, page } = await openConsole(browser);
  await page.setViewportSize({ width: 1440, height: 1400 });
  await openNavGroupFor(page, "floor");
  await page.locator('[data-nav="floor"]').first().click();

  await page.locator('[data-unplaced] [data-table-id]').first().dragTo(page.locator(`[data-cell="${areaId}:2:1"]`));
  await expect(page.locator(`[data-cell="${areaId}:2:1"] [data-table-id]`)).toBeVisible();
  const tables = await cloud.call(
    "GET",
    `/admin/floor/tables?tenant_id=${scope.tenant_id}&store_id=${scope.store_id}`,
  );
  expect(tables.find((row) => row.label === "T1").position).toEqual({ column: 2, row: 1 });
  await context.close();
});

// An area may sit inside another (ADR-0211): an area dragged onto another in the area tree is saved
// inside it. Like a table's, the drag is not a click, so this test is the step gate's browser half.
test("an area dragged onto another is saved inside it", async ({ browser }) => {
  const scope = { tenant_id: fixtures.tenant.tenant_id, store_id: fixtures.store.store_id };
  const upstairs = (await cloud.call("POST", "/admin/floor/areas", { ...scope, name: "Upstairs" })).id;
  const vip = (await cloud.call("POST", "/admin/floor/areas", { ...scope, name: "VIP room" })).id;
  const { context, page } = await openConsole(browser);
  await page.setViewportSize({ width: 1440, height: 1400 });
  await openNavGroupFor(page, "floor");
  await page.locator('[data-nav="floor"]').first().click();

  await page.locator(`[data-tree-area="${vip}"] > div`).dragTo(page.locator(`[data-tree-area="${upstairs}"] > div`));
  await expect(page.locator(`[data-tree-area="${vip}"]`)).toHaveAttribute("style", /padding-inline-start: 1\.5rem/);
  const areas = await cloud.call("GET", `/admin/floor/areas?tenant_id=${scope.tenant_id}&store_id=${scope.store_id}`);
  expect(areas.find((row) => row.area_id === vip).parent_area_id).toBe(upstairs);
  await context.close();
});

// HTTPS on the store LAN (ADR-0281): Devices leads with the store-LAN root, the fingerprint a till's
// "Trust this store" step asks the person to compare, and lists each store's `store_lan_tls` mode
// and its devices still on HTTP; Keys lists the root as K21. The run's cloud has activated no store
// server with a key, so there is no root yet and the card says so rather than drawing an empty
// fingerprint, and the fixture store reads `OFF` with no counts reported.
test("Devices shows the store-LAN root and each store's HTTPS standing, and Keys lists K21", async ({
  browser,
}) => {
  const { context, page } = await openConsole(browser);
  await openNavGroupFor(page, "devices");
  await page.locator('[data-nav="devices"]').first().click();
  const card = page.locator("section, div").filter({ hasText: /HTTPS on the store network|HTTPS trên mạng cửa hàng/ }).last();
  await expect(card.getByText(/No store network certificate yet|Chưa có chứng chỉ mạng cửa hàng/)).toBeVisible();
  await expect(page.locator('[data-testid="store-lan-http"]').first()).toHaveText(/Not reported|Chưa báo cáo/);

  await openNavGroupFor(page, "keys");
  await page.locator('[data-nav="keys"]').first().click();
  await expect(page.getByText("K21", { exact: true })).toBeVisible();
  await expect(page.getByText("store_lan_root", { exact: true })).toBeVisible();
  await context.close();
});

// One settings history with a "by version" view, linked both ways with the audit log (UI standard
// v2, step 4.4): a published setting is in the store's newest version with who saved it, the
// version's audit link lands on a narrowed audit log, and its entry links back. The old address
// redirects. Its setting is one no other replay reads or saves (the review replay saves
// `billing.check_before_payment` and expects it pending), so publishing it changes nothing else.
test("the settings history shows what a version changed, and links into the audit log and back", async ({ browser }) => {
  await cloud.call("PUT", "/admin/settings", {
    tenant_id: fixtures.tenant.tenant_id,
    setting_key: "printing.receipt_tax_components",
    scope: "SETTING_SCOPE_STORE",
    scope_id: fixtures.store.store_id,
    value: false,
  });
  const { context, page } = await openConsole(browser);
  const tenantPath = `${cloud.consoleURL}/t/${fixtures.tenant.tenant_id}`;
  await page.goto(`${tenantPath}/settings-history?store=${fixtures.store.store_id}`);
  await expect(page).toHaveURL(/\/settings\/history/);
  await page.locator('[role="tab"]').nth(1).click();
  await expect(page).toHaveURL(/view=versions/);
  const newest = page.locator("[data-version-row]").first();
  await newest.locator("button").first().click();
  const line = newest.locator('[data-version-change="printing.receipt_tax_components"]');
  await expect(line).toContainText(/→/);
  await expect(line).toContainText(/@/);
  await newest.locator("[data-version-audit]").click();
  await expect(page).toHaveURL(/\/audit\?tenant_id=.*since_ms=/);
  await expect(page.locator("[data-audit-narrowed]")).toBeVisible();
  await page.getByRole("button", { name: /^(Details|Chi tiết)$/ }).first().click();
  await page.locator("[data-audit-history]").click();
  await expect(page).toHaveURL(/\/settings\/history/);
  await context.close();
});

// The Settings area (UI standard v2, step 4.1; ADR-0323): a value saved without publishing it counts
// as not applied in its group, the search finds it by its words, and its group opens as a page of
// its own on a narrow screen and beside the list on a wide one.
test("the Settings area counts a saved, unapplied setting, finds it and opens its group", async ({ browser }) => {
  await cloud.call("PUT", "/admin/settings", {
    tenant_id: fixtures.tenant.tenant_id,
    setting_key: "shift.blind_close",
    scope: "SETTING_SCOPE_TENANT",
    scope_id: fixtures.tenant.tenant_id,
    value: true,
    publish: false,
  });
  const { context, page } = await openConsole(browser);
  // Wide first, reached from the nav; then a phone's width, at the same address.
  for (const [width, wide] of [[1440, true], [390, false]]) {
    await page.setViewportSize({ width, height: 900 });
    if (wide) {
      await openNavGroupFor(page, "settingsArea");
      await page.locator('[data-nav="settingsArea"]').first().click();
    } else {
      await page.goto(`${cloud.consoleURL}/t/${fixtures.tenant.tenant_id}/settings?store=${fixtures.store.store_id}`);
    }
    const shift = page.locator('[data-settings-group="shift"]');
    await expect(shift).toContainText(/\d+ not applied|\d+ chưa áp dụng/);
    await page.getByRole("searchbox").fill("blind");
    await expect(page.locator("[data-settings-group]")).toHaveCount(1);
    await shift.click();
    const detail = page.locator('[data-settings-detail="shift"]');
    await expect(detail.locator('[data-setting="shift.blind_close"]')).toContainText(/not applied|chưa áp dụng/i);
    // Wide: the list stays beside the group; narrow: the group is the page, with a way back.
    await expect(page.locator("[data-settings-groups]")).toHaveCount(wide ? 1 : 0);
    if (!wide) {
      await page.locator("[data-settings-back]").click();
      await expect(page.locator("[data-settings-groups]")).toBeVisible();
    }
  }
  await context.close();
});

// Settings saved and not applied, in «Xem & áp dụng» (ADR-0323 decisions 3–5, ADR-0326): a value
// saved with `publish: false` is listed old → new under the scope it is saved at, and "Apply this
// change" publishes that store's settings, after which the cloud's own preview has nothing left.
test("a setting saved and not applied is listed in the review, and Apply this change makes it live", async ({ browser }) => {
  const tenant = fixtures.tenant.tenant_id;
  const store = fixtures.store.store_id;
  await cloud.call("PUT", "/admin/settings", {
    tenant_id: tenant,
    setting_key: "billing.check_before_payment",
    scope: "SETTING_SCOPE_STORE",
    scope_id: store,
    value: true,
    publish: false,
  });
  const { context, page } = await openConsole(browser);
  await page.goto(`${cloud.consoleURL}/t/${tenant}/settings?store=${store}`);
  await page.getByTestId("pending-bar").getByRole("button", { name: /Review & apply|Xem & áp dụng/ }).click();
  const row = page.locator('[data-pending-setting="billing.check_before_payment"]');
  await expect(row).toContainText(/Off → On|Tắt → Bật/);
  await expect(page.locator('[data-pending-slot="SETTING_SCOPE_STORE"]')).toContainText(/Saved for store|Đã lưu cho cửa hàng/);
  await row.getByRole("button", { name: /Apply this change|Áp dụng thay đổi này/ }).click();
  await expect(row).toHaveCount(0);
  const preview = await cloud.call("POST", "/admin/config/preview", { tenant_id: tenant, store_id: store, node: "settings", arguments: {} });
  expect(preview.unchanged).toBe(true);
  await context.close();
});

// Editing in the Settings area (step 4.2; ADR-0323 decisions 1 and 5): a value typed and saved is
// "changed, not applied", old → new; revert puts the store back to what it runs; saved again, it is
// applied from the review, and the row then says what the store runs, with nothing left pending.
test("a setting edited in the Settings area is pending, reverts, and applies from the review", async ({ browser }) => {
  const tenant = fixtures.tenant.tenant_id;
  const store = fixtures.store.store_id;
  const { context, page } = await openConsole(browser);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${cloud.consoleURL}/t/${tenant}/settings?store=${store}&group=shift`);
  const row = page.locator('[data-setting="shift.variance_reason_minor"]');
  const change = row.locator("[data-setting-change]");
  const edit = async (value) => {
    await row.locator('input[data-step="setSettingValue"]').fill(value);
    await row.locator('[data-step="saveSetting"]').click();
    await expect(change).toContainText(/Changed, not applied|Đã lưu, chưa áp dụng/);
  };
  await edit("250000");
  await change.locator("[data-revert]").click();
  await expect(change).toHaveCount(0);
  const effective = await cloud.call("GET", `/admin/settings/effective?tenant_id=${tenant}&store_id=${store}`);
  expect(effective.settings.find((entry) => entry.setting_key === "shift.variance_reason_minor").value).not.toBe(250000);
  await edit("300000");
  await page.getByTestId("pending-bar").locator('[data-step="openReview"]').click();
  await page.locator('[data-pending-setting="shift.variance_reason_minor"] [data-step="applyOneSetting"]').click();
  await expect(page.locator('[data-outcome="setting-applied"]')).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(change).toHaveCount(0);
  await expect(row).toContainText(/300[.,\s\u00a0\u202f]?000/);
  await context.close();
});

// A node group in the Settings area (step 4.3; ADR-0331): the store profile edited there is saved
// as the store's draft, said with who saved it, and nothing reaches the store until Apply. Its name is fake and unique to this replay.
test("a store profile saved as a draft in Settings applies from its group", async ({ browser }) => {
  const tenant = fixtures.tenant.tenant_id;
  const store = fixtures.store.store_id;
  const { context, page } = await openConsole(browser);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${cloud.consoleURL}/t/${tenant}/settings?store=${store}&node=store`);
  const detail = page.locator('[data-node-detail="store"]');
  await detail.getByLabel(/^(Registered name|Tên đăng ký)/).fill("Replay Pizza Co. (fake)");
  await detail.getByRole("button", { name: /^(Save draft|Lưu bản nháp)$/ }).nth(1).click();
  const draft = page.locator('[data-node-draft="store_profile"]');
  await expect(draft.locator("[data-draft-saved]")).toContainText(/not applied|chưa áp dụng/);
  await expect(page.locator('[data-node-group="store"]')).toContainText(/1 draft|1 bản nháp/);
  const before = await cloud.call("GET", `/admin/stores/${store}/config?tenant_id=${tenant}`).catch(() => null);
  expect(before?.store_profile?.legal_name).not.toBe("Replay Pizza Co. (fake)");
  // The change is read as the group opens (ADR-0342): nothing to press before it shows.
  await expect(draft.locator("[data-draft-diff]")).toContainText("Replay Pizza Co. (fake)");
  await draft.locator('[data-step="applyDraft"]').click();
  await expect(draft.locator("[data-draft-saved]")).toHaveCount(0);
  const after = await cloud.call("GET", `/admin/stores/${store}/config?tenant_id=${tenant}`);
  expect(after.store_profile.legal_name).toBe("Replay Pizza Co. (fake)");
  const left = await cloud.call("GET", `/admin/config/drafts?tenant_id=${tenant}&store_id=${store}`);
  expect(left.drafts).toEqual([]);
  await context.close();
});

// The "Sales channels and payment methods" group (step 4.3; ADR-0331): a payment method turned off
// there is a draft the store does not run yet, and Apply makes it live.
test("payment methods saved as a draft in Settings apply from their group", async ({ browser }) => {
  const tenant = fixtures.tenant.tenant_id;
  const store = fixtures.store.store_id;
  const { context, page } = await openConsole(browser);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${cloud.consoleURL}/t/${tenant}/settings?store=${store}&node=channels`);
  const editor = page.locator('[data-node-editor="channels"]');
  const voucher = editor.getByLabel("Voucher", { exact: true });
  await expect(voucher).toBeChecked();
  await voucher.uncheck();
  await editor.locator('[data-step="saveDraft-tender"]').click();
  const draft = page.locator('[data-node-draft="tender"]');
  await expect(draft.locator("[data-draft-saved]")).toBeVisible();
  // Saved, not applied: the store still accepts vouchers, or has no list at all (everything).
  const running = await cloud.call("GET", `/admin/config/tender?tenant_id=${tenant}&store_id=${store}`).catch(() => null);
  expect(running === null || running.accepted.includes("PAYMENT_METHOD_VOUCHER")).toBe(true);
  await draft.locator('[data-step="applyDraft"]').click();
  await expect(draft.locator("[data-draft-saved]")).toHaveCount(0);
  const applied = await cloud.call("GET", `/admin/config/tender?tenant_id=${tenant}&store_id=${store}`);
  expect(applied.accepted).not.toContain("PAYMENT_METHOD_VOUCHER");
  await context.close();
});

// The "QR ordering limits" group (step 4.3; ADR-0331): a per-table limit saved there is a draft,
// its change is reviewed, and Apply makes it what the store runs.
test("a QR limit saved as a draft in Settings applies from its group", async ({ browser }) => {
  const tenant = fixtures.tenant.tenant_id;
  const store = fixtures.store.store_id;
  const { context, page } = await openConsole(browser);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${cloud.consoleURL}/t/${tenant}/settings?store=${store}&node=qr`);
  const editor = page.locator('[data-node-editor="qr"]');
  await editor.getByLabel(/^(Open orders per table|Số đơn đang mở mỗi bàn)/).fill("7");
  await editor.locator('[data-step="saveDraft-qr"]').click();
  const draft = page.locator('[data-node-draft="qr"]');
  await expect(draft.locator("[data-draft-saved]")).toBeVisible();
  // The change is read as the group opens (ADR-0342): nothing to press before it shows.
  await expect(draft.locator("[data-draft-diff]")).toContainText("per_table_limit: 7");
  await draft.locator('[data-step="applyDraft"]').click();
  await expect(draft.locator("[data-draft-saved]")).toHaveCount(0);
  const applied = await cloud.call("GET", `/admin/config/qr?tenant_id=${tenant}&store_id=${store}`);
  expect(applied.per_table_limit).toBe(7);
  await context.close();
});

// The "Delivery app policies" group (step 4.3; ADR-0331): a policy added there for a fake delivery
// app is a draft, and Apply makes it the store's.
test("a delivery app policy saved as a draft in Settings applies from its group", async ({ browser }) => {
  const tenant = fixtures.tenant.tenant_id;
  const store = fixtures.store.store_id;
  const { context, page } = await openConsole(browser);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${cloud.consoleURL}/t/${tenant}/settings?store=${store}&node=vendors`);
  const editor = page.locator('[data-node-editor="vendors"]');
  await editor.getByRole("button", { name: /^(Add vendor|Thêm đối tác)$/ }).click();
  const row = editor.locator("[data-vendor-row]").last();
  await row.getByLabel(/^(Vendor|Đối tác)$/).fill("fake_eats");
  await editor.locator('[data-step="saveDraft-vendors"]').click();
  const draft = page.locator('[data-node-draft="vendors"]');
  await expect(draft.locator("[data-draft-saved]")).toBeVisible();
  await draft.locator('[data-step="applyDraft"]').click();
  await expect(draft.locator("[data-draft-saved]")).toHaveCount(0);
  const applied = await cloud.call("GET", `/admin/config/vendors?tenant_id=${tenant}&store_id=${store}`);
  expect(applied.policies.map((policy) => policy.vendor)).toContain("fake_eats");
  await context.close();
});

// The "Features" group (step 4.3; ADR-0331): a capability switch flipped there is a draft, the store
// runs the old value until Apply, and Apply makes it the store's.
test("a capability switch saved as a draft in Settings applies from its group", async ({ browser }) => {
  const tenant = fixtures.tenant.tenant_id;
  const store = fixtures.store.store_id;
  const configPath = `/admin/stores/${store}/config?tenant_id=${tenant}`;
  const { context, page } = await openConsole(browser);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${cloud.consoleURL}/t/${tenant}/settings/advanced?store=${store}`);
  await page.locator('[data-moved-to-settings="capabilities"] a').click();
  await expect(page).toHaveURL(/node=capabilities/);
  const tips = page.locator('[data-node-editor="capabilities"]').getByLabel(/^(Tips|Tiền tip)$/);
  const wasOn = await tips.isChecked();
  const before = (await cloud.call("GET", configPath))?.tips_enabled;
  await tips.setChecked(!wasOn);
  await page.locator('[data-step="saveCapabilityDraft"]').click();
  const draft = page.locator('[data-node-draft="capabilities"]');
  await expect(draft.locator("[data-draft-saved]")).toBeVisible();
  expect((await cloud.call("GET", configPath))?.tips_enabled).toBe(before);
  await draft.locator('[data-step="applyDraft"]').click();
  await expect(draft.locator("[data-draft-saved]")).toHaveCount(0);
  expect((await cloud.call("GET", configPath)).tips_enabled).toBe(!wasOn);
  await context.close();
});

// The raw editor is the Settings area's "Advanced" (step 4.5): its old address still lands there, and
// the Settings area lists it.
test("the raw configuration editor sits at /settings/advanced, and /config still lands there", async ({ browser }) => {
  const tenant = fixtures.tenant.tenant_id;
  const store = fixtures.store.store_id;
  const { context, page } = await openConsole(browser);
  await page.goto(`${cloud.consoleURL}/t/${tenant}/config?store=${store}`);
  await expect(page).toHaveURL(/\/settings\/advanced/);
  await expect(page.getByTestId("effective-json")).toBeVisible();
  await page.goto(`${cloud.consoleURL}/t/${tenant}/settings?store=${store}`);
  await page.locator("[data-settings-advanced]").click();
  await expect(page).toHaveURL(/\/settings\/advanced/);
  await context.close();
});

// What only a browser can show of a modal (ADR-0320 decision 6; WCAG 2.4.3): the focus goes in, stays
// in, and comes back, and letting go of a text selection outside does not close the form.
test("a drawer takes the focus, holds it, and gives it back", async ({ browser }) => {
  const { context, page } = await openConsole(browser);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${cloud.consoleURL}/t/${fixtures.tenant.tenant_id}/stations?store=${fixtures.store.store_id}`);
  const opener = page.getByRole("button", { name: /^(Add a station|Thêm trạm)$/ });
  await opener.focus();
  await page.keyboard.press("Enter");
  const drawer = page.getByRole("dialog");
  await expect(drawer).toBeVisible();
  const inside = () => page.evaluate(() => document.querySelector("dialog")?.contains(document.activeElement) ?? false);
  expect(await inside()).toBe(true);
  // Around the drawer more than once, forwards and back: the browser's own bars are outside the page,
  // so the focus may leave the document, and must never land on the page behind.
  for (const key of ["Tab", "Shift+Tab"]) {
    for (let step = 0; step < 14; step += 1) {
      await page.keyboard.press(key);
      expect(await page.evaluate(() => document.activeElement === document.body || document.querySelector("dialog").contains(document.activeElement))).toBe(true);
    }
  }

  const name = drawer.getByRole("textbox").first();
  await name.fill("Oven");
  const box = await name.boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.down();
  await page.mouse.move(200, 400, { steps: 5 });
  await page.mouse.up();
  await expect(drawer).toBeVisible();
  await expect(name).toHaveValue("Oven");

  await name.fill("");
  await page.keyboard.press("Escape");
  await expect(drawer).toHaveCount(0);
  await expect(opener).toBeFocused();
  await context.close();
});

// A locale applied from its draft fills its country's pack settings (step 4.9; ADR-0183), as Store
// settings' own publish always did; a pack setting the store has lost is offered again in the
// Store profile group, and Fill sets it. A store of its own, so no other replay's values are in the
// way. Its name is fake.
test("a locale applied from its draft fills the country's pack settings, and Fill restores one", async ({ browser }) => {
  const tenant = fixtures.tenant.tenant_id;
  const made = await cloud.call("POST", "/admin/stores", { tenant_id: tenant, name: "Replay Pack Store (fake)" });
  const store = made.store_id;
  const variance = async () =>
    (await cloud.call("GET", `/admin/settings/effective?tenant_id=${tenant}&store_id=${store}`)).settings.find(
      (entry) => entry.setting_key === "shift.variance_reason_minor",
    );
  const { context, page } = await openConsole(browser);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${cloud.consoleURL}/t/${tenant}/settings?store=${store}&node=store`);
  const detail = page.locator('[data-node-detail="store"]');
  await detail.getByLabel(/^(Country|Quốc gia)/).selectOption("VN");
  await detail.getByRole("button", { name: /^(Save draft|Lưu bản nháp)$/ }).first().click();
  const draft = page.locator('[data-node-draft="locale"]');
  await expect(draft.locator("[data-draft-saved]")).toBeVisible();
  expect((await variance())?.scope).toBeUndefined();
  await draft.locator('[data-step="applyDraft"]').click();
  await expect(draft.locator("[data-draft-saved]")).toHaveCount(0);
  await expect.poll(async () => (await variance())?.value).toBe(20000);
  expect((await variance()).scope).toBe("SETTING_SCOPE_STORE");
  await cloud.call(
    "DELETE",
    `/admin/settings?tenant_id=${tenant}&setting_key=shift.variance_reason_minor&scope=SETTING_SCOPE_STORE&scope_id=${store}`,
  );
  await page.reload();
  const offer = page.locator("[data-country-defaults]");
  await expect(offer).toContainText(/1 country default not set|1 giá trị mặc định/);
  await offer.locator('[data-step="fillCountryDefaults"]').click();
  await expect(offer).toHaveCount(0);
  expect((await variance()).value).toBe(20000);
  await context.close();
});

test("no screen of the console has a fault axe-core or our own checks can name", async ({ browser }) => {
  const signedOut = await browser.newContext({ ignoreHTTPSErrors: true });
  const { context, page } = await openConsole(browser);
  const found = await faultsOfTheConsole(await signedOut.newPage(), page, {
    consoleURL: cloud.consoleURL,
    tenant: fixtures.tenant.tenant_id,
    store: fixtures.store.store_id,
  });
  expect(found, "faults on the screens as drawn").toEqual([]);
  await context.close();
  await signedOut.close();
});

test("the flows this harness skips are exactly the ones that say so", () => {
  // A flow drops out of the browser gate only by declaring why, in `scripts/step-tasks.mjs`. This
  // asserts the count rather than the reasons: the reasons are prose for a reader, and what must not
  // happen quietly is the set growing.
  expect(skipped.map((declared) => declared.task)).toEqual(["Acknowledge a firing alert"]);
  expect(replayed.length).toBe(TASKS.length - skipped.length);
});

// A sale reaches the open store page by itself (ADR-0385): the batch is posted as a store posts it, the
// projector counts it, the stream says so and the page reads the figure again. Nothing reloads the page.
test("a sale shows on the open store page without a reload, and the page says how complete it is", async ({
  browser,
}) => {
  const { tenant, store } = fixtures;
  const { token } = await cloud.call("POST", "/admin/api-keys", {
    tenant_id: tenant.tenant_id,
    store_id: store.store_id,
    scopes: ["publish_events", "read_config"],
    label: "Replay",
  });
  const send = async (route, body) => {
    const answer = await fetch(`${cloud.baseURL}/sync/stores/${store.store_id}/${route}`, {
      method: "POST",
      headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
      body: JSON.stringify(body),
    });
    expect(answer.ok, `${route}: ${answer.status}`).toBe(true);
  };
  const money = (amount_minor) => ({ currency_code: "VND", amount_minor });
  const sale = (n) => ({
    event_id: `01KDQ0000000000000000000${n}0`,
    event_type: "billing.bill.settled",
    event_time: "2026-12-31T05:00:00Z",
    business_date: "2026-12-31",
    schema_version: 1,
    tenant_id: tenant.tenant_id,
    brand_id: "01KDQ000000000000000000001",
    store_id: store.store_id,
    device_id: "01KDQ000000000000000000002",
    data: {
      bill_id: `01KDQ0000000000000000000${n}1`,
      receipt_number: n,
      subtotal: money(731_000),
      reduction_total: money(0),
      service_charge: money(0),
      tax_total: money(0),
      rounding_adjustment: money(0),
      total_due: money(731_000),
      fee_lines: [],
      tax_lines: [],
    },
  });
  await send("heartbeat", {});
  const { context, page } = await openConsole(browser);
  await expect(page.getByTestId("report-coverage")).toContainText("Not complete");
  await page.evaluate(() => (window.stillTheSamePage = true));
  await send("events", { events: [sale(1)], all_sent: { age_ms: 15_000 } });
  await expect(page.getByText(/731,000/)).toBeVisible();
  await expect(page.getByTestId("report-coverage")).toContainText("Complete up to");
  await send("events", { events: [sale(2)] });
  await expect(page.getByText(/1,462,000/)).toBeVisible();
  expect(await page.evaluate(() => window.stillTheSamePage)).toBe(true);
  await context.close();
});
