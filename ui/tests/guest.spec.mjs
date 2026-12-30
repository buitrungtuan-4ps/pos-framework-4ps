// The guest page's replay (ADR-0224 decision 2): a guest at a table reads the menu, chooses a
// modifier, and sends an order, in a real browser under the page's own content security policy.
//
// The page is `guest/`, served here as the cloud serves it, and the cloud's two guest routes answer
// from fakes: the replay is of the page, not of the cloud, whose routes have their own tests
// (`crates/pos-cloud/tests/cloud/qr_menu.rs`). No personal data appears anywhere in it.

import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { expect, test } from "@playwright/test";

import { walkOf } from "./axe.mjs";
import { expectDialogsInView, expectReachable, expectResultInView } from "./visibility.mjs";

const GUEST = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "guest");
const ORIGIN = "https://guest.test";
const TOKEN = "01J00000000000000000000T01.01J00000000000000000000S01.01J00000000000000000000B01.abcdef";
const POLICY =
  "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; " +
  "base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

const FILES = {
  "/qr/": ["index.html", "text/html"],
  "/qr/app.js": ["app.js", "text/javascript"],
  "/qr/store.js": ["store.js", "text/javascript"],
  "/qr/ui.js": ["ui.js", "text/javascript"],
  "/qr/lang.js": ["lang.js", "text/javascript"],
  "/qr/menu.js": ["menu.js", "text/javascript"],
  "/qr/cart.js": ["cart.js", "text/javascript"],
  "/qr/status.js": ["status.js", "text/javascript"],
  // The shared integer formatter, served beside the page's own scripts as the cloud serves it.
  "/qr/money.js": ["../packages/shared/format/money.js", "text/javascript"],
  "/qr/style.css": ["style.css", "text/css"],
  "/qr/i18n/en.json": ["i18n/en.json", "application/json"],
  "/qr/i18n/vi.json": ["i18n/vi.json", "application/json"],
  "/qr/i18n/ja.json": ["i18n/ja.json", "application/json"],
};

// The page's languages, written into the shell as the cloud writes them (`qr_http/page.rs`).
const { supported } = JSON.parse(readFileSync(join(GUEST, "../packages/shared/i18n/languages.json"), "utf8"));
const shell = (languages = supported) =>
  readFileSync(join(GUEST, "index.html"), "utf8").replace('data-languages="en"', `data-languages="${languages.join(" ")}"`);

const PIZZA = "01J000000000000000000000P1";
const CHEESE = "01J000000000000000000000C1";
const TEA = "01J000000000000000000000T1";
const TOPPINGS = "01J000000000000000000000G1";
const SET = "01J000000000000000000000S1";
const RICE = "01J000000000000000000000R1";
const SALAD = "01J000000000000000000000L1";
const MAIN = "01J000000000000000000000G2";

const vnd = (amount_minor) => ({ currency_code: "VND", amount_minor });
// What a Vietnamese store publishes (ADR-0136, ADR-0322), and the intake's bounds (ADR-0324).
const VN_FORMAT = { decimal_separator: ",", group_separator: ".", digits_per_group: 3, currency_symbol: "₫", symbol_position: "SYMBOL_POSITION_AFTER" };
const LIMITS = { max_lines: 30, max_line_quantity: 20 };
const option = (menu_item_id, amount, extra = {}) => ({ menu_item_id, price: vnd(amount), preselected: false, max_quantity: 1, ...extra });
// The order's lines are a sheet the bar's count opens (step 5.3).
const openOrder = (page) => page.locator(".bar .count").click();

function menu(language) {
  const vi = language === "vi";
  return {
    language,
    languages: ["en", "vi"],
    limits: LIMITS,
    number_format: VN_FORMAT,
    currency_exponent: 0,
    items: [
      { menu_item_id: PIZZA, name: vi ? "Bánh Demo A" : "Demo Pizza A", unit_price: vnd(150000), available: true, standalone: true, combo: false, modifier_group_ids: [TOPPINGS],
        modifier_rules: [{ modifier_group_id: TOPPINGS, min_select: 0, max_select: 1, pricing_mode: "GROUP_PRICING_MODE_SUM", options: [option(CHEESE, 20000)] }] },
      { menu_item_id: CHEESE, name: vi ? "Thêm phô mai" : "Extra cheese", unit_price: vnd(20000), available: true, standalone: true, combo: false, modifier_group_ids: [], modifier_rules: [] },
      { menu_item_id: TEA, name: vi ? "Trà Demo B" : "Demo Tea B", unit_price: vnd(15000), available: false, standalone: true, combo: false, modifier_group_ids: [], modifier_rules: [] },
    ],
    modifier_groups: [
      { modifier_group_id: TOPPINGS, name: vi ? "Thêm" : "Toppings", min_select: 0, max_select: 1, member_menu_item_ids: [CHEESE] },
    ],
  };
}

async function serve(page, orders, answer = menu) {
  await page.route(`${ORIGIN}/**`, async (route) => {
    const url = new URL(route.request().url());
    const file = FILES[url.pathname];
    if (file) {
      return route.fulfill({
        status: 200,
        headers: { "content-type": file[1], "content-security-policy": POLICY },
        body: url.pathname === "/qr/" ? shell() : readFileSync(join(GUEST, file[0])),
      });
    }
    if (url.pathname === "/v1/qr/menu") {
      // ADR-0324 decision 5: the token rides the header, never the address.
      expect(route.request().headers()["pos-table-token"]).toBe(TOKEN);
      expect(url.searchParams.has("table_token")).toBe(false);
      return route.fulfill({ json: answer(url.searchParams.get("lang") ?? "en") });
    }
    if (url.pathname === "/v1/qr/orders" && route.request().method() === "POST") {
      orders.push(route.request().postDataJSON());
      return route.fulfill({ status: 201, json: { order_id: "01J000000000000000000000O1", created: true } });
    }
    return route.fulfill({ status: 404, body: "" });
  });
}

test.describe("guest page in Japanese", () => {
  test.use({ locale: "ja-JP" });

  test("a Japanese browser reads the page in Japanese", async ({ page }) => {
    await serve(page, [], (language) => ({ ...menu(language), languages: ["en", "ja", "vi"] }));
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await expect(page.getByRole("heading", { name: "メニュー" })).toBeVisible();
    await expect(page.getByText("品切れ")).toBeVisible();
    await expect(page.getByRole("button", { name: "日本語", exact: true })).toHaveAttribute("aria-pressed", "true");
  });
});

test.describe("guest page for a Korean browser", () => {
  test.use({ locale: "ko-KR" });

  const korean = (language) => {
    const answer = menu(language);
    answer.items[0].name = "데모 피자";
    answer.items[1].name = "치즈 추가";
    answer.modifier_groups[0].name = "토핑";
    return { ...answer, language: "ko", languages: ["en", "ko"] };
  };

  test("a menu in a language the page has no words in is marked with it, name by name", async ({ page }) => {
    // WCAG 3.1.2: the page's own words are English, the menu's are Korean.
    await serve(page, [], korean);
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await expect(page.locator("html")).toHaveAttribute("lang", "en");
    const name = page.getByText("데모 피자", { exact: true });
    await expect(name).toHaveAttribute("lang", "ko");
    await expect(name).toHaveAttribute("dir", "auto");
    await page.locator(".item", { hasText: "데모 피자" }).getByRole("button", { name: "Add" }).click();
    await expect(page.getByText("치즈 추가 +20.000₫")).toHaveAttribute("lang", "ko");
    await expect(page.getByText("토핑", { exact: true })).toHaveAttribute("lang", "ko");
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await openOrder(page);
    await expect(page.getByText("1 × 데모 피자", { exact: true })).toHaveAttribute("lang", "ko");
    // Only the names: the button beside them is English.
    expect(await page.evaluate(() => [...document.querySelectorAll("#menu button, #menu h1, #order h2")].filter((node) => node.closest("[lang]") !== document.documentElement).length)).toBe(0);
  });

  test("a language the cloud adds is spoken with no change to the page's scripts", async ({ page }) => {
    await serve(page, [], korean);
    await page.route(`${ORIGIN}/qr/`, (route) =>
      route.fulfill({ status: 200, headers: { "content-type": "text/html", "content-security-policy": POLICY }, body: shell([...supported, "ko"]) }),
    );
    const words = JSON.parse(readFileSync(join(GUEST, "i18n/en.json"), "utf8"));
    await page.route(`${ORIGIN}/qr/i18n/ko.json`, (route) => route.fulfill({ json: { ...words, "guest.menu": "메뉴" } }));
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await expect(page.getByRole("heading", { name: "메뉴" })).toBeVisible();
    await expect(page.locator("html")).toHaveAttribute("lang", "ko");
    // In the page's own language, a name needs no mark of its own.
    await expect(page.getByText("데모 피자", { exact: true })).not.toHaveAttribute("lang");
  });
});

test.describe("guest page", () => {
  test.use({ locale: "en-US" });

  test("a guest reads the menu, chooses a topping and sends an order that names nobody", async ({ page }) => {
    const orders = [];
    const violations = [];
    page.on("console", (entry) => {
      if (/Content Security Policy/i.test(entry.text())) violations.push(entry.text());
    });
    await serve(page, orders);
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);

    await expect(page.getByRole("heading", { name: "Menu" })).toBeVisible();
    await expect(page.getByText("Sold out")).toBeVisible();
    // The menu answers in `en-US`; its language's button is the pressed one, and nothing stray is drawn.
    await expect(page.getByRole("button", { name: "English", exact: true })).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByRole("button", { name: "Tiếng Việt", exact: true })).toHaveAttribute("aria-pressed", "false");
    await expect(page.locator("main")).not.toContainText("null");
    const pizza = page.locator(".item", { hasText: "Demo Pizza A" });
    await pizza.getByRole("button", { name: "Add" }).click();
    await page.getByLabel(/Extra cheese/).check();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await openOrder(page);
    await expect(page.getByText("1 × Demo Pizza A + Extra cheese")).toBeVisible();
    await page.getByRole("button", { name: "One more Demo Pizza A" }).click();
    await expect(page.getByText("2 × Demo Pizza A + Extra cheese")).toBeVisible();
    // The redraw gives the tapped control its focus back.
    await expect(page.getByRole("button", { name: "One more Demo Pizza A" })).toBeFocused();

    await page.getByRole("button", { name: "Send order" }).click();
    await expect(page.getByText("Your order is sent.")).toBeVisible();
    expect(orders).toHaveLength(1);
    const [sent] = orders;
    expect(sent.table_token).toBe(TOKEN);
    expect(sent.lines).toEqual([{ menu_item_id: PIZZA, quantity_milli: 2000, modifier_menu_item_ids: [CHEESE] }]);
    expect(Object.keys(sent).sort()).toEqual(["external_reference", "lines", "placed_at_ms", "table_token"]);
    expect(violations).toEqual([]);
  });

  test("a combo's dishes add what the set says, and a dish also sold alone stays on the menu", async ({ page }) => {
    const orders = [];
    await serve(page, orders, (language) => ({
      language,
      languages: ["en"],
      limits: LIMITS,
      number_format: VN_FORMAT,
      currency_exponent: 0,
      items: [
        { menu_item_id: SET, name: "Demo Set C", unit_price: vnd(99000), available: true, standalone: true, combo: true, modifier_group_ids: [MAIN],
          modifier_rules: [{ modifier_group_id: MAIN, min_select: 1, max_select: 1, pricing_mode: "GROUP_PRICING_MODE_SUM", options: [option(RICE, 0), option(SALAD, 10000)] }] },
        { menu_item_id: RICE, name: "Demo Rice D", unit_price: vnd(79000), available: true, standalone: false, combo: false, modifier_group_ids: [], modifier_rules: [] },
        { menu_item_id: SALAD, name: "Demo Salad E", unit_price: vnd(59000), available: true, standalone: true, combo: false, modifier_group_ids: [], modifier_rules: [] },
      ],
      modifier_groups: [{ modifier_group_id: MAIN, name: "Main", min_select: 0, max_select: 3, member_menu_item_ids: [RICE, SALAD] }],
    }));
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    // The dish sold only in the set is not on the menu; the salad also sold alone is.
    await expect(page.locator(".item")).toHaveText([/Demo Set C/, /Demo Salad E/]);
    await page.locator(".item", { hasText: "Demo Set C" }).getByRole("button", { name: "Add" }).click();
    // One to choose is a radio group, at the set's own counts, and a free dish shows no price.
    await expect(page.getByText("Main · Choose 1 to 1")).toBeVisible();
    await expect(page.getByRole("radio", { name: "Demo Rice D", exact: true })).toBeVisible();
    await page.getByRole("radio", { name: /Demo Salad E/ }).check();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await expect(page.getByText("Estimated total: 109.000₫")).toBeVisible();
    await page.getByRole("button", { name: "Send order" }).click();
    await expect(page.getByText("Your order is sent.")).toBeVisible();
    expect(orders[0].lines).toEqual([{ menu_item_id: SET, quantity_milli: 1000, modifier_menu_item_ids: [SALAD] }]);
  });

  test("an order the store refuses for a dish it has run out of does not say the restaurant is closed", async ({ page }) => {
    // A long menu, so the guest has scrolled far from the top when they send.
    await serve(page, [], (language) => {
      const answer = menu(language);
      const filler = Array.from({ length: 40 }, (_, at) => ({ ...answer.items[2], menu_item_id: `01J0000000000000000000F${String(at).padStart(3, "0")}`, name: `Demo Dish ${at}`, available: true }));
      return { ...answer, items: [...answer.items, ...filler] };
    });
    // Registered last, so it answers the send: the store refused the order as `FAILED_PRECONDITION`.
    await page.route(`${ORIGIN}/v1/qr/orders`, (route) =>
      route.fulfill({ status: 400, json: { error: { code: 400, status: "FAILED_PRECONDITION", message: "menu item is not available right now" } } }),
    );
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await page.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
    await page.getByRole("button", { name: "Send order" }).click();
    await expect(page.getByRole("alert")).toHaveText(/cannot be made right now, or the restaurant has just closed/);
    // The visibility invariant (DS-22): what the send came to is in view where the guest tapped
    // Send, right above it, not at the top of a long page.
    await expect(page.getByRole("alert")).toBeInViewport();
    await expect(page.getByRole("button", { name: "Send order" })).toBeInViewport();
    await expect(page.getByText("The restaurant is closed right now.")).toHaveCount(0);
    // The order stays, so the guest can change it.
    await openOrder(page);
    await expect(page.getByText("1 × Demo Pizza A")).toBeVisible();
  });

  test("a refused order names the dish the menu now shows sold out, and the bar counts the order", async ({ page }) => {
    let pizzaAvailable = true;
    await serve(page, [], (language) => {
      const answer = menu(language);
      answer.items = answer.items.map((item) => (item.menu_item_id === PIZZA ? { ...item, available: pizzaAvailable } : item));
      return answer;
    });
    await page.route(`${ORIGIN}/v1/qr/orders`, (route) => {
      // The till sold the pizza out after the guest's last read; the store refuses the order.
      pizzaAvailable = false;
      return route.fulfill({ status: 400, json: { error: { code: 400, status: "FAILED_PRECONDITION", message: "menu item is not available right now" } } });
    });
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await expect(page.getByRole("button", { name: "Your order (0)" })).toBeVisible();
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await openOrder(page);
    await page.getByRole("button", { name: "One more Demo Pizza A" }).click();
    await expect(page.getByRole("button", { name: "Your order (2)" })).toBeVisible();
    await page.getByRole("button", { name: "Send order" }).click();
    await expect(page.getByRole("alert")).toHaveText("Demo Pizza A has just sold out. Take it off to send the rest.");
    await expect(page.getByRole("alert")).toBeInViewport();
    await expect(page.getByText("2 × Demo Pizza A — Sold out")).toBeVisible();
    // Taking the line off clears what the send came to.
    await page.getByRole("button", { name: "One fewer Demo Pizza A" }).click();
    await expect(page.getByRole("alert")).toHaveCount(0);
  });

  test("an order sent again after a refusal is a new order, and after no answer from the store the same one", async ({ page }) => {
    await serve(page, []);
    const sent = [];
    const answers = [
      { status: 503, json: { error: { code: 503, status: "UNAVAILABLE", message: "the store has not yet confirmed the order" } } },
      { status: 400, json: { error: { code: 400, status: "FAILED_PRECONDITION", message: "menu item is not available right now" } } },
    ];
    await page.route(`${ORIGIN}/v1/qr/orders`, (route) => {
      sent.push(route.request().postDataJSON().external_reference);
      const answer = answers.shift();
      return answer === undefined ? route.fallback() : route.fulfill(answer);
    });
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    const send = page.getByRole("button", { name: "Send order" });
    for (const count of [1, 2]) {
      await send.click();
      await expect.poll(() => sent.length).toBe(count);
      await expect(page.getByRole("alert")).toBeVisible();
      await expect(send).toBeEnabled();
    }
    await send.click();
    await expect(page.getByText("Your order is sent.")).toBeVisible();
    expect(sent).toHaveLength(3);
    expect(sent[1]).toBe(sent[0]);
    expect(sent[2]).not.toBe(sent[1]);
  });

  test("an order the store has not answered is followed, not refused, and its cart is held until it is known", async ({ page }) => {
    const sent = [];
    await serve(page, []);
    await page.route(`${ORIGIN}/v1/qr/orders`, (route) => {
      sent.push(route.request().postDataJSON().external_reference);
      return route.fulfill({ status: 503, json: { error: { code: 503, status: "UNAVAILABLE", message: "the store has not yet confirmed the order" } } });
    });
    let known = false;
    await page.route(`${ORIGIN}/v1/qr/order_status/stream?*`, (route) => route.fulfill({ status: 429, json: {} }));
    await page.route(`${ORIGIN}/v1/qr/order_status?*`, (route) =>
      known ? route.fulfill({ json: { stage: "GUEST_ORDER_STAGE_RECEIVED", ended: false, poll_secs: 1 } }) : route.fulfill({ status: 503, json: {} }),
    );
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await page.getByRole("button", { name: "Send order" }).click();
    // Nothing to send twice and nothing to edit while nobody knows; a reload keeps it so.
    await expect(page.getByText("Checking your order…")).toBeVisible();
    await expect(page.getByRole("alert")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Send order" })).toBeHidden();
    await page.reload();
    await expect(page.getByText("Checking your order…")).toBeVisible();
    await expect(page.getByRole("button", { name: "Send order" })).toBeHidden();
    known = true;
    await expect(page.getByText("The restaurant has your order and will confirm it shortly.")).toBeVisible({ timeout: 15_000 });
    await page.getByRole("button", { name: "Order more" }).click();
    await expect(page.getByRole("button", { name: "Your order (0)" })).toBeVisible();
    expect(sent).toHaveLength(1);
  });

  test("a first read that fails is asked again, and an order already sent is followed meanwhile", async ({ page }) => {
    await serve(page, []);
    await page.route(`${ORIGIN}/v1/qr/order_status/stream?*`, (route) => route.fulfill({ status: 429, json: {} }));
    await page.route(`${ORIGIN}/v1/qr/order_status?*`, (route) =>
      route.fulfill({ json: { stage: "GUEST_ORDER_STAGE_RECEIVED", ended: false, poll_secs: 1 } }),
    );
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await page.getByRole("button", { name: "Send order" }).click();
    await expect(page.getByText("The restaurant has your order")).toBeVisible();
    let failing = true;
    await page.route(`${ORIGIN}/v1/qr/menu?*`, (route) => (failing ? route.abort() : route.fallback()));
    await page.reload();
    await expect(page.getByText("The restaurant has your order")).toBeVisible();
    await expect(page.getByRole("heading", { name: "Menu" })).toHaveCount(0);
    failing = false;
    await expect(page.getByRole("heading", { name: "Menu" })).toBeVisible({ timeout: 15_000 });
  });

  const BUSY = { en: "The restaurant is busy right now.", vi: "Nhà hàng đang bận.", ja: "ただいま混み合っております。" };
  const busy = (seconds) => ({
    status: 429,
    headers: { "retry-after": String(seconds) },
    json: { error: { code: 429, status: "RESOURCE_EXHAUSTED" } },
  });

  test("a menu read turned away as busy says so, and waits as long as it was asked to", async ({ page }) => {
    await serve(page, []);
    const reads = [];
    await page.route(`${ORIGIN}/v1/qr/menu?*`, (route) => {
      reads.push(Date.now());
      return reads.length === 1 ? route.fulfill(busy(5)) : route.fallback();
    });
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    // Said as how things stand, not as a failure.
    await expect(page.getByRole("status").filter({ hasText: BUSY.en })).toBeVisible();
    await expect(page.getByRole("alert")).toHaveCount(0);
    // A page shown again does not ask before the wait is over.
    await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
    await page.waitForTimeout(1_000);
    expect(reads).toHaveLength(1);
    await expect(page.getByRole("heading", { name: "Menu" })).toBeVisible({ timeout: 10_000 });
    expect(reads).toHaveLength(2);
    expect(reads[1] - reads[0]).toBeGreaterThanOrEqual(4_900);
  });

  test("another language asked for while the shop is busy is read once the wait is over", async ({ page }) => {
    let turnedAway = false;
    const asked = [];
    await serve(page, []);
    await page.route(`${ORIGIN}/v1/qr/menu?*`, (route) => {
      asked.push(new URL(route.request().url()).searchParams.get("lang"));
      return turnedAway ? route.fulfill(busy(3)) : route.fallback();
    });
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await expect(page.getByRole("heading", { name: "Menu" })).toBeVisible();
    turnedAway = true;
    await page.getByRole("button", { name: "Tiếng Việt", exact: true }).click();
    await expect.poll(() => asked.length).toBe(2);
    turnedAway = false;
    // The menu on screen stays until the one asked for is read.
    await expect(page.locator(".item", { hasText: "Demo Pizza A" })).toBeVisible();
    await expect(page.locator(".item", { hasText: "Bánh Demo A" })).toBeVisible({ timeout: 10_000 });
    expect(asked).toEqual(["en-US", "vi", "vi"]);
  });

  test("an order turned away as busy is kept, held for the wait, and sent once when the guest sends it again", async ({ page }) => {
    const orders = [];
    const sent = [];
    await serve(page, orders);
    await page.route(`${ORIGIN}/v1/qr/orders`, (route) => {
      sent.push({ at: Date.now(), reference: route.request().postDataJSON().external_reference });
      return sent.length === 1 ? route.fulfill(busy(4)) : route.fallback();
    });
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    const send = page.getByRole("button", { name: "Send order" });
    await send.click();
    const said = page.getByRole("status").filter({ hasText: BUSY.en });
    await expect(said).toBeVisible();
    await expect(page.getByRole("alert")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Your order (1)" })).toBeVisible();
    // A tap during the wait sends nothing, and the page sends nothing by itself when it is over.
    await expect(send).toHaveAttribute("aria-disabled", "true");
    await send.click({ force: true });
    await expect(said).toHaveCount(0, { timeout: 10_000 });
    expect(Date.now() - sent[0].at).toBeGreaterThanOrEqual(3_900);
    await expect(send).toHaveAttribute("aria-disabled", "false");
    expect(sent).toHaveLength(1);
    await send.click();
    await expect(page.getByText("Your order is sent.")).toBeVisible();
    expect(sent).toHaveLength(2);
    expect(sent[1].reference).toBe(sent[0].reference);
    expect(orders).toHaveLength(1);
  });

  for (const language of ["vi", "ja"]) {
    test(`a busy shop is said in the words of a browser in ${language}`, async ({ browser }) => {
      const context = await browser.newContext({ locale: language });
      try {
        const page = await context.newPage();
        await serve(page, []);
        await page.route(`${ORIGIN}/v1/qr/menu?*`, (route) => route.fulfill(busy(60)));
        await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
        await expect(page.getByRole("status").filter({ hasText: BUSY[language] })).toBeVisible();
      } finally {
        await context.close();
      }
    });
  }

  test("a browser without crypto.randomUUID still sends, and the pressed language looks pressed", async ({ page }) => {
    await page.addInitScript(() => {
      Object.defineProperty(Crypto.prototype, "randomUUID", { value: undefined, configurable: true });
    });
    const orders = [];
    await serve(page, orders);
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    const pressed = page.getByRole("button", { name: "English", exact: true });
    const other = page.getByRole("button", { name: "Tiếng Việt", exact: true });
    const background = (locator) => locator.evaluate((node) => getComputedStyle(node).backgroundColor);
    expect(await background(pressed)).not.toBe(await background(other));
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    // The whole row of a choice is its label: a tap at its far end chooses it.
    const row = page.locator(".choices label", { hasText: "Extra cheese" });
    const box = await row.boundingBox();
    await page.mouse.click(box.x + box.width - 4, box.y + box.height / 2);
    await expect(page.getByLabel(/Extra cheese/)).toBeChecked();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await page.getByRole("button", { name: "Send order" }).click();
    await expect(page.getByText("Your order is sent.")).toBeVisible();
    expect(orders[0].external_reference).toMatch(/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/);
  });

  test("a dish sold out at the till greys out without a reload, and a line for it holds the send", async ({ page }) => {
    // ADR-0316 decision 4: the page re-reads the menu every `refresh_secs`.
    let pizzaAvailable = true;
    await serve(page, [], (language) => {
      const answer = { ...menu(language), refresh_secs: 1 };
      answer.items = answer.items.map((item) => (item.menu_item_id === PIZZA ? { ...item, available: pizzaAvailable } : item));
      return answer;
    });
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await expect(page.getByRole("button", { name: "Send order" })).toBeEnabled();

    pizzaAvailable = false;
    const pizza = page.locator(".item", { hasText: "Demo Pizza A" });
    await expect(pizza.getByRole("button", { name: "Add" })).toBeDisabled({ timeout: 5_000 });
    await expect(pizza).toContainText("Sold out");
    await openOrder(page);
    await expect(page.getByText("1 × Demo Pizza A — Sold out")).toBeVisible();
    await expect(page.getByText("Something in your order has just sold out.")).toBeVisible();
    await expect(page.getByRole("button", { name: "Send order" })).toBeDisabled();

    await page.getByRole("button", { name: "One fewer Demo Pizza A" }).click();
    await expect(page.getByText("Something in your order has just sold out.")).toHaveCount(0);
    await expect(page.getByText("Nothing in your order yet.")).toBeVisible();
  });

  test("failed re-reads back off, say the menu may be stale after three, and a shown page reads at once", async ({ page }) => {
    // ADR-0324 decision 6: refresh_secs × 2ⁿ with jitter, a stale notice after three failures in a
    // row, sending still possible, and a re-read as soon as the page is shown again.
    let failing = false;
    const failed = [];
    await serve(page, [], (language) => ({ ...menu(language), refresh_secs: 1 }));
    await page.route(`${ORIGIN}/v1/qr/menu?*`, (route) => {
      if (!failing) return route.fallback();
      failed.push(Date.now());
      return route.fulfill({ status: 503, json: { error: { code: 503, status: "UNAVAILABLE" } } });
    });
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    failing = true;
    const notice = page.getByText("The menu may be out of date.");
    await expect(notice).toBeVisible({ timeout: 15_000 });
    expect(failed.length).toBe(3);
    // 1 s, then about 2 s, then about 4 s: each wait is longer than the one before.
    expect(failed[2] - failed[1]).toBeGreaterThan(failed[1] - failed[0]);
    expect(failed[1] - failed[0]).toBeGreaterThan(1_500);
    await expect(page.getByRole("button", { name: "Send order" })).toBeEnabled();
    // Shown again: one read now, not after the backoff's 8 s, and the notice goes with its success.
    failing = false;
    await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
    await expect(notice).toHaveCount(0, { timeout: 2_000 });
  });

  test("after sending, a guest follows the order to the kitchen, by stream and then by reads", async ({ page }) => {
    // ADR-0317: the stream answers first; when it closes the page reads the status instead.
    const orders = [];
    let reads = 0;
    let streams = 0;
    await serve(page, orders);
    await page.route(`${ORIGIN}/v1/qr/order_status/stream?*`, (route) => {
      streams += 1;
      const url = new URL(route.request().url());
      expect(url.searchParams.get("reference")).toBe(orders[0].external_reference);
      return route.fulfill({
        status: 200,
        headers: { "content-type": "text/event-stream", "content-security-policy": POLICY },
        body: `event: status\ndata: ${JSON.stringify({ stage: "GUEST_ORDER_STAGE_RECEIVED", ended: false, poll_secs: 1 })}\n\n`,
      });
    });
    await page.route(`${ORIGIN}/v1/qr/order_status?*`, (route) => {
      reads += 1;
      expect(route.request().headers()["pos-table-token"]).toBe(TOKEN);
      expect(new URL(route.request().url()).searchParams.has("table_token")).toBe(false);
      // The first read still finds it waiting; the next finds it in the kitchen.
      const stage = reads === 1 ? "GUEST_ORDER_STAGE_RECEIVED" : "GUEST_ORDER_STAGE_SENT_TO_KITCHEN";
      return route.fulfill({ json: { stage, ended: reads > 1, poll_secs: 1 } });
    });
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await page.getByRole("button", { name: "Send order" }).click();
    await expect(page.getByText("The restaurant has your order and will confirm it shortly.")).toBeVisible();
    await expect(page.getByText("Your order is with the kitchen.")).toBeVisible({ timeout: 5_000 });
    expect(streams).toBe(1);
    expect(reads).toBe(2);
    // It stays on the menu after the guest orders more.
    await page.getByRole("button", { name: "Order more" }).click();
    await expect(page.getByText("Your order is with the kitchen.")).toBeVisible();
    await expect(page.getByRole("heading", { name: "Menu" })).toBeVisible();
  });

  test("a refused order shows the store's reason, and a busy stream falls back to reads", async ({ page }) => {
    await serve(page, []);
    await page.route(`${ORIGIN}/v1/qr/order_status/stream?*`, (route) =>
      route.fulfill({ status: 429, json: { error: { code: 429, status: "RESOURCE_EXHAUSTED" }, retry_secs: 1 } }),
    );
    await page.route(`${ORIGIN}/v1/qr/order_status?*`, (route) =>
      route.fulfill({ json: { stage: "GUEST_ORDER_STAGE_REFUSED", reason: "Kitchen closed", ended: true, poll_secs: 1 } }),
    );
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await page.getByRole("button", { name: "Send order" }).click();
    await expect(page.getByText("The restaurant could not take your order.")).toBeVisible({ timeout: 5_000 });
    await expect(page.getByText("Reason: Kitchen closed")).toBeVisible();
    // A reload keeps following the order this tab sent.
    await page.reload();
    await expect(page.getByText("Reason: Kitchen closed")).toBeVisible({ timeout: 5_000 });
  });

  test("money is written from the integer's digits, and a line stops at the bound the menu says", async ({ page }) => {
    // A store that publishes no format: the currency's ISO code before the amount, two decimals
    // from the published exponent, and no division anywhere.
    await serve(page, [], (language) => {
      const answer = menu(language);
      delete answer.number_format;
      answer.currency_exponent = 2;
      answer.limits = { max_lines: 30, max_line_quantity: 2 };
      answer.items = answer.items.map((item) => ({ ...item, unit_price: { currency_code: "USD", amount_minor: 123456 } }));
      return answer;
    });
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await expect(page.locator(".item", { hasText: "Demo Pizza A" })).toContainText("USD 1,234.56");
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await openOrder(page);
    await page.getByRole("button", { name: "One more Demo Pizza A" }).click();
    await expect(page.getByText("2 × Demo Pizza A")).toBeVisible();
    await expect(page.getByRole("button", { name: "One more Demo Pizza A" })).toBeDisabled();
    await expect(page.getByText("Estimated total: USD 2,469.12")).toBeVisible();
  });

  test("adding a dish updates that dish's count in place, and an unchanged re-read repaints nothing", async ({ page }) => {
    // ADR-0324 decision 1: independent regions with keyed updates, not a rebuilt document.
    let reads = 0;
    await serve(page, [], (language) => {
      reads += 1;
      return { ...menu(language), refresh_secs: 1 };
    });
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    const pizza = page.locator(".item", { hasText: "Demo Pizza A" });
    await pizza.evaluate((row) => {
      row.dataset.kept = "yes";
    });
    await pizza.getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await expect(page.locator('.item[data-kept="yes"]')).toContainText("1 in your order");
    await expect(page.getByRole("button", { name: "Your order (1)" })).toBeVisible();
    // The same menu read again changes nothing on screen: the marked row is the one first drawn.
    await expect.poll(() => reads, { timeout: 5_000 }).toBeGreaterThan(2);
    await expect(page.locator('.item[data-kept="yes"]')).toHaveCount(1);
  });

  test("dishes sit under sticky category chips, a search finds one, and the order opens as a sheet from the bar", async ({ page }) => {
    // Step 5.3 under the visibility invariant (DS-22): each tapped control is fully on screen before
    // the tap, its result is in view after, and the open sheet is wholly on screen.
    const PIZZAS = "01J00000000000000000000CA1";
    const DRINKS = "01J00000000000000000000CA2";
    await serve(page, [], (language) => {
      const answer = menu(language);
      const filler = Array.from({ length: 30 }, (_, at) => ({ ...answer.items[2], menu_item_id: `01J0000000000000000000F${String(at).padStart(3, "0")}`, name: `Demo Dish ${at}`, available: true }));
      const drink = (item) => ({ ...item, display_category_id: DRINKS });
      answer.items = [{ ...answer.items[0], display_category_id: PIZZAS }, answer.items[1], ...filler.map(drink), drink({ ...answer.items[2], available: true })];
      answer.categories = [
        { display_category_id: PIZZAS, name: "Demo Pizzas" },
        { display_category_id: DRINKS, name: "Demo Drinks" },
        { display_category_id: "01J00000000000000000000CA3", name: "Demo Empty" },
      ];
      return answer;
    });
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    const chips = page.locator(".find nav a");
    await expect(chips).toHaveText(["Demo Pizzas", "Demo Drinks"]);

    // A chip brings its category's heading into view, and the chips stay on screen above it.
    await expectReachable(chips.nth(1), "the Drinks chip");
    await chips.nth(1).click();
    await expectResultInView(page, ["#c-" + DRINKS], "after the Drinks chip", "first");
    await expectReachable(chips.nth(1), "the Drinks chip, after the scroll");

    // A search hides the rows that do not match, and says when none does.
    await page.getByRole("searchbox", { name: "Search the menu" }).fill("tea");
    await expect(page.locator(".item").filter({ visible: true })).toHaveText([/Demo Tea B/]);
    await expect(page.getByRole("heading", { name: "Demo Drinks" })).toBeHidden();
    await page.getByRole("searchbox", { name: "Search the menu" }).fill("no such dish");
    await expect(page.getByText("No dish matches.")).toBeVisible();
    await page.getByRole("searchbox", { name: "Search the menu" }).fill("");

    // Adding a dish: the row lights up and keeps its count, the bar's polite count moves.
    const tea = page.locator(".item", { hasText: "Demo Tea B" });
    await tea.scrollIntoViewIfNeeded();
    const add = tea.getByRole("button", { name: "Add" });
    await expectReachable(add, "Add on a dish");
    await add.click();
    await expect(tea).toHaveClass(/added/);
    await expectResultInView(page, ['.item:has-text("Demo Tea B")'], "after Add");
    const count = page.locator(".bar .count");
    await expect(count).toHaveText("Your order (1)");
    await expect(count).toHaveAttribute("aria-live", "polite");
    await expect(count).toHaveClass(/added/);

    // The order opens as a sheet above the bar; Send and the total stay in reach under it.
    await expectReachable(count, "the order count");
    await count.click();
    await expect(count).toHaveAttribute("aria-expanded", "true");
    await expect(page.getByText("1 × Demo Tea B")).toBeVisible();
    await expectDialogsInView(page);
    await expectReachable(page.getByRole("button", { name: "Send order" }), "Send, with the sheet open");
    await page.locator("#sheet").getByRole("button", { name: "Close" }).click();
    await expect(page.locator("#sheet")).toBeHidden();
    await expect(count).toHaveAttribute("aria-expanded", "false");
  });

  test("a guest who orders by keyboard keeps the focus, from a dish's choices to the sent order and back", async ({ page }) => {
    // WCAG 2.4.3: a control that goes from the screen hands the focus on.
    await serve(page, []);
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    const add = page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" });
    const choice = page.getByRole("checkbox", { name: /Extra cheese/ });
    await add.press("Enter");
    await expect(choice).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(choice).toHaveCount(0);
    await expect(add).toBeFocused();
    await add.press("Enter");
    await page.keyboard.press("Space");
    await page.locator(".choices").getByRole("button", { name: "Add" }).press("Enter");
    await expect(add).toBeFocused();

    // The order opens on its heading; Escape closes it, also when the focus has moved on to the menu.
    const count = page.locator(".bar .count");
    const sheet = page.locator("#sheet");
    const heading = sheet.getByRole("heading", { name: "Your order" });
    await count.press("Enter");
    await expect(heading).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(sheet).toBeHidden();
    await expect(count).toBeFocused();
    await count.press("Enter");
    await add.focus();
    await page.keyboard.press("Escape");
    await expect(sheet).toBeHidden();
    await expect(count).toHaveAttribute("aria-expanded", "false");
    await expect(add).toBeFocused();

    // Taking off the last line removes the button that did it.
    await count.press("Enter");
    await page.getByRole("button", { name: "One fewer Demo Pizza A" }).press("Enter");
    await expect(heading).toBeFocused();
    await page.keyboard.press("Escape");
    await add.press("Enter");
    await page.locator(".choices").getByRole("button", { name: "Add" }).press("Enter");

    await page.getByRole("button", { name: "Send order" }).press("Enter");
    await expect(page.getByText("Your order is sent.")).toBeFocused();
    await page.getByRole("button", { name: "Order more" }).press("Enter");
    await expect(page.getByRole("heading", { name: "Menu" })).toBeFocused();
  });

  test("a refused send leaves the focus on Send, or on the order when a sold-out line holds it", async ({ page }) => {
    let pizzaAvailable = true;
    await serve(page, [], (language) => {
      const answer = menu(language);
      answer.items = answer.items.map((item) => (item.menu_item_id === PIZZA ? { ...item, available: pizzaAvailable } : item));
      return answer;
    });
    await page.route(`${ORIGIN}/v1/qr/orders`, (route) =>
      route.fulfill({ status: 400, json: { error: { code: 400, status: "FAILED_PRECONDITION", message: "menu item is not available right now" } } }),
    );
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    const send = page.getByRole("button", { name: "Send order" });
    await send.press("Enter");
    await expect(page.getByRole("alert")).toBeVisible();
    await expect(send).toBeFocused();
    pizzaAvailable = false;
    await send.press("Enter");
    await expect(page.getByRole("alert")).toHaveText(/Demo Pizza A has just sold out/);
    await expect(page.locator(".bar .count")).toBeFocused();
  });

  test("the bar never covers a focused control, and what says a dish is sold out can be read", async ({ page }) => {
    await page.setViewportSize({ width: 390, height: 640 });
    await serve(page, [], (language) => {
      const answer = menu(language);
      const filler = Array.from({ length: 30 }, (_, at) => ({ ...answer.items[1], menu_item_id: `01J0000000000000000000F${String(at).padStart(3, "0")}`, name: `Demo Dish ${at}` }));
      return { ...answer, items: [...answer.items, ...filler] };
    });
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    // WCAG 2.4.11, down the list by keyboard and back up.
    const search = page.getByRole("searchbox", { name: "Search the menu" });
    await search.focus();
    for (const key of ["Tab", "Shift+Tab"]) {
      for (let at = 0; at < 14; at += 1) {
        await page.keyboard.press(key);
        await expectReachable(page.locator(":focus"), `the control ${key} reached`);
      }
    }
    // WCAG 1.4.3 and 1.4.11, in both schemes, from the colours as painted.
    for (const colorScheme of ["light", "dark"]) {
      await page.emulateMedia({ colorScheme });
      const seen = await page.evaluate(() => {
        const canvas = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
        const luminance = (colour) => {
          canvas.fillStyle = colour;
          canvas.fillRect(0, 0, 1, 1);
          const [r, g, b] = [...canvas.getImageData(0, 0, 1, 1).data].map((byte) => (byte / 255 <= 0.04045 ? byte / 255 / 12.92 : ((byte / 255 + 0.055) / 1.055) ** 2.4));
          return 0.2126 * r + 0.7152 * g + 0.0722 * b;
        };
        const ratio = (a, b) => (Math.max(luminance(a), luminance(b)) + 0.05) / (Math.min(luminance(a), luminance(b)) + 0.05);
        const surface = getComputedStyle(document.body).backgroundColor;
        const soldOut = [...document.querySelectorAll(".item span")].find((span) => span.textContent === "Sold out");
        const row = soldOut.closest(".item");
        return {
          opacity: getComputedStyle(row).opacity,
          soldOut: ratio(getComputedStyle(soldOut).color, surface),
          name: ratio(getComputedStyle(row.firstChild).color, surface),
          field: ratio(getComputedStyle(document.querySelector("input[type=search]")).borderTopColor, surface),
        };
      });
      expect(seen.opacity).toBe("1");
      expect(seen.soldOut).toBeGreaterThanOrEqual(4.5);
      expect(seen.name).toBeGreaterThanOrEqual(4.5);
      expect(seen.field).toBeGreaterThanOrEqual(3);
    }
  });

  // ADR-0330 decision 6: at a store address the cloud has drawn the menu; the page keeps it until the
  // table's own read, adopts the same menu without redrawing a node, and redraws a different one.
  for (const [tag, same] of [['"drawn-tag"', true], ['"another-tag"', false]]) {
    test(`a menu the cloud drew is ${same ? "adopted, not redrawn" : "redrawn when the read differs"}`, async ({ page }) => {
      const row = (id, name, price, sold) =>
        `<div class="item" aria-disabled="${sold}" data-menu-item-id="${id}"><span>${name}</span><span class="muted"></span>` +
        `<span class="muted">${price}</span><button data-focus="add:${id}" aria-label="Add: ${name}" disabled>Add</button></div>`;
      const region =
        '<h1>Menu</h1><div class="find"><input type="search" data-focus="search" aria-label="Search the menu" placeholder="Search the menu"></div>' +
        row(PIZZA, "Demo Pizza A", "150.000₫", false) + row(TEA, "Demo Tea B", "Sold out", true) +
        '<p class="muted" role="status" hidden>No dish matches.</p>';
      const drawn = shell().replace(
        '<section id="menu"></section>',
        `<section id="menu" data-menu-tag="&quot;drawn-tag&quot;" data-menu-language="en">${region}</section>`,
      );
      let answer;
      const answered = new Promise((resolve) => (answer = resolve));
      await page.route(`${ORIGIN}/**`, async (route) => {
        const url = new URL(route.request().url());
        const file = FILES[url.pathname];
        if (url.pathname === "/qr/s/01J00000000000000000000T01.01J00000000000000000000S01.abc/") {
          return route.fulfill({ status: 200, headers: { "content-type": "text/html", "content-security-policy": POLICY }, body: drawn });
        }
        if (file) {
          return route.fulfill({ status: 200, headers: { "content-type": file[1], "content-security-policy": POLICY }, body: readFileSync(join(GUEST, file[0])) });
        }
        if (url.pathname === "/v1/qr/menu") {
          expect(url.searchParams.get("lang")).toBe("en");
          await answered;
          return route.fulfill({ headers: { etag: tag }, json: menu("en") });
        }
        return route.fulfill({ status: 404, body: "" });
      });
      await page.goto(`${ORIGIN}/qr/s/01J00000000000000000000T01.01J00000000000000000000S01.abc/#t=${TOKEN}`);
      const pizza = page.locator(".item", { hasText: "Demo Pizza A" });
      await expect(pizza).toContainText("150.000₫");
      await expect(pizza.getByRole("button", { name: "Add" })).toBeDisabled();
      await page.evaluate(() => {
        window.drawnRow = document.querySelector(".item");
      });
      answer();
      await expect(pizza.getByRole("button", { name: "Add" })).toBeEnabled();
      expect(await page.evaluate(() => window.drawnRow === document.querySelector(".item"))).toBe(same);
      await pizza.getByRole("button", { name: "Add" }).click();
      await page.locator(".choices button.primary").click();
      await expect(page.locator(".bar .count")).toHaveText("Your order (1)");
    });
  }

  test("a menu with nothing a table can order says so, and draws nothing stray", async ({ page }) => {
    await serve(page, [], (language) => ({ language, languages: ["en", "vi"], items: [], modifier_groups: [] }));
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await expect(page.getByText("Nothing can be ordered from the table right now.")).toBeVisible();
    await expect(page.locator("main")).not.toContainText("null");
    await expect(page.getByRole("button", { name: "Send order" })).toBeDisabled();
  });

  test("a guest switches the menu's language, and a page with no table code says so", async ({ page }) => {
    await serve(page, []);
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await page.getByRole("button", { name: "Tiếng Việt", exact: true }).click();
    await expect(page.getByText("Bánh Demo A")).toBeVisible();
    // The page's own words follow the menu's language.
    await expect(page.getByRole("heading", { name: "Thực đơn" })).toBeVisible();

    await page.goto(`${ORIGIN}/qr/`);
    await page.reload();
    await expect(page.getByText("This table code is not recognised.")).toBeVisible();
  });
});

// The guest page's walk (ADR-0383), on the phone it is made for.
test.describe("guest page as drawn", () => {
  test.use({ locale: "en-US", viewport: { width: 390, height: 844 } });

  test("no state of the guest page has a fault axe-core or our own checks can name", async ({ page }) => {
    const walk = await walkOf(page);
    await serve(page, []);
    let refused = true;
    await page.route(`${ORIGIN}/v1/qr/orders`, (route) => (refused ? route.fulfill({ status: 409, json: {} }) : route.fallback()));
    await page.goto(`${ORIGIN}/qr/#t=${TOKEN}`);
    await walk.check("the menu", ".item");
    await page.locator(".item", { hasText: "Demo Pizza A" }).getByRole("button", { name: "Add" }).click();
    await walk.check("a dish's choices", ".choices");
    await page.locator(".choices").getByRole("button", { name: "Add" }).click();
    await openOrder(page);
    await walk.check("the order", "#sheet .line");
    await page.getByRole("button", { name: "Send order" }).click();
    await walk.check("a refused order", '[role="alert"]');
    refused = false;
    await page.getByRole("button", { name: "Send order" }).click();
    await walk.check("the order sent", "text=Your order is sent.");
    await page.goto(`${ORIGIN}/qr/`);
    await walk.check("no table code", '[role="alert"], .error');
    walk.end();
  });
});
