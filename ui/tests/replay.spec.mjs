// The browser half of the step gate: walk each declared flow in a real browser, against a real edge.
//
// [ADR-0109](../../docs/adr/0109-counting-the-taps-an-operator-makes.md) decided **replay, not
// search**: this does not try to discover the cheapest path through the UI. It clicks exactly the
// taps `scripts/step-tasks.mjs` names, in order, and asserts the flow reaches its stated outcome.
//
// That shape is what catches the hole the static gate cannot see. Insert a required confirmation
// into the pay flow and the declared three taps no longer end in a paid bill — the third tap lands
// on a dialog instead of on the money — so this goes red **with the declaration untouched**.
//
// # The rules it follows
//
// * **Each step's element is `[data-step="<action>"]`, first match.** `setTip` and `setTender` sit on
//   repeated elements (a row of tip keys, a row of note keys), so "first" is a rule rather than a
//   discovery: the first tip key is the smallest, and the first tender key is the smallest pile. On
//   the pay screen **Exact**, the sale plus any tip, takes the cash in its one tap (ADR-0321
//   decision 8, ADR-0336), so it is a step of its own, `payExact`, not a `setTender`.
//   Both are legitimate operator choices, and picking by position keeps the harness from encoding a
//   second opinion about what the operator would do.
// * **Between taps the URL must match the step's declared `route`.** A flow that quietly navigates
//   somewhere else is a flow the map describes wrongly, even if every tap still lands.
// * **A precondition is not a tap.** Seating a table before the "add an item" flow, or typing a
//   float before the shift opens, is setup — the budget counts taps from the role's home screen with
//   the flow already available. Preconditions live in `PRECONDITIONS` below, keyed by task, and are
//   deliberately not in the declaration: they are how the harness reaches the starting line, not
//   part of the map.
// * **A skipped flow says why, and the set is checked.** Two void tasks and the discount cannot run:
//   the manager's badge and PIN are typed into fields that appear mid-flow, and this harness types
//   only in a precondition — before the first tap. Each carries `unreplayable` in the declaration,
//   and the last test in this file asserts the skipped set is exactly that set — so coverage cannot
//   quietly shrink by one flow at a time. (The three counter charges used to be skipped too, because
//   a counter order could only arrive over a relay the example does not run; since the counter
//   starts its own orders (ADR-0146), each sets one up as a cashier would.)

import { readFileSync } from "node:fs";

import { expect, test as base } from "@playwright/test";

import { TASKS } from "../scripts/step-tasks.mjs";
import { freePort, startEdge } from "./edge.mjs";
import { becomeAKiosk } from "./kiosk-device.mjs";
import { watchPolicy } from "./policy.mjs";

/**
 * A stub that forwards to the edge can still be running when its test's `finally` stops that edge:
 * the till's own reads do not stop with the test's last step. The forward then meets a closed
 * port, and the stub would throw that as the test's error. Answer it as what it is, a refused
 * connection, which is what the till would have met with no stub at all. Only a refused
 * connection is answered this way; any other error a stub throws still fails its test, and an
 * edge that dies while a test is running still fails the steps that need it.
 */
const test = base.extend({
  page: async ({ page }, use) => {
    const route = page.route.bind(page);
    const unroute = page.unroute.bind(page);
    // A test that takes off one handler names the one it gave, so each is mapped to its wrapper.
    const wrapped = new Map();
    page.route = (url, handler, options) => {
      const wrapper = async (intercepted, request) => {
        try {
          await handler(intercepted, request);
        } catch (error) {
          if (!String(error?.message ?? error).includes("ECONNREFUSED")) throw error;
          await intercepted.abort("connectionrefused").catch(() => {});
        }
      };
      wrapped.set(handler, wrapper);
      return route(url, wrapper, options);
    };
    page.unroute = (url, handler) =>
      handler === undefined ? unroute(url) : unroute(url, wrapped.get(handler) ?? handler);
    const nothingRefused = watchPolicy(page);
    await use(page);
    nothingRefused();
  },
});

/**
 * The edge's whole answer to an intercepted request, for a stub that rewrites it. The till names
 * the tag of the copy it keeps (ADR-0173), and the edge answers a tag it recognises with a `304`
 * and no body to rewrite, so the stub asks without one.
 */
async function fetchWhole(route) {
  const headers = { ...route.request().headers() };
  delete headers["if-none-match"];
  return route.fetch({ headers });
}

/**
 * Holds `pattern`'s POST until the test calls `release()`, so "while the request is out" is a moment
 * the test acts in rather than a race against a timer it has to win on a slow machine.
 *
 * With `reachEdge`, the request goes to the edge at once and only its answer is held: the edge has
 * committed, and its live-link event is on its way, before the till hears the answer. Without it,
 * the request itself waits, so neither the answer nor the event exists yet. `sent` resolves once
 * the request has reached that point.
 */
async function holdPost(page, pattern, { reachEdge = false } = {}) {
  let release = () => {};
  const released = new Promise((resolve) => {
    release = resolve;
  });
  let reached = () => {};
  const sent = new Promise((resolve) => {
    reached = resolve;
  });
  await page.route(pattern, async (route) => {
    if (route.request().method() !== "POST") {
      await route.continue();
      return;
    }
    if (reachEdge) {
      const response = await fetchWhole(route);
      reached();
      await released;
      await route.fulfill({ response });
    } else {
      reached();
      await released;
      await route.continue();
    }
  });
  return { release, sent };
}

/** A declared route as a regular expression: `:param` matches one path segment. */
function routePattern(route) {
  const escaped = route.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`^${escaped.replace(/:[A-Za-z]+/g, "[^/]+")}$`);
}

/**
 * Waits until the browser is on `route`, and says which flow expected it if it never gets there.
 *
 * Waits rather than reads: a tap posts to the edge and navigates when the answer lands, so a bare
 * read of the URL races the flow it is measuring and would fail whichever tap happened to be slow.
 */
async function expectRoute(page, route, description) {
  const pattern = routePattern(route);
  try {
    await page.waitForURL((url) => pattern.test(url.pathname));
  } catch {
    throw new Error(
      `${description} is declared on ${route}, and the flow is on ${new URL(page.url()).pathname}`,
    );
  }
}

/** Redeems the pairing code the edge minted, exactly as a device does (ADR-0030, ADR-0084). */
async function pair(page, edge) {
  await page.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
  await page.locator("#pair-submit").click();
  await expect(page).toHaveURL(/\/signin$/);
}

/** Signs the demo employee in, leaving the browser on the floor. */
async function signIn(page, edge) {
  await page.locator("#signin-code").fill(edge.staffCode);
  await page.locator("#signin-pin").fill(edge.staffPin);
  await page.locator('[data-step="submit"]').click();
  await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
}

/**
 * Moves to another screen the way an operator does: the status bar's own link.
 *
 * Not `page.goto`, which is a full page load. The kitchen and pass screens draw the fired lines this
 * browser session knows about — a reload empties that projection, and the harness would be asserting
 * against a blank board rather than against the flow. Clicking the link keeps the session, which is
 * also what the operator's tap does.
 */
/**
 * Waits until the till has loaded the store, after a reload or on a fresh page. The screen drawn
 * before the store's load starts is replaced while the load runs (`StoreGate`), and anything typed
 * into it goes with it: on a loaded machine a search typed straight after a reload was cleared.
 */
async function untilStoreLoaded(page) {
  await expect(page.locator('main[data-store="loaded"]')).toHaveCount(1);
}

async function navigateTo(page, path) {
  await page.locator(`a[href="${path}"]`).first().click();
  await page.waitForURL((url) => url.pathname === path);
}

/**
 * Answers the guest count a free table's tap asks: the default package's flow makes it a step of
 * seating a dine-in table (ADR-0192), optional there, so the pad offers Skip as well.
 */
async function answerGuests(page, count = 2) {
  await page.locator('[data-outcome="guest-pad"] [data-step="seatWithGuests"]').nth(count - 1).click();
}

/** Seats the first table on the floor, two guests, and lands on its order screen. */
async function seatTable(page) {
  await expect(page.locator('[data-step="onCard"]').first()).toBeVisible();
  await page.locator('[data-step="onCard"]').first().click();
  await answerGuests(page);
  await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
}

/**
 * {@link seatTable}, and the store server's answer to it. For a test that then moves the page's clock: a
 * request still out when the clock passes its time limit is given up, and the till goes back to the floor.
 */
async function seatTableAnswered(page) {
  const answered = page.waitForResponse((response) => /\/api\/tables\/[^/]+\/seat$/.test(new URL(response.url()).pathname));
  await seatTable(page);
  await answered;
}

/** Starts a walk-in at the counter and lands on its order screen (ADR-0146). */
async function startWalkIn(page) {
  await navigateTo(page, "/counter");
  await page.locator('[data-step="newOrder"]').click();
  await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
}

/** A walk-in with one line sent to the kitchen, back on the counter list waiting to be charged. */
async function aWalkInToCharge(page) {
  await startWalkIn(page);
  await addItem(page);
  await sendOrder(page);
  await page.locator('a[href="/counter"]').first().click();
  await page.waitForURL((url) => url.pathname === "/counter");
  await expect(page.locator('[data-step="charge"]').first()).toBeVisible();
}

/**
 * Waits for a line to be on the order. On a tablet the bill waits at the bottom of the screen until
 * it is tapped (`docs/ui-ux.md` §1 principle 9), so the line is on the page without being on screen
 * and the bar that counts it is what shows; everywhere else the line itself shows.
 */
async function expectLineAdded(page) {
  await expectOnTheBill(page, "line-added");
}

/**
 * Waits for an outcome a line shows: on screen where the bill is a column, and on the page, with
 * the bar that counts the bill showing, where the bill waits behind its bar (ADR-0312).
 */
async function expectOnTheBill(page, outcome) {
  await expect(page.locator(`[data-outcome="${outcome}"]`).first()).toBeAttached();
  await expect(
    page
      .locator(`[data-outcome="${outcome}"], [data-outcome="bill-bar"]`)
      .filter({ visible: true })
      .first(),
  ).toBeVisible();
}

/** Adds the first item on the order screen's menu. */
async function addItem(page) {
  await page.locator('[data-step="onItem"]').first().click();
  await expectLineAdded(page);
}

/**
 * Adds the one item the store attaches a modifier group to, choosing a size on the way.
 *
 * Reached by typing rather than by position, for the same reason the declared flow does: the item
 * that asks a question is deliberately not first on the grid. The search is cleared afterwards so
 * the screen a flow continues on is the one it would be on anyway.
 */
async function addItemWithAChoice(page) {
  await page.locator("#menu-search").fill("margherita");
  await expect(page.locator('[data-step="onItem"]')).toHaveCount(1);
  await page.locator('[data-step="onItem"]').click();
  await page.locator('[data-step="chooseModifier"]').first().click();
  await page.locator('[data-step="confirmItem"]').click();
  await expect(page.locator('[data-outcome="line-modifiers"]').first()).toBeVisible();
  await page.locator("#menu-search").fill("");
}

/**
 * Adds the one item a search for `query` leaves on the grid, and clears the search again. By name
 * rather than by position, so a flow that needs two different lines gets two different lines.
 */
async function addByName(page, query) {
  await page.locator("#menu-search").fill(query);
  await expect(page.locator('[data-step="onItem"]')).toHaveCount(1);
  await page.locator('[data-step="onItem"]').click();
  await expectLineAdded(page);
  await page.locator("#menu-search").fill("");
}

/** Adds the demo store's starter (the salad), so a course has something waiting. */
async function addStarter(page) {
  await addByName(page, "salad");
}

/**
 * The pay screen's figure, the edge's `total_due`, is `amount` and on screen. Found by its mark
 * rather than by its text: the Exact key carries the same amount as its second line (`TenderKey`),
 * so the text alone names two elements, and the mark names the one that is the bill's figure.
 */
async function expectAmountDue(page, amount) {
  const due = page.locator('[data-outcome="amount-due"]');
  await expect(due).toHaveText(amount);
  await expect(due).toBeVisible();
}

/**
 * A table with a salad (97,900₫ with its tax) and an iced tea (43,450₫), on the pay screen with the
 * iced tea split off into a bill of its own — the guest who only had a drink.
 */
async function aTableWithTheDrinkSplitOff(page) {
  await seatTable(page);
  await addByName(page, "salad");
  await addByName(page, "iced");
  await sendThenTakePayment(page);
  await expectAmountDue(page, "VND 141,350");
  await page.locator('[data-step="splitByItem"]').click();
  await expect(page.locator('[data-step="splitOff"]')).toBeDisabled();
  await page.locator('[data-step="pickLine"]', { hasText: "Iced tea" }).click();
  await page.locator('[data-step="splitOff"]').click();
  await expect(page.locator('[data-outcome="bill-part"]')).toHaveText("For: 1 × Iced tea");
  await expectAmountDue(page, "VND 43,450");
}

/**
 * Sends the order's unsent lines to the kitchen — one button, whatever the line count — and waits
 * for the edge's answer. The lines show sent from the tap (ADR-0196), but the request leaves after
 * the frame that shows them (ADR-0208): a flow that reloads or leaves the page at once would race
 * the send, and a kitchen board loaded on its heels showed "Nothing firing" on CI.
 */
async function sendOrder(page) {
  // The send's own answer, not a note on screen: the writes-pending note is drawn only beside
  // Take payment, which a person without `billing.bill.open` never sees, so waiting for it to go
  // could pass before the request had even left.
  const answered = page.waitForResponse(
    (response) => response.request().method() === "POST" && /\/api\/orders\/[^/]+\/fire$/.test(new URL(response.url()).pathname),
  );
  await page.locator('[data-step="fireOrder"]').click();
  await expectOnTheBill(page, "line-fired");
  await answered;
  await expect(page.locator('[data-outcome="writes-pending"]')).toHaveCount(0);
}

/**
 * Takes payment the way a server does once the kitchen has the food: **Send** first when anything
 * is unsent, then **Take payment**. The till asks before it takes money for food the kitchen has not
 * been sent (pilot U1), and a test about paying is not a test about that question, so it sends
 * rather than answering it. The question has its own test.
 */
async function sendThenTakePayment(page) {
  // The till must be talking to its edge before the send is decided on. While its link is down the
  // status bar reads "Reconnecting…", the order screen does not offer Send, and a check made then
  // skipped the send: Take payment stayed on the table with the line "Not sent", and the pay screen
  // a test was about never opened. Waiting for the link, as a cashier would, is the precondition the
  // product itself has; nothing about paying is asserted any less.
  await expect(page.locator("[data-link]")).toHaveAttribute("data-link", "open");
  await expect(page.locator('[data-outcome="writes-pending"]')).toHaveCount(0);
  // Whether there is anything to send is read off the lines, which say it for as long as it is
  // true, and never off the Send button's state at one instant: the button is briefly disabled
  // while a line is still waiting for its event or the till is reading the store again after its
  // link came back, and a check that landed then skipped the send. Take payment then opened the
  // "send it first?" dialog instead of the pay screen. `sendOrder`'s click waits for the button.
  const unsent = page.locator('[data-outcome="line-unsent"], [data-outcome="line-sending"]');
  if ((await unsent.count()) > 0 && (await page.locator('[data-step="fireOrder"]').count()) > 0) {
    await sendOrder(page);
  }
  await page.locator('[data-step="takePayment"]').click();
  // The check above reads the lines at one instant, and a link that drops after it leaves a line the
  // till has not yet heard committed in neither state: the send is skipped, and Take payment asks
  // "send it first?" over a line still unsent. That question is the product's own guard, and a
  // cashier answers it with **Send and pay**, which sends the lines and goes on to the pay screen.
  // So the pay screen is reached either way and asserted, and the lines are sent either way.
  const sendFirst = page.locator('[data-outcome="send-first"]');
  await expect
    .poll(async () => (await sendFirst.isVisible()) || new URL(page.url()).pathname.endsWith("/pay"))
    .toBe(true);
  if (await sendFirst.isVisible()) {
    await page.locator('[data-step="sendAndPay"]').click();
  }
  await expect(page).toHaveURL(/\/pay$/);
}

/**
 * A table paid in exact cash, which leaves nothing to say, so the till is back on the floor under
 * its *Paid* toast (ADR-0339): the bill a guest asks for a copy of.
 */
async function aSettledTable(page) {
  await seatTable(page);
  await addItem(page);
  await sendThenTakePayment(page);
  await page.locator('[data-step="payExact"]').click();
  await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
}

/** Opens the cash shift with a float, so a count and a close have something to act on. */
async function openShift(page) {
  await navigateTo(page, "/shift");
  await page.locator("#float").fill("100000");
  await page.locator('[data-step="openShift"]').click();
  await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
}

// An open shift shows one card at a time (ux-store #17). Picks the count's or the handover's card
// where the screen offers a choice; a person who may use one card only is shown it without one.
async function pickShiftCard(page, step) {
  const tab = page.locator(`[data-step="${step}"]`);
  if ((await page.locator('[data-outcome="shift-cards"]').count()) > 0) {
    await tab.click();
  }
}
/** A walk-in on a store that sells the first dish of its book at a price typed for it. */
async function aWalkInWithAnOpenPrice(page) {
  await page.route("**/api/menu*", async (route) => {
    const response = await fetchWhole(route);
    const book = await response.json();
    const [item] = book.items;
    item.open_price = {
      minimum: { ...item.unit_price, amount_minor: 10_000 },
      maximum: { ...item.unit_price, amount_minor: 90_000 },
    };
    await route.fulfill({ response, json: book });
  });
  await page.reload();
  await startWalkIn(page);
}

/**
 * One guest order waiting for staff, on the queue's screen. The example edge has no cloud for a guest
 * to order through, so the queue and its two answers are the test's.
 */
async function aWaitingGuestOrder(page) {
  const money = (amount) => ({ amount_minor: amount, currency_code: "VND" });
  let orders = [
    {
      order_id: "01J0000000000000000000GUE1",
      table_id: "01J0000000000000000000TAB1",
      items: [{ display_name: "Iced tea", quantity: { milli: 1000 }, line_total: money(39_500) }],
      total: money(43_450),
    },
  ];
  const reasons = [{ reason_code_id: "01J00000000000000000REASON", code: "KITCHEN_CLOSED", display_name: "Kitchen closed" }];
  await page.route("**/api/orders/awaiting-confirmation", (route) => route.fulfill({ json: { orders, reject_reasons: reasons } }));
  await page.route(/\/api\/orders\/[^/]+\/(confirm|reject)$/, (route) => {
    orders = [];
    return route.fulfill({ status: 204 });
  });
  await navigateTo(page, "/guests");
}

// The demo store each flow runs on, where it is not the table-service one.
const STORES = {
  "Sell an item by its weight": "weighed",
  "Open a bar tab": "bar",
  "Pay a bar tab in exact cash": "bar",
  "Order one dish at the kiosk, to pay at the counter": "kiosk",
};

// How the harness reaches each flow's starting line. Every entry ends with the browser on the
// route the task's first step declares, with that tap available. A task with no entry starts on the
// floor, which is where signing in leaves the device. A flow that takes payment starts from an order
// the kitchen already has, because the till asks before taking money for unsent food (pilot U1).
const PRECONDITIONS = {
  "Add an item to an open order": seatTable,
  "Two of the same dish on one line": seatTable,
  // A counter order used to arrive only over the relay, which the on-fakes example does not run, so
  // the three counter charges were skipped. The counter now starts its own (ADR-0146), so each one
  // sets its order up the way a cashier would.
  "Start a counter order for a walk-in guest": (page) => navigateTo(page, "/counter"),
  "Add an item to a counter order": startWalkIn,
  "Charge a counter (takeaway) order in cash": aWalkInToCharge,
  "Charge a counter order by card": aWalkInToCharge,
  "Charge a counter order by QR transfer": aWalkInToCharge,
  "Charge a counter order in cash, taking a tip": aWalkInToCharge,
  "Change how many of a line": async (page) => {
    await seatTable(page);
    await addItem(page);
  },
  "Order an item for a particular seat": seatTable,
  "Mark an item sold out on every till": seatTable,
  "Move a table's guests to another table": async (page) => {
    await seatTable(page);
    await addItem(page);
  },
  "Release a table seated by mistake": seatTable,
  "Print a pre-bill for a table": async (page) => {
    await seatTable(page);
    await addItem(page);
  },
  // Today's list reads the edge when the screen opens, so the bill is settled first and the screen
  // opened after, by its link, as an operator does.
  "Reprint a receipt from today's bills": async (page) => {
    await aSettledTable(page);
    await navigateTo(page, "/today");
    await expect(page.locator('[data-step="chooseBill"]').first()).toBeVisible();
  },
  "Print a guest's receipt again right after they pay": aSettledTable,
  "Mark a dish sold out from the kitchen board": async (page) => {
    await navigateTo(page, "/kds");
  },
  // The item that asks a question is deliberately *not* first on the grid — every other flow's
  // precondition taps the first item and wants a line rather than a conversation. So this one types
  // the name to bring it up, exactly as "Find an item by name" does, and typing is not a tap. Every
  // declared step here is still a tap, which is what makes this replayable where the two voids are
  // not.
  "Add an item that needs a choice": async (page) => {
    await seatTable(page);
    await page.locator("#menu-search").fill("margherita");
    await expect(page.locator('[data-step="onItem"]')).toHaveCount(1);
  },
  // Typing, then the assertion that makes this flow worth declaring at all.
  //
  // `dac` is chosen and not `pho`, which was the obvious query and proves nothing: NFD leaves the
  // marks *after* the letter they sit on, so `pho` is already a substring of an unfolded `Phở` and
  // the test passes with the folding deleted. `đặc` is the opposite shape — `đ` has no
  // decomposition and the marks on `ặ` land between the `a` and the `c` — so `dac` reaches it only
  // if both halves of `fold` ran. Delete either and this goes red.
  //
  // It is also not the first item in the book, so a search that silently stopped filtering would
  // leave the harness tapping Margherita and still finding a line on the order. The count is what
  // forbids that: after typing, exactly one sell button may remain on the screen.
  "Find an item by name and add it": async (page) => {
    await seatTable(page);
    await page.locator("#menu-search").fill("dac");
    await expect(page.locator('[data-step="onItem"]')).toHaveCount(1);
  },
  // The note first, then a dish that asks no question, so the declared tap adds it straight away
  // and the note has exactly one line to land on.
  "Add a dish with a note for the kitchen": async (page) => {
    await seatTable(page);
    await page.locator("#menu-search").fill("iced tea");
    await expect(page.locator('[data-step="onItem"]')).toHaveCount(1);
  },
  "Fire the open lines to the kitchen": async (page) => {
    await seatTable(page);
    await addItem(page);
  },
  // A line on a course, so a course has something waiting and the row exists to tap. The salad is
  // the demo store's starter; reached by name rather than by position for the reason the modifier
  // flow is, since the first item on the grid is not it.
  "Fire one course to the kitchen": async (page) => {
    await seatTable(page);
    await addStarter(page);
  },
  "Settle a dine-in table in cash": async (page) => {
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
  },
  "Settle a dine-in table in cash, taking a tip": async (page) => {
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
  },
  "Settle a dine-in table by card": async (page) => {
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
  },
  "Settle a dine-in table by QR transfer": async (page) => {
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
  },
  "Split a dine-in bill evenly between two guests, each paying by QR": async (page) => {
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
  },
  // Two different things, so there are two lines to split between two guests.
  "Split one guest's items off a dine-in bill, then settle each part by QR": async (page) => {
    await seatTable(page);
    await addByName(page, "salad");
    await addByName(page, "iced");
    await sendOrder(page);
  },
  // One thing for seat 1 and one for seat 2, so there are two seats to split between.
  "Split a dine-in bill by seat, then settle each seat's part by QR": async (page) => {
    await seatTable(page);
    await page.locator('[data-step="chooseSeat"]').nth(0).click();
    await addByName(page, "salad");
    await page.locator('[data-step="chooseSeat"]').nth(1).click();
    await addByName(page, "iced");
    await sendOrder(page);
  },
  "Give a dish away on an open bill": async (page) => {
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
  },
  "Change the price of one line": async (page) => {
    await seatTable(page);
    await addItem(page);
    await expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0);
  },
  // The garden salad, 97,900₫ with its tax, so the walk can say what the bill comes to after.
  "Take money off a counter order": async (page) => {
    await startWalkIn(page);
    await sellTheSalad(page, "VND 89,000");
    await sendOrder(page);
    await navigateTo(page, "/counter");
  },
  "Void a counter order's bill before it settles": aWalkInToCharge,
  "Drop cash from the drawer to the safe": openShift,
  "Hand the drawer over to the next cashier": openShift,
  // A line to void. Unfired on purpose: that is the flow this task declares, and the fired one is
  // skipped for a reason the declaration states.
  "Remove a line the kitchen has not been sent": async (page) => {
    await seatTable(page);
    await addItem(page);
  },
  // The board and the pass both send a line that carries a choice, and both assert the board names
  // it before the declared tap happens. That assertion is the claim: a fired line consumes the base
  // recipe **plus one recipe per modifier** (§8), so a screen that shows only "Margherita" is asking
  // a cook to make something it will not name — and until this flow said so, both screens did.
  "Bump a ticket on the kitchen display": async (page) => {
    await seatTable(page);
    await addItemWithAChoice(page);
    await sendOrder(page);
    await navigateTo(page, "/kds");
    await expect(page.locator('[data-outcome="ticket-modifiers"]').first()).toBeVisible();
  },
  "Bring back a ticket bumped by mistake": async (page) => {
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
    await navigateTo(page, "/kds");
    await page.locator('[data-step="onBump"]').click();
    await expect(page.locator('[data-outcome="board-clear"]')).toBeVisible();
  },
  "Run away a course from the expo screen": async (page) => {
    await seatTable(page);
    await addItemWithAChoice(page);
    await sendOrder(page);
    await navigateTo(page, "/expo");
    await expect(page.locator('[data-outcome="pass-modifiers"]').first()).toBeVisible();
  },
  "Sell an item by its weight": async (page) => {
    await startWalkIn(page);
    await page.locator("#menu-search").fill("rye");
    await expect(page.locator('[data-step="onItem"]')).toHaveCount(1);
  },
  "Sell an item at a price typed for it": aWalkInWithAnOpenPrice,
  "Open a bar tab": (page) => navigateTo(page, "/tabs"),
  "Pay a bar tab in exact cash": async (page) => {
    await navigateTo(page, "/tabs");
    await page.locator('[data-step="newTab"]').click();
    await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
    await addItem(page);
    await sendOrder(page);
    await navigateTo(page, "/tabs");
  },
  "Accept a guest's QR order": aWaitingGuestOrder,
  "Refuse a guest's QR order": aWaitingGuestOrder,
  "Order one dish at the kiosk, to pay at the counter": (page) => becomeAKiosk(page),
  "Open the cash shift with a float": async (page) => {
    await navigateTo(page, "/shift");
    await page.locator("#float").fill("100000");
  },
  "Enter the blind cash count": openShift,
  "Pay cash out of the drawer, for a supplier": async (page) => {
    await openShift(page);
    await page.locator("#movement-amount").fill("50000");
  },
  "Close the shift and reveal the variance": async (page) => {
    await openShift(page);
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("100000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();
  },
  // The one flow whose precondition is *not* signing in, because signing in is the flow.
  "Sign in on a paired device": async (page, edge) => {
    await page.locator("#signin-code").fill(edge.staffCode);
    await page.locator("#signin-pin").fill(edge.staffPin);
  },
};

/** Types a manager's badge and PIN into the panel `prefix` names, where it asks for one. */
async function approveIn(page, edge, prefix) {
  const code = page.locator(`#${prefix}-approver-code`);
  if ((await code.count()) > 0) {
    await code.fill(edge.staffCode);
    await page.locator(`#${prefix}-approver-pin`).fill(edge.staffPin);
  }
}

// What is typed after a declared tap and before the next, by task and the tap's index: typing is not
// a tap (ADR-0109), but a field a tap reveals can only be typed into once it has.
const TYPED_AFTER = {
  "Sell an item at a price typed for it": {
    0: async (page) => {
      const prompt = page.locator('[data-outcome="open-price"]');
      for (const digit of "50000") await prompt.getByRole("button", { name: digit, exact: true }).click();
    },
  },
  "Give a dish away on an open bill": { 2: (page, edge) => approveIn(page, edge, "comp") },
  "Change the price of one line": {
    1: async (page, edge) => {
      const keypad = page.locator('[data-step="repriceKeypad"]');
      for (const digit of "50000") await keypad.getByRole("button", { name: digit, exact: true }).click();
      await approveIn(page, edge, "reprice");
    },
  },
  "Take money off a counter order": {
    1: async (page, edge) => {
      await page.locator("#discount-amount").fill("10000");
      await approveIn(page, edge, "discount");
    },
  },
  "Void a counter order's bill before it settles": { 1: (page, edge) => approveIn(page, edge, "void-bill") },
  "Drop cash from the drawer to the safe": { 0: (page) => page.locator("#drop-amount").fill("50000") },
  "Hand the drawer over to the next cashier": {
    1: (page) => page.locator("#handover-out").fill("100000"),
    2: async (page, edge) => {
      await page.locator("#handover-incoming-code").fill(edge.staffCode);
      await page.locator("#handover-incoming-pin").fill(edge.staffPin);
    },
    3: (page) => page.locator("#handover-in").fill("100000"),
  },
  "Add a dish with a note for the kitchen": { 0: (page) => page.locator("#line-note").fill("No ice, please") },
  "Enter the blind cash count": { 0: (page) => page.locator("#count").fill("100000") },
  // Not typing but the real precondition: the second tap raises a line the edge has answered for.
  "Two of the same dish on one line": { 0: (page) => expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0) },
};

// What the outcome's mark cannot say by itself: a mark that was on the screen before the last tap has
// to say something new after it.
const REACHED = {
  "Bring back a ticket bumped by mistake": (page) =>
    expect(page.locator('[data-step="onBump"]')).toHaveCount(1),
  "Change the price of one line": (page) =>
    expect(page.locator('[data-outcome="line-added"]').first()).toContainText("VND 50,000"),
  "Take money off a counter order": async (page) => {
    await expect(page.locator("#discount-amount")).toHaveCount(0);
    await expect(page.locator('[data-outcome="counter-total"]')).toHaveText("VND 86,900");
  },
};

const replayed = TASKS.filter((declared) => declared.unreplayable === undefined);
const skipped = TASKS.filter((declared) => declared.unreplayable !== undefined);

for (const declared of replayed) {
  test(declared.task, async ({ page }) => {
    const edge = await startEdge(STORES[declared.task]);
    try {
      await pair(page, edge);
      // Every flow but the sign-in itself starts from a signed-in device on the floor, which is
      // where a real shift begins.
      if (declared.task !== "Sign in on a paired device") {
        await signIn(page, edge);
      }
      const prepare = PRECONDITIONS[declared.task];
      if (prepare !== undefined) {
        await prepare(page, edge);
      }

      for (const [index, step] of declared.steps.entries()) {
        await expectRoute(page, step.route, `step ${index + 1} of "${declared.task}"`);
        const tap = page.locator(`[data-step="${step.action}"]`).first();
        await expect(
          tap,
          `step ${index + 1} of "${declared.task}" taps \`${step.action}\`, and nothing on ${step.route} offers it — the flow grew a step, or the declaration is stale`,
        ).toBeVisible();
        await tap.click();
        await TYPED_AFTER[declared.task]?.[index]?.(page, edge);
      }

      await expectRoute(page, declared.outcome.route, `the end of "${declared.task}"`);
      await expect(
        page.locator(`[data-outcome="${declared.outcome.mark}"]`).first(),
        `"${declared.task}" ran its ${declared.steps.length} declared taps and did not reach \`${declared.outcome.mark}\` — either the flow now needs a tap nobody declared, or it no longer does what the map says`,
      ).toBeVisible();
      await REACHED[declared.task]?.(page);
    } finally {
      await edge.stop();
    }
  });
}

// Not a flow: what the declared "Two of the same dish on one line" counts (ADR-0321 decision 6). On a
// phone, where the bill is a bar, two of a dish was a tap on the dish, a tap to open the bill and a
// tap on the line's +, three taps; now it is the dish tapped twice. Both ways end at one line of two,
// and the second tap brings that line forward as the one changed. A dish with a note added, or one
// already sent, gets a line of its own.
test("on a phone two of a dish takes two taps, not three, and stays one line", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.setViewportSize({ width: 390, height: 844 });
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    const lines = page.locator('[data-outcome="line-added"]');
    const bar = page.locator('[data-outcome="bill-bar"]');
    let taps = 0;
    const tap = async (locator) => {
      await locator.click();
      taps += 1;
      await expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0);
    };

    // The way it was: the dish, then the bill opened, then +.
    await page.locator("#menu-search").fill("salad");
    await tap(page.locator('[data-step="onItem"]'));
    await tap(bar);
    await tap(page.locator('[data-step="setQuantity"]'));
    await expect(lines).toHaveCount(1);
    await expect(lines.locator('[data-outcome="line-quantity"]')).toHaveText("2");
    expect(taps).toBe(3);
    await bar.click();

    // The way it is: the dish, twice, with the bill closed throughout.
    taps = 0;
    await page.locator("#menu-search").fill("iced");
    await tap(page.locator('[data-step="onItem"]'));
    await tap(page.locator('[data-step="onItem"]'));
    expect(taps).toBe(2);
    await expect(lines).toHaveCount(2);
    await expect(page.locator('[data-changed] [data-outcome="line-quantity"]')).toHaveText("2");

    // Sent, a line is never raised: the same dish after Send is a line of its own.
    await sendOrder(page);
    await page.locator('[data-step="onItem"]').click();
    await expect(lines).toHaveCount(3);
  } finally {
    await edge.stop();
  }
});

// Not a flow: what the declared "Fire one course" cannot say.
//
// That flow asserts the tap exists and that *something* reaches the kitchen — which a
// fire-by-course that ignored the course entirely would satisfy just as well, because firing
// everything also fires the starter. The claim worth gating is the **narrowing**: the starters go
// and nothing else does.
//
// So this orders two things the demo store deliberately separates — a salad on the "Starters"
// course and an iced tea on **no** course, which is what most lines in most stores are — sends the
// starters, and asserts one line fired and one is still waiting. Send the whole order from the
// course button and this goes red; drop the course filter on the edge and it goes red; stamp no
// course on the line as it is added and the button is not there to tap in the first place.
test("firing one course sends that course and leaves the rest of the order waiting", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addStarter(page);

    // On no course at all: a drink goes when it is poured. A course fire must not sweep it up.
    await page.locator("#menu-search").fill("iced tea");
    await expect(page.locator('[data-step="onItem"]')).toHaveCount(1);
    await page.locator('[data-step="onItem"]').click();
    await page.locator("#menu-search").fill("");
    await expect(page.locator('[data-outcome="line-unsent"]')).toHaveCount(2);

    // The store publishes two courses but only one of them has food waiting, so only one button is
    // drawn — a "Send mains" control over nothing is a control that does nothing.
    await expect(
      page.locator('[data-step="fireCourse"]'),
      "the course row offers a button per course with food waiting, and this order has starters only",
    ).toHaveCount(1);
    await page.locator('[data-step="fireCourse"]').click();

    await expect(
      page.locator('[data-outcome="line-fired"]'),
      "firing the starters sent more than the starters — the course filter is not narrowing anything",
    ).toHaveCount(1);
    await expect(
      page.locator('[data-outcome="line-unsent"]'),
      "the drink was on no course and should still be waiting",
    ).toHaveCount(1);
  } finally {
    await edge.stop();
  }
});

// Sending to the kitchen paints first (ADR-0196 decision 1): the line shows fired at once, before
// the edge answers, and the Send button says it is sending. A refusal puts it back unsent with the refusal's sentence;
// the refusal is substituted, since the real edge sends any unsent line it is asked to.
test("a send paints the lines fired at once, and a refusal puts them back unsent", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addStarter(page);
    const held = await holdPost(page, "**/api/orders/*/fire");
    await page.locator('[data-step="fireOrder"]').click();
    await held.sent;
    await expect(page.locator('[data-outcome="line-fired"]')).toHaveCount(1);
    await expect(page.locator('[data-step="fireOrder"]')).toHaveText("Sending…");
    held.release();
    await expect(page.locator('[data-step="fireOrder"]')).not.toHaveText("Sending…");
    await expect(page.locator('[data-outcome="line-fired"]')).toHaveCount(1);

    await addByName(page, "iced");
    await refusePost(page, "**/api/orders/*/fire", "TRANSITION_REFUSED");
    await page.locator('[data-step="fireOrder"]').click();
    await expect(page.getByRole("alert")).toContainText("That is not possible right now");
    await expect(page.locator('[data-outcome="line-unsent"]')).toHaveCount(1);
    await expect(page.locator('[data-outcome="line-fired"]')).toHaveCount(1);
  } finally {
    await edge.stop();
  }
});

// No answer to a send puts the lines back and reads the open orders again, which find them sent:
// the edge made it. It is sent once, never again by the till. A course's send takes the same path.
test("a send whose answer is lost is read again, and the lines show fired, sent once", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addStarter(page);
    let fires = 0;
    await page.route("**/api/orders/*/fire/*", async (route) => {
      fires += 1;
      await route.fetch();
      await route.abort("connectionreset");
    });
    await page.locator('[data-step="fireCourse"]').click();
    await expect(page.locator('[data-outcome="line-fired"]')).toHaveCount(1);
    await expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-unsent"]')).toHaveCount(0);
    await expect.poll(() => fires).toBe(1);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// Taking a line off changes what the table owes, and the figure follows once the edge has made it
// (found in the phase-10 demo, for a void): the paint read the figure before the act reached the
// edge, and nothing read it again, so the total kept the line until the screen was reloaded. A line
// never sent comes off with no reason (ADR-0263), here by "−" at one.
test("a removed line leaves the table's figure once the edge has removed it", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addStarter(page);
    await addByName(page, "Iced tea");
    const total = page.locator('[data-outcome="check-total"]');
    await expect(total).toContainText("VND 141,350");
    const held = await holdPost(page, "**/api/lines/*/remove");
    await page.getByRole("button", { name: /^Remove Iced tea/ }).click();
    await held.sent;
    held.release();
    // It leaves the order rather than showing struck through as a void: nothing was made.
    await expect(page.locator('[data-outcome="line-voided"]')).toHaveCount(0);
    await expect(page.getByRole("button", { name: /^Remove Iced tea/ })).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-removed"]')).toHaveText("Removed Iced tea");
    await expect(page.locator('[data-outcome="line-unsent"]')).toHaveCount(1);
    await expect(total).toContainText("VND 97,900");
    // No reason was asked, and the edge recorded a removal, not a void.
    await expect(page.locator('[data-step="voidReason"]')).toHaveCount(0);
    // A reload rebuilds from the edge's live read, which leaves the removed line out as well.
    await page.reload();
    await expect(page.locator('[data-outcome="line-unsent"]')).toHaveCount(1);
    await expect(page.locator('[data-outcome="line-voided"]')).toHaveCount(0);
    await expect(total).toContainText("VND 97,900");
  } finally {
    await edge.stop();
  }
});

// A removal paints first too: the line leaves the order at once. One that never reached the edge
// is put back, read again and found not made; a refusal (substituted: the real edge would not refuse
// this unsent line) puts it back with the refusal's sentence.
test("a removal paints at once, a refusal and a removal never made put the line back", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addStarter(page);
    await page.route("**/api/lines/*/remove", (route) => route.abort("connectionreset"));
    await page.locator('[data-step="removeLine"]').first().click();
    await expect(page.locator('[data-outcome="line-voided"]')).toHaveCount(0);
    await expect(page.getByRole("alert").first()).toBeVisible();
    await expect(page.locator('[data-outcome="line-unsent"]')).toHaveCount(1);
    await page.unroute("**/api/lines/*/remove");

    await refusePost(page, "**/api/lines/*/remove", "TRANSITION_REFUSED");
    await page.locator('[data-step="removeLine"]').first().click();
    await expect(page.getByRole("alert").first()).toBeVisible();
    await expect(page.locator('[data-outcome="line-unsent"]')).toHaveCount(1);
    await expect(page.locator('[data-outcome="line-voided"]')).toHaveCount(0);
    await page.unroute("**/api/lines/*/remove");

    const held = await holdPost(page, "**/api/lines/*/remove");
    await page.locator('[data-step="removeLine"]').first().click();
    await held.sent;
    await expect(page.locator('[data-outcome="line-unsent"]')).toHaveCount(0);
    held.release();
    await expect(page.locator('[data-outcome="line-unsent"]')).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-voided"]')).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// The till does not take money for food the kitchen was never sent (pilot U1).
//
// Take payment and the counter's charge used to open a bill whatever the lines' state, and settling
// fires nothing: a walk-in paid, the ticket never printed, and no screen said so. Now either asks
// first, in place. Cancel leaves the order as it was, still unsent and unbilled; Send and pay sends
// the lines in one go and carries on to payment, so the answer costs one tap and the food is with
// the kitchen before any money is.
test("taking payment for unsent food asks to send it first, at the table and at the counter", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await addByName(page, "iced");
    const prompt = page.locator('[data-outcome="send-first"]');

    await page.locator('[data-step="takePayment"]').click();
    await expect(prompt).toContainText("Send 2 items to the kitchen first?");
    await page.getByRole("alertdialog").getByRole("button", { name: "Cancel" }).click();
    await expect(prompt).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-unsent"]')).toHaveCount(2);
    await expect(page).not.toHaveURL(/\/pay$/);

    await page.locator('[data-step="takePayment"]').click();
    await page.locator('[data-step="sendAndPay"]').click();
    await page.waitForURL(/\/pay$/);
    // The kitchen has both before any money is taken, which is the point of asking.
    await navigateTo(page, "/kds");
    await expect(page.getByText("Iced tea").first()).toBeVisible();
    await navigateTo(page, "/");
    await page.locator('[data-step="onCard"]').first().click();
    await expect(page.locator('[data-outcome="line-fired"]')).toHaveCount(2);
    await page.locator('[data-step="takePayment"]').click();
    await expect(prompt, "nothing is left unsent, so nothing is asked").toHaveCount(0);
    await page.locator('[data-step="payCard"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();

    // The counter's charge asks the same of a walk-in nobody sent.
    await startWalkIn(page);
    await addItem(page);
    await page.locator('a[href="/counter"]').first().click();
    await page.waitForURL((url) => url.pathname === "/counter");
    await page.locator('[data-step="charge"]').first().click();
    await expect(prompt).toContainText("Send 1 item to the kitchen first?");
    await page.locator('[data-step="sendAndPay"]').click();
    await expect(prompt).toHaveCount(0);
    await page.locator('[data-step="payCard"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// Not a flow: the regression for a mistyped PIN, which is the most ordinary event on a shop floor
// and used to unpair the tablet.
//
// The edge answers `401` for a refused sign-in *and* for an unpaired device, and the client read the
// status alone — so one wrong digit dropped the device token and bounced the operator back to the
// pairing screen, needing a manager and a fresh six-digit code mid-service. Every declared flow signs
// in with the right credentials, so no flow above could ever have caught it.
//
// Both halves are asserted, because fixing only the visible one would leave the damage: the screen
// has to *say* the PIN was wrong, and the device has to still be paired afterwards — proven by
// signing in properly with no second pairing in between.
test("a wrong PIN is refused on the sign-in screen and leaves the device paired", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);

    await page.locator("#signin-code").fill(edge.staffCode);
    // Not `edge.staffPin`, and longer than it, so it cannot collide with the demo one.
    await page.locator("#signin-pin").fill("999999");
    await page.locator('[data-step="submit"]').click();

    // The refusal is shown, on the screen the operator is already standing on.
    await expect(
      page.getByRole("alert"),
      "a wrong PIN showed no refusal — the client threw on the `401` instead of reading the body, which sends the till back to pairing and leaves the screen's three refusal messages unreachable",
    ).toBeVisible();

    // And the device is still paired, proven the only way that counts: the right PIN goes straight
    // in, with no pairing step in between.
    await signIn(page, edge);
  } finally {
    await edge.stop();
  }
});

test("a refusal does not wipe the PIN the operator has already started retyping", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);

    // Hold the answer back, so "while the request is in flight" is a moment the test can act in
    // rather than a race it has to win. This is the moment a busy store server gives an operator
    // for free.
    const held = await holdPost(page, "**/api/session/sign-in");

    await page.locator("#signin-code").fill(edge.staffCode);
    await page.locator("#signin-pin").fill("999999");
    await page.locator('[data-step="submit"]').click();

    // The operator does not wait: the button is disabled while the request is out, the field is
    // not, and they have already started the next attempt.
    await held.sent;
    await page.locator("#signin-pin").fill("4321");
    held.release();

    await expect(page.getByRole("alert")).toBeVisible();

    // What they typed is still there. It used to be cleared out from under them when the refusal
    // landed — digits vanishing mid-typing, so they typed again, and every confused attempt counts
    // toward the lockout (ADR-0030): a badge locked in the middle of service by the screen rather
    // than by the person.
    await expect(
      page.locator("#signin-pin"),
      "the refusal cleared a PIN the operator had already retyped",
    ).toHaveValue("4321");

    // And the cursor is where the next attempt is typed, so recovering costs no tap.
    await expect(page.locator("#signin-pin")).toBeFocused();
  } finally {
    await edge.stop();
  }
});

// A pairing code is single-use and lives five minutes, so the one an operator is holding is often
// spent: a second tablet given the same code, or a device sent back to pairing after it lost its
// token. The screen used to show the edge's English sentence and nothing about where the next code
// comes from, and the operator retyped the dead one. Then it named a service restart and a file on
// the store server, which nobody at the counter can do (ux-store #21): it names the manager's
// screen. Asserted in either language, so the test does not depend on which one the browser picks.
test("a spent pairing code says where the next one comes from", async ({ page, browser }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);

    const other = await browser.newPage();
    try {
      await other.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
      // The code field is named by the hint above it, so a screen reader says what to type there.
      await expect(other.getByRole("textbox", { name: /six-digit code|sáu chữ số/ })).toHaveValue(edge.pairingCode);
      await other.locator("#pair-submit").click();
      const refusal = other.getByRole("alert");
      await expect(refusal).toBeVisible();
      await expect(
        refusal,
        "a refused code should say how to get a new one, not show the edge's own sentence",
      ).toContainText(/Devices → Get a pairing code|Thiết bị → Lấy mã ghép nối/);
      await expect(refusal).not.toContainText("unknown or expired");
      await expect(refusal, "a cashier cannot restart a service or read a file").not.toContainText("pairing-url.txt");
    } finally {
      await other.close();
    }
  } finally {
    await edge.stop();
  }
});

// HTTPS on the store LAN (ADR-0281 decisions 3 and 5). minimal-edge's node is `OFF`, so these stub the
// store server's half as the A7 contract publishes it: `GET /api/pair/ca?format=json` with a mode and
// a port, the `connect-src` the HTTP page then carries, and the HTTPS port's `/healthz`, which
// answers when the device trusts the root and fails the handshake when it does not.
const HTTPS_PORT = 9443;
const STUB_FINGERPRINT = "3F2A 9C01 77B0 0D1E 5A6C 2B90 11FE 4C3D";
async function offerHttps(page, edge, mode, { trusted }) {
  const httpsOrigin = `https://127.0.0.1:${HTTPS_PORT}`;
  await page.route(
    (url) => url.origin === edge.baseURL && url.pathname === "/api/pair/ca" && url.searchParams.get("format") === "json",
    (route) =>
      route.fulfill({
        json: {
          mode,
          https_port: HTTPS_PORT,
          root_pem: "-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----\n",
          fingerprint: STUB_FINGERPRINT,
          fingerprint_sha256: "3F:2A",
        },
      }),
  );
  await page.route(
    (url) => url.origin === edge.baseURL,
    async (route) => {
      if (route.request().resourceType() !== "document") {
        await route.fallback();
        return;
      }
      const response = await route.fetch();
      const headers = { ...response.headers() };
      const policy = headers["content-security-policy"];
      if (policy !== undefined) {
        headers["content-security-policy"] = `${policy} ${httpsOrigin} wss://127.0.0.1:${HTTPS_PORT}`;
      }
      await route.fulfill({ response, headers });
    },
  );
  await page.route(`${httpsOrigin}/**`, (route) => {
    if (!trusted) {
      return route.abort("failed");
    }
    return route.request().resourceType() === "document"
      ? route.fulfill({ contentType: "text/html", body: "<!doctype html><title>https</title>" })
      : route.fulfill({ status: 200, body: "ok" });
  });
  return httpsOrigin;
}

test("trust this store: an untrusted device under OFFERED sees the step and may still pair over HTTP", async ({ page }) => {
  const edge = await startEdge();
  try {
    await offerHttps(page, edge, "STORE_LAN_TLS_MODE_OFFERED", { trusted: false });
    await page.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
    await expect(page.locator("#pair-trust-fingerprint"), "the person compares this with the Console").toHaveText(
      STUB_FINGERPRINT,
    );
    await expect(page.locator("#pair-trust-android")).toHaveAttribute("href", "/api/pair/ca?format=der");
    await expect(page.locator("#pair-trust-ios")).toHaveAttribute("href", "/api/pair/ca?format=mobileconfig");
    await expect(page.locator("#pair-submit"), "the code waits until the trust step is passed").toHaveCount(0);

    await page.locator("#pair-trust-check").click();
    await expect(page.getByRole("alert"), "an untrusted root is said so, not passed over").toBeVisible();

    // A managed device whose profile has not arrived: OFFERED keeps HTTP, so it pairs as before.
    await page.locator("#pair-trust-managed").click();
    await page.locator("#pair-submit").click();
    await expect(page).toHaveURL(/^http:\/\/127\.0\.0\.1:\d+\/signin$/);
  } finally {
    await edge.stop();
  }
});

test("trust this store: under REQUIRED an untrusted device has no way round the step", async ({ page }) => {
  const edge = await startEdge();
  try {
    await offerHttps(page, edge, "STORE_LAN_TLS_MODE_REQUIRED", { trusted: false });
    await page.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
    await page.locator("#pair-trust-managed").click();
    await expect(page.getByRole("alert")).toBeVisible();
    await expect(page.locator("#pair-submit")).toHaveCount(0);
    await expect(page.locator("#pair-trust")).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("trust this store: a device that trusts the root pairs over HTTPS, and a paired till moves with its token", async ({
  page,
  browser,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    const token = await page.evaluate(() => localStorage.getItem("pos-edge.device-token"));
    expect(token, "the till paired over HTTP while the store was OFF").not.toBeNull();

    const httpsOrigin = await offerHttps(page, edge, "STORE_LAN_TLS_MODE_OFFERED", { trusted: true });
    // A paired till boots, finds HTTPS trusted, and moves there carrying its token once.
    await page.goto(`${edge.baseURL}/signin`);
    await page.waitForURL((url) => url.origin === httpsOrigin);
    const moved = new URL(page.url());
    expect(moved.pathname).toBe("/signin");
    expect(decodeURIComponent(moved.hash)).toBe(`#handover=${token}`);

    // An unpaired device that already trusts the root (an MDM profile) redeems its code on HTTPS.
    const context = await browser.newContext();
    const fresh = await context.newPage();
    try {
      await offerHttps(fresh, edge, "STORE_LAN_TLS_MODE_OFFERED", { trusted: true });
      await fresh.goto(`${edge.baseURL}/pair?code=123456`);
      await fresh.waitForURL((url) => url.origin === httpsOrigin);
      expect(new URL(fresh.url()).pathname + new URL(fresh.url()).search).toBe("/pair?code=123456");
    } finally {
      await context.close();
    }
  } finally {
    await edge.stop();
  }
});

// The same against the real store server: minimal-edge serves HTTPS beside HTTP under a throwaway
// root when `POS_EDGE_DEMO_HTTPS_BIND` is set, with its node `OFFERED`. A browser context with
// `ignoreHTTPSErrors` stands in for a device that installed the root; one without it, for a device
// that has not. What is real here: the CA route's answer and fingerprint, the HTTP page's widened
// `connect-src`, the HTTPS listener, the move, the token carried across, and the till selling over
// `https://` and `wss://`.
test("trust this store, against the store server: an untrusted till keeps HTTP, a trusting one moves with its pairing and sells over wss", async ({
  browser,
}) => {
  const httpsPort = await freePort();
  const edge = await startEdge(undefined, { POS_EDGE_DEMO_HTTPS_BIND: `127.0.0.1:${httpsPort}` });
  const refused = [];
  const watch = (page) =>
    page.on("console", (message) => {
      if (message.text().includes("Content Security Policy")) refused.push(message.text());
    });
  const untrusted = await browser.newContext();
  try {
    const page = await untrusted.newPage();
    watch(page);
    await page.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
    await expect(page.locator("#pair-trust-fingerprint"), "the store server's own root, short form").toHaveText(
      /^[0-9A-F]{4}( [0-9A-F]{4}){7}$/,
    );
    // OFFERED: a device that cannot trust the root yet still pairs and signs in over HTTP.
    await page.locator("#pair-trust-managed").click();
    await page.locator("#pair-submit").click();
    await expect(page).toHaveURL(/^http:\/\/127\.0\.0\.1:\d+\/signin$/);
    const state = await untrusted.storageState();

    // The same device once it trusts the root: it moves, keeps its pairing, and sells over HTTPS.
    const trusting = await browser.newContext({ storageState: state, ignoreHTTPSErrors: true });
    try {
      const moved = await trusting.newPage();
      watch(moved);
      const sockets = [];
      moved.on("websocket", (socket) => sockets.push(socket.url()));
      await moved.goto(`${edge.baseURL}/signin`);
      await moved.waitForURL((url) => url.protocol === "https:" && url.pathname === "/signin");
      expect(new URL(moved.url()).hash, "the carried token leaves the address at once").toBe("");
      await signIn(moved, edge);
      expect(new URL(moved.url()).origin).toBe(`https://127.0.0.1:${httpsPort}`);
      await expect.poll(() => sockets.some((url) => url.startsWith(`wss://127.0.0.1:${httpsPort}/`))).toBe(true);
    } finally {
      await trusting.close();
    }
  } finally {
    await untrusted.close();
    await edge.stop();
  }
  expect(refused, "connections the till's content security policy refused").toEqual([]);
});

// A store the console has not staffed yet: the device pairs, and every code it tries is refused as
// a wrong one, because there is nobody to sign in as. The screen says so before anyone types.
test("a store nobody can sign in to says so on the sign-in screen", async ({ page }) => {
  const edge = await startEdge("unstaffed");
  try {
    const answered = page.waitForResponse((response) => response.url().endsWith("/api/session"));
    await pair(page, edge);
    expect((await (await answered).json()).sign_in_ready).toBe(false);
    await expect(
      page.locator("#signin-no-staff"),
      "a store with no staff published showed a sign-in form that refuses every code, and no reason",
    ).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("a staffed store's sign-in screen carries no such notice", async ({ page }) => {
  const edge = await startEdge();
  try {
    const answered = page.waitForResponse((response) => response.url().endsWith("/api/session"));
    await pair(page, edge);
    expect((await (await answered).json()).sign_in_ready).toBe(true);
    await signIn(page, edge);
  } finally {
    await edge.stop();
  }
});

// A device that was not running when the order was taken still learns what was chosen, and for whom.
//
// `GET /api/orders/live` exists for exactly this — its own doc calls it *"what a device has instead
// of the events it was not running to hear"* — and it carried the item, the quantity, the money and
// the state, and neither the choice nor the seat. So a kitchen display switched on mid-service, a
// second till joining a table, or any device that reloads, rebuilt every ticket as a bare
// "Margherita" belonging to nobody.
//
// This is the one case the rest of this file cannot reach: the harness is a single browser session,
// so every other flow sees both through the fan-out event it was there for. A real reload is what
// throws that away and makes the read answer — which is why this navigates with `page.goto` rather
// than by clicking, the opposite of the rule `navigateTo` follows for every other flow.
test("a screen that reloads mid-service still knows what was chosen, and for whom", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    const table = new URL(page.url()).pathname;
    await page.locator('[data-step="chooseSeat"]').first().click();
    await addItemWithAChoice(page);
    await sendOrder(page);

    // Everything this session knew is now gone; what comes back came from the edge.
    await page.goto(`${edge.baseURL}${table}`);
    await expect(page.locator('[data-outcome="line-modifiers"]').first()).toBeVisible();
    await expect(page.locator('[data-outcome="line-seat"]').first()).toBeVisible();

    await page.goto(`${edge.baseURL}/kds`);
    await expect(page.locator('[data-outcome="ticket-modifiers"]').first()).toBeVisible();
    await expect(page.getByText("+ Size — 25cm")).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("the floor is drawn as the store published it: areas, seats, and the walkway gap", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);

    // The areas the example publishes, as headings. Before the screen read them, every table in the
    // building landed in one undifferentiated grid in publication order.
    await expect(page.getByRole("heading", { name: "Main hall" })).toBeVisible();
    await expect(page.getByRole("heading", { name: "Terrace" })).toBeVisible();

    // The seat count the console recorded, on the card. "Which free table seats six?" is a question
    // a host asks constantly and the screen could not answer at all.
    await expect(page.getByText("Seats 6 guests")).toBeVisible();

    // And the layout is the editor's, not a reflow. The example's hall leaves column 1 of row 1 empty
    // for the walkway, so table 5 — at zero-based (2, 1) — must land on CSS grid line 3, not on
    // line 2 where a list that merely flowed in order would put it.
    const fifth = page.locator('[data-step="onCard"]').nth(4);
    await expect(fifth).toHaveCSS("grid-column-start", "3");
    await expect(fifth).toHaveCSS("grid-row-start", "2");
  } finally {
    await edge.stop();
  }
});

// The device classes, in a browser, at the width each one names (`docs/ui-ux.md` §1 principle 9).
//
// Two claims, and both were false when this was written. `app.css`'s own header promises to "keep
// the page from scrolling sideways"; **every route** scrolled sideways on a phone, because the
// status bar's ten destinations sat in a `flex` that could not wrap and came to 488 px. And §1
// principle 2 asks for 48 px targets; those same destinations were bare text, 20 px high, at every
// size — the one control on the till a finger could not hit was the navigation.
//
// A sideways scroll is the right thing to assert rather than a screenshot: it is the one layout
// failure that is unambiguous. Text reflowing is a judgement call, a table needing a scroll of its
// own is sometimes correct, but content wider than the screen on a device with no mouse means an
// operator cannot reach it at all.
const DEVICE_CLASSES = [
  { name: "phone", width: 390, height: 844 },
  { name: "tablet", width: 768, height: 1024 },
  { name: "terminal", width: 1280, height: 800 },
];

for (const device of DEVICE_CLASSES) {
  test(`the till fits a ${device.name} on every screen, with targets a finger can hit`, async ({
    page,
  }) => {
    const edge = await startEdge();
    try {
      await page.setViewportSize({ width: device.width, height: device.height });
      await pair(page, edge);
      await signIn(page, edge);

      // A seated table with a line on it, so the order and pay screens are not measured empty —
      // an empty screen fits anything.
      await seatTable(page);
      await addItem(page);
      const table = new URL(page.url()).pathname.split("/")[2];

      for (const path of [
        "/",
        `/table/${table}`,
        `/table/${table}/pay`,
        "/kds",
        "/expo",
        "/shift",
        "/today",
        "/counter",
      ]) {
        await page.goto(`${edge.baseURL}${path}`);
        await expect(page.locator("header")).toBeVisible();

        const overflow = await page.evaluate(() => {
          const root = document.documentElement;
          // Name the widest thing that sticks out, so the failure says what to fix rather than
          // that something, somewhere, is too wide.
          const widest = (limit) => {
            let worst = null;
            for (const element of document.querySelectorAll("*")) {
              const box = element.getBoundingClientRect();
              if (box.width > 0 && box.right > limit + 1 && (worst === null || box.right > worst.right)) {
                worst = { right: Math.round(box.right), tag: element.tagName.toLowerCase(), classes: String(element.className).slice(0, 70) };
              }
            }
            return worst;
          };

          if (root.scrollWidth > root.clientWidth + 1) {
            return { kind: "document", page: root.scrollWidth, viewport: root.clientWidth, worst: widest(root.clientWidth) };
          }

          // The document not scrolling sideways is not the same as nothing being cut off, and for a
          // year it was the only thing asked. A box whose `overflow` is not `visible` on either axis
          // computes to `auto` on the other, so `overflow-y-auto` quietly makes an element a
          // *horizontal* scroller too — its content then overflows **inside it**, the document stays
          // exactly the viewport's width, and this gate saw nothing.
          //
          // That is not theoretical: the order screen ran 55px wider than a phone this way. The
          // content was reachable only by scrolling a container with no scrollbar and no affordance,
          // and one ordinary tap auto-scrolled it, cutting "← Floor", "Subtotal" and "Tax" off the
          // left with nothing to say they were there.
          // An author who writes `overflow-x-auto` asked for a horizontal scroller and gets one: the
          // placed floor plan is a room you pan around. What this catches is the container that
          // became one *without being asked*.
          const askedToScroll = /(^|\s)(overflow-x-auto|overflow-x-scroll|overflow-auto|overflow-scroll)(\s|$)/;
          for (const element of document.querySelectorAll("*")) {
            if (element.scrollWidth <= element.clientWidth + 1) {
              continue;
            }
            const style = getComputedStyle(element);
            if (style.overflowX === "visible") {
              continue;
            }
            // The `sr-only` pattern is a 1px box with hidden overflow. Its content always overflows,
            // by design, and none of it is on screen to be cut off.
            if (element.clientWidth <= 1 || element.clientHeight <= 1) {
              continue;
            }
            if (askedToScroll.test(String(element.className))) {
              continue;
            }
            return {
              kind: "container",
              tag: element.tagName.toLowerCase(),
              classes: String(element.className).slice(0, 70),
              content: element.scrollWidth,
              box: element.clientWidth,
              hiddenPx: element.scrollWidth - element.clientWidth,
              overflowX: style.overflowX,
              worst: widest(element.clientWidth),
            };
          }
          return null;
        });
        expect(
          overflow,
          `${path} is cut off sideways on a ${device.name}: ${JSON.stringify(overflow)}`,
        ).toBeNull();
      }

      // The status bar is on every screen, so its targets are the ones an operator meets most.
      await page.goto(`${edge.baseURL}/`);
      const shrunk = await page.evaluate(() => {
        const small = [];
        for (const control of document.querySelectorAll("header a, header button")) {
          const box = control.getBoundingClientRect();
          if (box.height > 0 && box.height < 48) {
            small.push(`${(control.textContent ?? "").trim()} is ${Math.round(box.height)}px`);
          }
        }
        return small;
      });
      expect(shrunk, "a status-bar control is under the 48px §1 principle 2 asks for").toEqual([]);

      // The same principle on the order and pay screens, where the till review measured the line's
      // Void button and the back links at about 30px: the controls a server meets on every table.
      for (const path of [`/table/${table}`, `/table/${table}/pay`]) {
        await page.goto(`${edge.baseURL}${path}`);
        await expect(page.locator("main a").first()).toBeVisible();
        const small = await page.evaluate(() => {
          const found = [];
          for (const control of document.querySelectorAll("main a, main button")) {
            const box = control.getBoundingClientRect();
            if (box.height > 0 && box.height < 48) {
              found.push(`${(control.textContent ?? "").trim()} is ${Math.round(box.height)}px`);
            }
          }
          return found;
        });
        expect(small, `a control on ${path} is under the 48px §1 principle 2 asks for`).toEqual([]);
      }
    } finally {
      await edge.stop();
    }
  });
}

// The store profile decides what home is (`docs/ui-ux.md` §3, §10).
//
// §10's capability model has carried a counter preset since it was written, and the till implemented
// exactly one profile: it landed every store on a floor plan and offered every store a kitchen
// board, including the ones with neither. This drives a **real counter store** — the same example
// binary, publishing `tables_enabled: false` — because a capability with no reader is the failure
// this tree keeps finding, and a reader with no gate is the next one.
test("a counter store lands on the counter, and is not offered a floor or a kitchen", async ({
  page,
}) => {
  const edge = await startEdge("counter");
  try {
    await pair(page, edge);
    await page.locator("#signin-code").fill(edge.staffCode);
    await page.locator("#signin-pin").fill(edge.staffPin);
    await page.locator('[data-step="submit"]').click();

    // Home is the counter list, at `/` — the address does not change with the shop, only what it
    // draws. The floor's own outcome mark must be absent, which is the half that would fail if the
    // profile were read but ignored.
    await expect(page).toHaveURL(/\/$/);
    await expect(page.locator('[data-outcome="counter"]')).toBeVisible();
    await expect(page.locator('[data-outcome="floor"]')).toHaveCount(0);

    // And the status bar stops offering what this shop cannot do. A destination that leads to a
    // board nobody watches is the same failure `tips_enabled` was published to stop: an action the
    // store cannot honour, presented as though it could.
    // Scoped to the nav, not the whole header: the brand is a link to `/` too, and on this store
    // that is the counter. "Home" is still offered — it is the *floor* that is not.
    await expect(page.locator('header nav a[href="/"]')).toHaveCount(0);
    await expect(page.locator('header nav a[href="/kds"]')).toHaveCount(0);
    await expect(page.locator('header nav a[href="/expo"]')).toHaveCount(0);
    // The counter itself is still a destination, and so is the shift — neither depends on tables.
    await expect(page.locator('header nav a[href="/counter"]')).toHaveCount(1);
    await expect(page.locator('header nav a[href="/shift"]')).toHaveCount(1);
  } finally {
    await edge.stop();
  }
});

// The same store with the default profile still gets the floor, so the test above is measuring the
// flag rather than a screen that broke. Cheap, and it is the assertion that would have caught a
// `tables_enabled` read inverted.
test("a table-service store still lands on the floor", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await expect(page).toHaveURL(/\/$/);
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
    await expect(page.locator('header nav a[href="/"]')).toHaveCount(1);
    await expect(page.locator('header nav a[href="/kds"]')).toHaveCount(1);
  } finally {
    await edge.stop();
  }
});

/** The whole seconds a kitchen ticket's `m:ss` wait reads, once it has been drawn. */
async function secondsShown(locator) {
  const text = (await locator.textContent()) ?? "";
  const match = /^(\d+):(\d\d)$/.exec(text.trim());
  expect(match, `a wait shown as m:ss, not "${text}"`).not.toBeNull();
  return Number(match?.[1]) * 60 + Number(match?.[2]);
}

// Not a flow: the guard on the list above. A task that stops being replayable has to say so in the
/**
 * Lets a test move time forward on the page alone. The till follows the store server's clock, which
 * no test can move, so its answers here name no time, and the page's clock stands for both.
 */
async function pageClockStandsForTheStores(page) {
  await page.addInitScript(() => {
    const read = Headers.prototype.get;
    Headers.prototype.get = function get(name) {
      return name.toLowerCase() === "date" ? null : read.call(this, name);
    };
  });
}

// A kitchen board says how long a ticket has been waiting, and says it louder once it is late.
//
// The board had no clock at all: every ticket looked the same whether it was fired ten seconds ago
// or twenty minutes ago, so a cook picking the next one had nothing to pick *by*. That is the one
// question the board exists to answer.
//
// Driven with Playwright's clock rather than by waiting, because the interesting case is ten minutes
// in and a gate that takes ten minutes is a gate somebody turns off. The clock is installed before
// the page loads so the till's own `Date.now()` moves with it.
//
// Asserts the number as well as the state. The colour is the glance and the number is the fact, and
// a board that went red without saying how long would be conveying a state by hue alone — which is
// what `tokens.css` says the state colours exist to avoid.
test("the kitchen board counts how long a ticket has waited, and marks it late", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pageClockStandsForTheStores(page);
    await page.clock.install();
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
    await navigateTo(page, "/kds");

    const waited = page.locator('[data-outcome="ticket-waited"]').first();
    await expect(waited).toHaveText(/^0:0\d$/);
    await expect(page.locator('[data-outcome="ticket-waiting"]').first()).toBeVisible();

    // The edge dates the ticket by the real clock and the page's clock flows with it until paused,
    // so on a loaded machine a few real seconds pass between the board drawing the ticket and the
    // first fast-forward. Pause the page's clock a little ahead (it cannot be moved back), take the
    // number the board shows then as the baseline, and assert every later number exactly against
    // it rather than against a literal.
    await page.clock.pauseAt(await page.evaluate(() => Date.now() + 5_000));
    const start = await secondsShown(waited);
    expect(start).toBeLessThan(60);
    const shows = (seconds) => `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;

    // Ninety seconds in: counting, still on time.
    await page.clock.fastForward(90_000);
    await expect(waited).toHaveText(shows(start + 90));
    await expect(page.locator('[data-outcome="ticket-waiting"]').first()).toBeVisible();
    await expect(page.locator('[data-outcome="ticket-late"]')).toHaveCount(0);

    // Past ten minutes: the board says so, and still says the number.
    await page.clock.fastForward(9 * 60 * 1000);
    await expect(waited).toHaveText(shows(start + 90 + 9 * 60));
    await expect(page.locator('[data-outcome="ticket-late"]').first()).toBeVisible();
    await expect(page.locator('[data-outcome="ticket-waiting"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// A tablet whose clock is wrong still says how long the kitchen has had a ticket: the ticket is dated
// by the store server, and so is the board that ages it.
for (const [wrong, minutes] of [["fast", 11], ["slow", -11]]) {
  test(`a board on a tablet eleven minutes ${wrong} ages a ticket on the store server's clock`, async ({
    page,
  }) => {
    const edge = await startEdge();
    try {
      await page.clock.install({ time: Date.now() + minutes * 60_000 });
      await pair(page, edge);
      await signIn(page, edge);
      await seatTable(page);
      await addItem(page);
      await sendOrder(page);
      await navigateTo(page, "/kds");

      // Past its first seconds, so a slow clock's clamped zero is not mistaken for an age.
      const waited = page.locator('[data-outcome="ticket-waited"]').first();
      await expect.poll(() => secondsShown(waited)).toBeGreaterThan(3);
      expect(await secondsShown(waited)).toBeLessThan(60);
      await expect(page.locator('[data-outcome="ticket-late"]')).toHaveCount(0);
    } finally {
      await edge.stop();
    }
  });
}

// Each kitchen station says when its tickets are late (ADR-0160 decision 2).
//
// The `kitchen-stations` store publishes a kitchen whose tickets are late after two minutes and a
// bar that sets nothing, so is late after the ten every board used before. The iced tea goes to the
// bar and the salad to the kitchen, so one order puts a ticket on each, and each must turn late at
// its own station's threshold: on the board for every station, where both are drawn side by side,
// and on each station's own board.
test("each kitchen ticket turns late at its own station's threshold", async ({ page }) => {
  const edge = await startEdge("kitchen-stations");
  try {
    await pageClockStandsForTheStores(page);
    await page.clock.install();
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addByName(page, "salad");
    await addByName(page, "iced");
    await sendOrder(page);
    await navigateTo(page, "/kds");

    // On the board for every station, each ticket names its station.
    const at = (name) => page.locator('[data-step="onBump"]', { hasText: ` · ${name}` });
    await expect(at("Kitchen")).toHaveAttribute("data-outcome", "ticket-waiting");
    await expect(at("Bar")).toHaveAttribute("data-outcome", "ticket-waiting");

    // Ninety seconds in, both are on time.
    await page.clock.fastForward(90_000);
    await expect(at("Kitchen")).toHaveAttribute("data-outcome", "ticket-waiting");
    await expect(at("Bar")).toHaveAttribute("data-outcome", "ticket-waiting");

    // Past the kitchen's two minutes: its ticket is late, and the bar's is not.
    await page.clock.fastForward(60_000);
    await expect(at("Kitchen")).toHaveAttribute("data-outcome", "ticket-late");
    await expect(at("Bar")).toHaveAttribute("data-outcome", "ticket-waiting");

    // The same on each station's own board, where a ticket no longer names its station.
    const only = page.locator('[data-step="onBump"]');
    await page.getByRole("group", { name: "Kitchen stations" }).getByRole("button", { name: "Kitchen" }).click();
    await expect(only).toHaveCount(1);
    await expect(only).toHaveAttribute("data-outcome", "ticket-late");
    await page.getByRole("group", { name: "Kitchen stations" }).getByRole("button", { name: "Bar" }).click();
    await expect(only).toHaveCount(1);
    await expect(only).toHaveAttribute("data-outcome", "ticket-waiting");

    // Past ten minutes, the bar's ticket is late too, on its own board and on everybody's.
    await page.clock.fastForward(8 * 60 * 1000);
    await expect(only).toHaveAttribute("data-outcome", "ticket-late");
    await page.getByRole("group", { name: "Kitchen stations" }).getByRole("button", { name: "All stations" }).click();
    await expect(at("Bar")).toHaveAttribute("data-outcome", "ticket-late");
    await expect(at("Kitchen")).toHaveAttribute("data-outcome", "ticket-late");
  } finally {
    await edge.stop();
  }
});

/** A stand-in speaker in every page of `context`: `window.__notes` counts the notes a board plays. */
async function countNotes(context) {
  await context.addInitScript(() => {
    window.__notes = 0;
    class Speaker {
      constructor() {
        this.state = "running";
        this.currentTime = 0;
        this.destination = {};
      }
      resume() {
        this.state = "running";
        return Promise.resolve();
      }
      createOscillator() {
        window.__notes += 1;
        return {
          type: "sine",
          frequency: { setValueAtTime() {} },
          connect() {},
          start() {},
          stop() {},
        };
      }
      createGain() {
        return { gain: { setValueAtTime() {}, exponentialRampToValueAtTime() {} }, connect() {} };
      }
    }
    window.AudioContext = Speaker;
  });
}

// The kitchen board rings when new food reaches it, once a cook has turned its sound on — and not
// for what was already on the board when it came on.
//
// A board in a loud kitchen is looked at when something tells the cook to look. The test cannot
// hear, so a stand-in speaker counts the notes the board plays. Two pages share one device, as a
// till and a board do in a store: the till sends, the board rings.
//
// The reload at the end is the half that keeps the chime trustworthy. The choice survives, the
// food already on the board stays quiet, and the board asks for one tap before it can ring again —
// a browser will not start sound on a page nobody has touched.
test("the kitchen board rings when new food arrives, once its sound is on", async ({ context }) => {
  const edge = await startEdge();
  try {
    await countNotes(context);
    const till = await context.newPage();
    await pair(till, edge);
    await signIn(till, edge);
    await seatTable(till);
    await addItem(till);
    await sendOrder(till);

    const board = await context.newPage();
    await board.goto(`${edge.baseURL}/kds`);
    await expect(board.locator('[data-outcome="ticket-waiting"]').first()).toBeVisible();
    const notes = () => board.evaluate(() => window.__notes);
    const toggle = board.locator('[data-outcome="kds-sound"]');
    await expect(toggle).toHaveText("Sound off");
    await toggle.click();
    await expect(toggle).toHaveText("Sound on");
    // The toggle rings once, two notes, so the cook hears it working.
    await expect.poll(notes).toBe(2);

    await addByName(till, "iced");
    await till.locator('[data-step="fireOrder"]').click();
    await expect.poll(notes).toBe(4);

    // Away and back, with the sound still live: the board comes on over food it already had, which
    // is not news. Nothing to wait for but the absence of a note, so the wait is a fixed one.
    await navigateTo(board, "/");
    await navigateTo(board, "/kds");
    await expect(board.locator('[data-outcome="ticket-waiting"]').first()).toBeVisible();
    await board.waitForTimeout(700);
    expect(await notes()).toBe(4);

    await board.reload();
    await expect(toggle).toHaveText("Sound on");
    await expect(board.getByText("Tap anywhere on the board to let it ring for new food.")).toBeVisible();
    await expect(board.locator('[data-outcome="ticket-waiting"]').first()).toBeVisible();
    await board.locator("h1").click();
    await expect(board.getByText("Tap anywhere on the board to let it ring for new food.")).toHaveCount(0);
    expect(await notes()).toBe(0);

    await addByName(till, "water");
    await till.locator('[data-step="fireOrder"]').click();
    await expect.poll(notes).toBe(2);
  } finally {
    await edge.stop();
  }
});

// A wrong bump is brought back from any board (ADR-0364). A guest pays at the counter and the kitchen
// brushes the card: the ticket leaves both boards and stands on the strip of each, a reload keeps it
// there, and one tap on the pass puts it back on the kitchen's board with its allergy note, which no
// board showed meanwhile. Once its time has passed the strip lets it go.
test("a ticket bumped by mistake comes back to every board with its note", async ({ context }) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    await pair(till, edge);
    await signIn(till, edge);
    await startWalkIn(till);
    await till.locator('[data-step="openNote"]').click();
    await till.locator("#line-note").fill("No peanuts");
    await addByName(till, "salad");
    await sendOrder(till);
    await navigateTo(till, "/counter");
    await till.locator('[data-step="charge"]').first().click();
    await till.locator('[data-step="payExact"]').click();
    await expect(till.locator('[data-outcome="settled"]')).toBeVisible();

    const board = await context.newPage();
    await board.goto(`${edge.baseURL}/kds`);
    const pass = await context.newPage();
    await pass.goto(`${edge.baseURL}/expo`);
    const card = board.locator('[data-step="onBump"]');
    await expect(card).toContainText("! No peanuts");
    const cardAt = await card.boundingBox();
    await card.click();
    await expect(card).toHaveCount(0);
    const offered = (page) => page.locator('[data-outcome="bumped-strip"] [data-step="recall"]');
    await expect(offered(board)).toContainText("Garden salad");
    await expect(offered(pass)).toContainText("Garden salad");
    await expect(board.getByText("No peanuts")).toHaveCount(0);

    await board.reload();
    await expect(offered(board)).toHaveCount(1);
    await offered(pass).click();
    await expect(card).toContainText("! No peanuts");
    expect(await card.boundingBox(), "the strip kept its place").toEqual(cardAt);
    await expect(offered(board)).toHaveCount(0);
    await expect(offered(pass)).toHaveCount(0);

    // A refusal takes the ticket off again and says why.
    await card.click();
    await expect(offered(board)).toHaveCount(1);
    await refusePost(board, "**/api/kds/recall", "RECALL_TOO_LATE");
    await offered(board).click();
    await expect(board.locator('[data-outcome="kds-bump-refused"]')).toContainText("too late");
    await expect(card).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// Choosing another station shows food that was already waiting, which is not news; food sent to the
// shown station still rings.
test("choosing another station does not ring for the food already there", async ({ context }) => {
  const edge = await startEdge("kitchen-stations");
  try {
    await countNotes(context);
    const till = await context.newPage();
    await pair(till, edge);
    await signIn(till, edge);
    await seatTable(till);
    await addByName(till, "salad");
    await sendOrder(till);

    const board = await context.newPage();
    await board.goto(`${edge.baseURL}/kds`);
    const tickets = board.locator('[data-step="onBump"]');
    await expect(tickets).toHaveCount(1);
    await board.locator('[data-outcome="kds-sound"]').click();
    const notes = () => board.evaluate(() => window.__notes);
    await expect.poll(notes).toBe(2);

    await board.getByRole("group", { name: "Kitchen stations" }).getByRole("button", { name: "Bar" }).click();
    await expect(tickets).toHaveCount(0);
    await board.getByRole("group", { name: "Kitchen stations" }).getByRole("button", { name: "Kitchen" }).click();
    await expect(tickets).toHaveCount(1);
    // Nothing to wait for but the absence of a note, so the wait is a fixed one.
    await board.waitForTimeout(700);
    expect(await notes()).toBe(2);

    // The bar's drink does not ring the kitchen's board; the kitchen's next dish does.
    await addByName(till, "iced");
    await till.locator('[data-step="fireOrder"]').click();
    await board.waitForTimeout(700);
    expect(await notes()).toBe(2);
    await addByName(till, "salad");
    await till.locator('[data-step="fireOrder"]').click();
    await expect.poll(notes).toBe(4);
  } finally {
    await edge.stop();
  }
});

// And the age survives a reload, which is the whole reason the edge records it.
//
// This is the assertion the backend change exists for. A board could have counted from the moment
// *it* first saw a ticket, and that works right up until the screen reloads — a crashed tab, a shift
// change, a second board brought online — at which point every ticket in the kitchen reads as brand
// new and the cook is told the opposite of the truth. `sales.order_line.fired` carries the time in
// its envelope, the projection keeps it, `/api/orders/live` returns it, so a board that has just
// started still counts from when the food was ordered.
//
// No fake clock here on purpose: the point is what the *edge* said, and a frozen page clock would
// be measuring against a time this test invented.
test("a kitchen board that reloads still knows when the food was ordered", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
    await navigateTo(page, "/kds");
    await expect(page.locator('[data-outcome="ticket-waited"]').first()).toBeVisible();

    // Everything the board held in memory is gone.
    await page.reload();
    await expect(page.locator('[data-outcome="ticket-waited"]').first()).toBeVisible();
    // Still a real elapsed reading rather than a blank: the time came back from the edge.
    await expect(page.locator('[data-outcome="ticket-waited"]').first()).toHaveText(/^\d+:\d{2}$/);
  } finally {
    await edge.stop();
  }
});

/**
 * Puts a board's live link where a test can cut it and hold it down, as a Wi-Fi blip does.
 *
 * Every `/ws` the page opens is routed through here and on to the real edge, and each is recorded
 * with the frames the edge sent on it (`heard[n]` for the n-th socket). Once `drop()` has cut the
 * socket that is open, the page's next one waits until `restore()`, so whatever the edge publishes
 * in between reaches this device on no socket at all. That leaves two ways for it to arrive: the
 * edge's replay after the position the board names, or a reload. `readsSinceRestore()` counts the
 * reloads, so a test can tell the two apart — from the restore on, because a till's actions while
 * the link is down take long enough that no boot read is still in flight by then.
 */
async function aLinkThatCanDrop(page) {
  const links = [];
  const heard = [];
  let reads = 0;
  let readsAtRestore = 0;
  let restore = () => {};
  let restored = null;
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/api/orders/live") {
      reads += 1;
    }
  });
  await page.routeWebSocket(
    (url) => url.pathname === "/ws",
    async (link) => {
      links.push(link);
      const frames = [];
      heard.push(frames);
      if (restored !== null) {
        await restored;
      }
      const edgeSide = link.connectToServer();
      edgeSide.onMessage((message) => {
        frames.push(message);
        link.send(message);
      });
    },
  );
  return {
    links,
    heard,
    reads: () => reads,
    readsSinceRestore: () => reads - readsAtRestore,
    async drop() {
      restored = new Promise((resolve) => {
        restore = resolve;
      });
      const count = links.length;
      await links[count - 1].close();
      // The board notices, and its next socket is waiting.
      await expect.poll(() => links.length).toBe(count + 1);
    },
    restore() {
      readsAtRestore = reads;
      restore();
    },
  };
}

// A kitchen board whose link drops for a moment still gets the food fired while it was gone, and it
// gets it from the edge's replay, not from a reload.
//
// The board hears the table open, which gives it a position. Its link drops, the till sends the
// order while it is down, and the board's next socket names that position. The fire reaches the
// board with no read of what is open, which is the difference between resuming and reloading.
test("a kitchen board that drops its link gets the food fired meanwhile, without reloading", async ({
  context,
}) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    await pair(till, edge);
    await signIn(till, edge);

    const board = await context.newPage();
    const link = await aLinkThatCanDrop(board);
    await board.goto(`${edge.baseURL}/kds`);
    await expect(board.getByText("Store connected")).toBeVisible();
    await seatTable(till);
    await addItem(till);
    // The board's first socket named no position, so the edge first said `resync`; the frames after
    // it are the stream's.
    const events = () =>
      link.heard[0].map((frame) => JSON.parse(frame)).filter((frame) => frame.type === "event");
    await expect.poll(() => events().length).toBeGreaterThan(0);
    const seen = events()[0];
    expect(typeof seen.stream_id, "every frame says which stream it is on").toBe("string");
    expect(typeof seen.sequence, "and where on it").toBe("number");
    await expect(board.locator('[data-outcome="ticket-waiting"]')).toHaveCount(0);

    await link.drop();
    await sendOrder(till);
    link.restore();

    await expect(board.locator('[data-outcome="ticket-waiting"]').first()).toBeVisible();
    const resumed = new URL(link.links[1].url()).searchParams;
    expect(resumed.get("stream_id")).toBe(seen.stream_id);
    expect(Number(resumed.get("after_sequence"))).toBeGreaterThanOrEqual(seen.sequence);
    const replayed = link.heard[1].map((frame) => JSON.parse(frame));
    expect(replayed.map((frame) => frame.event_type)).toContain("sales.order_line.fired");
    expect(replayed.some((frame) => frame.type === "resync"), "nothing was a gap").toBe(false);
    expect(link.readsSinceRestore(), "replayed, not reloaded").toBe(0);
  } finally {
    await edge.stop();
  }
});

// The path dies and nothing closes the socket, as when an access point loses its power: the board used
// to go on saying "Store connected" over an old board. Now no heartbeat arrives either, and the board
// connects again by itself and is sent what it missed (ADR-0365).
test("a kitchen board whose link dies without closing notices it and gets the food fired meanwhile", async ({
  context,
}) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    await pair(till, edge);
    await signIn(till, edge);

    const board = await context.newPage();
    const sockets = [];
    let dead = null;
    await board.routeWebSocket(
      (url) => url.pathname === "/ws",
      (socket) => {
        sockets.push(socket);
        socket.connectToServer().onMessage((message) => {
          if (socket !== dead) {
            socket.send(message);
          }
        });
      },
    );
    await board.goto(`${edge.baseURL}/kds`);
    await expect(board.getByText("Store connected")).toBeVisible();
    await seatTable(till);
    await addItem(till);

    dead = sockets.at(-1);
    await sendOrder(till);
    await expect(board.locator('[data-outcome="ticket-waiting"]').first()).toBeVisible({ timeout: 20_000 });
    expect(sockets.at(-1)).not.toBe(dead);
    await expect(board.getByText("Store connected")).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A board whose link drops before it has seen a single change has no position to name. It must not
// trust the live stream alone, so it reloads, and the food fired while it was gone is still there.
//
// The gap path through the real edge: the board asks to resume from nothing, the edge answers
// `resync` once the socket is subscribed, and the board makes the read a restarting device makes.
test("a kitchen board that drops its link before it heard anything reloads, and misses nothing", async ({
  context,
}) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    await pair(till, edge);
    await signIn(till, edge);

    const board = await context.newPage();
    const link = await aLinkThatCanDrop(board);
    await board.goto(`${edge.baseURL}/kds`);
    await expect(board.getByText("Store connected")).toBeVisible();
    await expect.poll(link.reads).toBeGreaterThan(0);
    const named = link.heard[0]
      .map((frame) => JSON.parse(frame))
      .filter((frame) => typeof frame.sequence === "number");
    expect(named, "the board has heard nothing it could name").toHaveLength(0);

    await link.drop();
    await seatTable(till);
    await addItem(till);
    await sendOrder(till);
    link.restore();

    await expect(board.locator('[data-outcome="ticket-waiting"]').first()).toBeVisible();
    const resumed = new URL(link.links[1].url()).searchParams;
    expect(resumed.get("stream_id"), "it has no stream to name").toBeNull();
    expect(resumed.get("after_sequence")).toBe("0");
    await expect.poll(() => link.heard[1].length).toBeGreaterThan(0);
    expect(JSON.parse(link.heard[1][0]).type, "the edge said it cannot resume the board").toBe(
      "resync",
    );
    expect(link.readsSinceRestore(), "so the board reloaded").toBeGreaterThan(0);
  } finally {
    await edge.stop();
  }
});

// A till that has just paired can be on the floor before its live link is up, and what happens
// meanwhile still reaches it.
//
// The link's first attempt is refused until the device pairs, and the retry that succeeds can come
// after the sign-in has read the store. Here that retry is held while a second screen seats a table
// and starts its order. The till names no position it does not have: the edge answers `resync` once
// the socket is subscribed, and the till reads again what is open, so its floor shows the table
// taken — with no reload of the page. Before, it asked for the live stream alone, and showed the
// table free until something reloaded it.
test("a till whose link opens after it reached the floor still hears what happened meanwhile", async ({
  context,
}) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    let open = () => {};
    const opened = new Promise((resolve) => {
      open = resolve;
    });
    const sockets = [];
    // Only a paired device's socket is held: the refusal before pairing reaches the edge as before.
    await till.routeWebSocket(
      (url) => url.pathname === "/ws",
      async (socket) => {
        if (socket.protocols().length > 1) {
          sockets.push(socket);
          await opened;
        }
        socket.connectToServer();
      },
    );
    let loads = 0;
    till.on("load", () => {
      loads += 1;
    });
    await pair(till, edge);
    await signIn(till, edge);
    await expect.poll(() => sockets.length).toBeGreaterThan(0);
    const firstDot = till.locator('[data-step="onCard"]').first().locator("span.rounded-full");
    await expect(firstDot).not.toHaveClass(/bg-occupied/);
    const loadsBefore = loads;

    // Another screen on the store takes the first table while the till's link is down.
    const other = await context.newPage();
    await other.goto(`${edge.baseURL}/`);
    await seatTable(other);
    await addItem(other);

    open();
    await expect(firstDot).toHaveClass(/bg-occupied/);
    const asked = new URL(sockets[0].url()).searchParams;
    expect(asked.get("stream_id"), "it has no position to name").toBeNull();
    expect(asked.get("after_sequence")).toBe("0");
    expect(loads, "read again, not reloaded").toBe(loadsBefore);
  } finally {
    await edge.stop();
  }
});

// What a till hears while it reads again after a `resync` is applied after the read, never under it.
//
// The read can be answered before a change the link then carries; applied in arrival order, the
// older answer would put the table back to free. Here the till's link opens late, as above, and the
// floor read its `resync` starts is answered at once but held back from the till while a second
// screen seats the first table. The till has heard the seating before the read lands, and still
// shows the table taken after it.
test("a till reading again after a resync does not undo what it heard meanwhile", async ({
  context,
}) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    let open = () => {};
    const opened = new Promise((resolve) => {
      open = resolve;
    });
    const carried = [];
    await till.routeWebSocket(
      (url) => url.pathname === "/ws",
      async (socket) => {
        if (socket.protocols().length > 1) {
          await opened;
        }
        socket.connectToServer().onMessage((message) => {
          carried.push(JSON.parse(String(message)).event_type);
          socket.send(message);
        });
      },
    );
    await pair(till, edge);
    await signIn(till, edge);
    const firstDot = till.locator('[data-step="onCard"]').first().locator("span.rounded-full");
    await expect(firstDot).not.toHaveClass(/bg-occupied/);

    // From here on, the floor read is answered by the edge at once and handed to the till later.
    let release = () => {};
    const released = new Promise((resolve) => {
      release = resolve;
    });
    let reached = () => {};
    const answered = new Promise((resolve) => {
      reached = resolve;
    });
    await till.route("**/api/floor", async (route) => {
      const response = await fetchWhole(route);
      reached();
      await released;
      await route.fulfill({ response });
    });
    open();
    await answered;

    const other = await context.newPage();
    await other.goto(`${edge.baseURL}/`);
    await seatTable(other);
    await expect.poll(() => carried.includes("sales.table.opened")).toBe(true);

    const landed = till.waitForResponse(
      (response) => new URL(response.url()).pathname === "/api/floor",
    );
    release();
    await landed;
    // One turn of the page's own loop, so the answer it was handed is applied before this looks.
    await till.evaluate(() => new Promise((resolve) => setTimeout(resolve, 0)));
    await expect(firstDot).toHaveClass(/bg-occupied/);
  } finally {
    await edge.stop();
  }
});

// A till that reloads still knows which tables have people at them.
//
// The floor is the home screen, and it drew every table free after a refresh. `GET /api/floor`
// served the published *plan* — areas, tables, stations — and no state, so a device learned
// occupancy only from the fan-out. A device that was not running when the guests sat down never saw
// those events, and a shift change, a crashed tab or a second till brought online all produce
// exactly that device.
//
// The consequence was not cosmetic: a server looking at the home screen would be told a table with
// people at it was free, and could seat guests on top of them.
//
// Asserts the *card*, not an API field, because what went wrong was what an operator saw.
test("a till that reloads still knows which tables are occupied", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await navigateTo(page, "/");

    const firstDot = page.locator('[data-step="onCard"]').first().locator("span.rounded-full");
    await expect(firstDot).toHaveClass(/bg-occupied/);

    // Everything this device folded from the fan-out is gone.
    await page.reload();
    await expect(page.locator('[data-outcome="floor"]').first()).toBeVisible();
    await expect(firstDot).toHaveClass(/bg-occupied/);
  } finally {
    await edge.stop();
  }
});

// The floor says how long each table has been seated, and a till that reloads still knows.
//
// A host reads it to know who is due a check and who is about to leave. The time is when the
// table's order opened, as the edge recorded it (`opened_time` on the live read), so a reload — or a
// second till switched on mid-service — shows the same figure rather than counting from its own
// start. Nothing shows for the first minute: "seated 0 min" says nothing.
test("the floor says how long a table has been seated, and a reload still knows", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.clock.install();
    await pair(page, edge);
    await signIn(page, edge);
    await seatTableAnswered(page);
    await navigateTo(page, "/");

    const seated = page.locator('[data-step="onCard"]').first().locator('[data-outcome="table-seated"]');
    await expect(seated).toHaveCount(0);
    await page.clock.fastForward(25 * 60_000);
    await expect(seated).toHaveText("Seated 25 min");

    await page.reload();
    await expect(page.locator('[data-outcome="floor"]').first()).toBeVisible();
    await expect(seated).toHaveText("Seated 25 min");
  } finally {
    await edge.stop();
  }
});

// Staff mark an item sold out, and every till stops selling it at once — then bring it back.
//
// The kitchen runs out mid-service. One till marks the iced tea sold out, a second till showing the
// menu greys it out without reloading, the mark survives a reload (it is the edge's, not the
// screen's), and the same tap brings it back.
test("an item marked sold out on one till stops selling on every till, until it is brought back", async ({
  context,
}) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    await pair(till, edge);
    await signIn(till, edge);
    await seatTable(till);

    const other = await context.newPage();
    await other.goto(`${edge.baseURL}/`);
    await untilStoreLoaded(other);
    await expect(other.locator('[data-outcome="floor"]').first()).toBeVisible();
    await other.locator('[data-step="onCard"]').nth(1).click();
    await answerGuests(other);
    await expect(other.locator('[data-outcome="order-open"]')).toBeVisible();
    await other.locator("#menu-search").fill("iced");
    const otherTea = other.locator('[data-step="onItem"]');
    await expect(otherTea).toHaveCount(1);
    await expect(otherTea).toBeEnabled();

    await till.locator('[data-step="startMarking"]').click();
    await till.locator("#menu-search").fill("iced");
    await till.locator('[data-step="toggleSoldOut"]').click();
    await expect(till.locator('[data-outcome="item-sold-out"]')).toHaveText("Sold out");

    // The other till, without reloading.
    await expect(otherTea).toBeDisabled();
    await expect(other.locator('[data-outcome="item-sold-out"]')).toHaveText("Sold out");

    // The edge's fact, not the screen's: a reload still has it.
    await other.reload();
    await untilStoreLoaded(other);
    await other.locator("#menu-search").fill("iced");
    await expect(other.locator('[data-step="onItem"]')).toBeDisabled();

    // The same tap brings it back, and it sells again.
    await till.locator('[data-step="toggleSoldOut"]').click();
    await expect(till.locator('[data-outcome="item-sold-out"]')).toHaveCount(0);
    await till.getByRole("button", { name: "Done" }).click();
    await expect(other.locator('[data-step="onItem"]')).toBeEnabled();
    await till.locator('[data-step="onItem"]').click();
    await expect(till.locator('[data-outcome="line-added"]').first()).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A choice the kitchen has run out of cannot be picked, and the dish still sells without it.
//
// A modifier is an item in the price book, so the search finds the extra cheese in marking mode and
// staff can mark it sold out. The pizza's picker then greys that choice out and says why, rather than
// offering a choice the edge refuses once the whole pizza has been built.
test("a modifier marked sold out cannot be chosen, and the dish still sells without it", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);

    await page.locator('[data-step="startMarking"]').click();
    await page.locator("#menu-search").fill("cheese");
    await page.locator('[data-step="toggleSoldOut"]').click();
    await expect(page.locator('[data-outcome="item-sold-out"]')).toHaveText("Sold out");
    await page.getByRole("button", { name: "Done" }).click();

    await page.locator("#menu-search").fill("margherita");
    await page.locator('[data-step="onItem"]').click();
    const cheese = page.locator('[data-step="chooseModifier"]', { hasText: "Extra cheese" });
    await expect(cheese).toBeDisabled();
    await expect(cheese).toContainText("Sold out");

    await page.locator('[data-step="chooseModifier"]').first().click();
    await page.locator('[data-step="confirmItem"]').click();
    await expect(page.locator('[data-outcome="line-modifiers"]').first()).toBeVisible();
    await expect(page.locator('[data-outcome="line-modifiers"]').first()).not.toContainText(
      "Extra cheese",
    );
  } finally {
    await edge.stop();
  }
});

// A choice that costs more is charged: the picker says "+ 40,000₫", and the line, the check and
// everything after them carry it (pilot run 2, N2). A table's line is priced by the device from the
// menu it holds (ADR-0063), so a till that sent the dish's own price alone charged a large pizza at
// the small one's price.
test("a chosen modifier's price is charged on the line and the check", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);

    await page.locator("#menu-search").fill("margherita");
    await page.locator('[data-step="onItem"]').click();
    const large = page.locator('[data-step="chooseModifier"]', { hasText: "Size — 30cm" });
    await expect(large).toContainText("+ VND 40,000");
    await large.click();
    await page.locator('[data-step="confirmItem"]').click();

    // 149,000₫ for the pizza and 40,000₫ for the size.
    const line = page.locator('[data-outcome="line-added"]').first();
    await expect(line.locator('[data-outcome="line-modifiers"]')).toHaveText("Size — 30cm");
    await expect(line).toContainText("VND 189,000");
  } finally {
    await edge.stop();
  }
});

// Option groups with their rules on the link (`POS_DEMO_PROFILE=options`, ADR-0291): a half-and-half
// pizza asks two halves, each named "½", charged at the dearer one; extra cheese can be taken up to
// three times and says how many; a kitchen note says it is for the kitchen only. The Add button
// says what the line comes to, and the edge, pricing it with `pos-core`, records the same figure.
test("a half-and-half pizza is charged at the dearer half, with cheese twice and a kitchen note", async ({ page }) => {
  const edge = await startEdge("options");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);

    await page.locator("#menu-search").fill("half");
    await page.locator('[data-step="onItem"]').click();
    const choice = (name) => page.locator('[data-step="chooseModifier"]', { hasText: name });
    const add = page.locator('[data-step="confirmItem"]');
    await expect(page.locator('[data-option-group]').first()).toContainText("charged at the dearer half");
    await expect(choice("½ Margherita")).toBeVisible();
    // Add stays enabled (ADR-0321 decision 2): pressed with no half chosen, it adds nothing, moves
    // focus to the halves and says there what they are short; one half on, the word says one more.
    await expect(add).toBeEnabled();
    await add.click();
    const short = page.locator("[data-choice-gap]");
    await expect(short).toBeFocused();
    await expect(short).toContainText("choose 2 more to add this");
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(0);
    await choice("½ Margherita").click();
    await expect(short.locator('[data-outcome="choice-gap"]')).toContainText("choose one more");
    await choice("½ Pepperoni").click();
    await expect(short).toHaveCount(0);
    await choice("Extra cheese").click();
    await choice("Extra cheese").click();
    await expect(choice("Extra cheese").locator('[data-outcome="option-quantity"]')).toHaveText("×2");
    await expect(page.locator('[data-option-group]', { hasText: "Notes" })).toContainText("for the kitchen only");
    await choice("No onion").click();

    // The dearer half, 169,000₫, and two cheeses at 25,000₫.
    await expect(add).toBeEnabled();
    await expect(add).toContainText("VND 219,000");
    await add.click();
    const line = page.locator('[data-outcome="line-added"]').first();
    await expect(line).toContainText("VND 219,000");
  } finally {
    await edge.stop();
  }
});

// An option that is an item with groups of its own asks them under it (ADR-0291 decision 5): the
// pizza's drink, a lemonade, asks its ice, preselected, indented under it, and taking the lemonade
// off takes its ice with it.
test("an option's own groups open under it, preselected, and leave with it", async ({ page }) => {
  const edge = await startEdge("options");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);

    await page.locator("#menu-search").fill("half");
    await page.locator('[data-step="onItem"]').click();
    const choice = (name) => page.locator('[data-step="chooseModifier"]', { hasText: name });
    await choice("Lemonade").click();
    const nested = page.locator('[data-nested-under]');
    await expect(nested).toContainText("For Lemonade");
    await expect(nested.locator('[data-step="chooseModifier"]', { hasText: "Normal ice" })).toHaveAttribute("aria-pressed", "true");
    await nested.locator('[data-step="chooseModifier"]', { hasText: "No ice" }).click();
    await expect(nested.locator('[data-step="chooseModifier"]', { hasText: "No ice" })).toHaveAttribute("aria-pressed", "true");
    await expect(page.locator('[data-step="confirmItem"]')).toContainText("VND 20,000");

    await choice("Lemonade").click();
    await expect(nested).toHaveCount(0);

    // Chosen again, with the halves, the line goes to the edge as a tree (`modifier_choices`), the
    // ice under the lemonade, and the edge takes and prices it: the dearer half and the lemonade.
    await choice("Lemonade").click();
    await nested.locator('[data-step="chooseModifier"]', { hasText: "No ice" }).click();
    await choice("½ Margherita").click();
    await choice("½ Pepperoni").click();
    const sent = page.waitForRequest((request) => request.method() === "POST" && /\/api\/tables\/[^/]+\/lines$/.test(new URL(request.url()).pathname));
    await page.locator('[data-step="confirmItem"]').click();
    const body = (await sent).postDataJSON();
    expect(body.modifier_choices.map((each) => each.parent_index ?? null)).toEqual([null, 0, null, null]);
    const line = page.locator('[data-outcome="line-added"]').first();
    await expect(line).toContainText("VND 189,000");
  } finally {
    await edge.stop();
  }
});

// A line's options read as a tree wherever the line is (ADR-0291): on the order screen and the kitchen
// board, a half reads "½", a second cheese "×2", the lemonade's ice is indented under the lemonade,
// and the preset note is marked as the kitchen's. The board reads them from the line the edge
// recorded, so it holds after the till reads the open orders again.
test("the order screen and the kitchen board show a line's options nested, halves as ½", async ({ page }) => {
  const edge = await startEdge("options");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);

    await page.locator("#menu-search").fill("half");
    await page.locator('[data-step="onItem"]').click();
    const choice = (name) => page.locator('[data-step="chooseModifier"]', { hasText: name });
    await choice("½ Margherita").click();
    await choice("½ Pepperoni").click();
    await choice("Extra cheese").click();
    await choice("Extra cheese").click();
    await choice("Lemonade").click();
    await page.locator('[data-nested-under] [data-step="chooseModifier"]', { hasText: "No ice" }).click();
    await choice("No onion").click();
    await page.locator('[data-step="confirmItem"]').click();

    const rows = page.locator('[data-outcome="line-modifiers"]').first();
    await expect(rows).toContainText("½ Margherita");
    await expect(rows).toContainText("Extra cheese ×2");
    await expect(rows.locator('[data-choice-depth="2"]')).toHaveText("› No ice");
    await expect(rows.locator('[data-outcome="choice-kitchen-only"]')).toHaveCount(1);

    await sendOrder(page);
    await page.reload();
    await navigateTo(page, "/kds");
    const ticket = page.locator('[data-outcome="ticket-modifiers"]').first();
    await expect(ticket).toContainText("½ Pepperoni");
    await expect(ticket).toContainText("Extra cheese ×2");
    await expect(ticket.locator('[data-choice-depth="2"]')).toContainText("No ice");
    await expect(ticket.locator('[data-outcome="choice-kitchen-only"]')).toHaveCount(1);
  } finally {
    await edge.stop();
  }
});

// A combo's sheet is modal on a terminal too (ADR-0321 decision 2): Escape and a tap on the washed-out
// screen around it both cancel, adding nothing, and Add pressed with a slot empty says which.
test("a combo's sheet on a terminal is modal, cancels on Escape or the wash, and names an empty slot", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);

    await page.locator("#menu-search").fill("lunch");
    const sheet = page.locator("dialog[open]");
    await page.locator('[data-step="onItem"]').click();
    await expect(sheet.locator('[data-outcome="combo-sheet"]')).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(sheet).toHaveCount(0);

    await page.locator('[data-step="onItem"]').click();
    await sheet.click({ position: { x: 8, y: 8 } });
    await expect(sheet).toHaveCount(0);

    await page.locator('[data-step="onItem"]').click();
    await page.locator('[data-step="chooseModifier"]', { hasText: "Spring rolls" }).click();
    await page.locator('[data-step="confirmItem"]').click();
    await expect(page.locator("[data-choice-gap]")).toContainText("Drink");
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(0);
    await page.locator('[data-step="chooseModifier"]', { hasText: "Hot coffee" }).click();
    await page.locator('[data-step="confirmItem"]').click();
    await expect(sheet).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(1);
    await expect(page.locator('[data-outcome="line-added"]')).toContainText("Lunch set");
  } finally {
    await edge.stop();
  }
});

// The kitchen marks a dish sold out, every till stops selling it, and the kitchen brings it back.
//
// The cook is usually the first to know something has run out. The board's own panel makes the
// same mark a till makes, so a till showing the menu greys the dish out without reloading, and the
// panel's "sold out now" list is where the kitchen brings it back from.
test("the kitchen marks a dish sold out, a till stops selling it, and the kitchen brings it back", async ({
  context,
}) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    await pair(till, edge);
    await signIn(till, edge);
    // The till hears the board's mark on its live link, which retries on a back-off after its
    // refusal before pairing and can still be down here; a mark made then never reaches it.
    await expect(till.getByText("Store connected")).toBeVisible();
    await seatTable(till);
    await till.locator("#menu-search").fill("iced");
    const tea = till.locator('[data-step="onItem"]');
    await expect(tea).toBeEnabled();

    const board = await context.newPage();
    await board.goto(`${edge.baseURL}/kds`);
    await board.locator('[data-step="openSoldOut"]').click();
    await expect(board.locator('[data-outcome="kds-sold-out"]')).toHaveCount(0);
    await board.locator("#kds-sold-out-search").fill("iced");
    await expect(board.locator('[data-step="markSoldOut"]')).toHaveCount(1);
    await board.locator('[data-step="markSoldOut"]').click();
    await expect(board.locator('[data-outcome="kds-sold-out"]')).toHaveText("Iced tea");
    // Off the list of dishes to mark once it is marked.
    await expect(board.locator('[data-step="markSoldOut"]')).toHaveCount(0);

    // The till, without reloading.
    await expect(tea).toBeDisabled();
    await expect(till.locator('[data-outcome="item-sold-out"]')).toHaveText("Sold out");

    await board.locator('[data-step="bringBack"]').click();
    await expect(board.locator('[data-outcome="kds-sold-out"]')).toHaveCount(0);
    await expect(tea).toBeEnabled();
  } finally {
    await edge.stop();
  }
});

// Guests move to another table and take their order with them.
//
// A till, the floor on a second device, and the kitchen board share one edge. The server moves
// table 1's guests to table 2 with a drink already sent. The till lands on table 2, says where the
// guests came from, and still has the drink; the floor shows table 1 waiting to be cleared and
// table 2 seated; the kitchen's ticket for the drink names table 2. The other two devices follow
// without reloading. Moving them back is refused until table 1 is cleared, as the floor tells it.
test("guests move to another table with their order, and every screen follows them", async ({
  context,
}) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    await pair(till, edge);
    await signIn(till, edge);
    const floor = await context.newPage();
    await floor.goto(`${edge.baseURL}/`);
    await expect(floor.locator('[data-outcome="floor"]')).toBeVisible();
    const board = await context.newPage();
    await board.goto(`${edge.baseURL}/kds`);

    await seatTable(till);
    await expect(till.locator('[data-outcome="order-open"]')).toHaveText("Table 1");
    await addByName(till, "iced");
    await sendOrder(till);
    const ticket = board.locator('[data-step="onBump"]');
    await expect(ticket).toContainText("Table 1");

    await till.locator('[data-step="openMove"]').click();
    const offered = till.locator('[data-step="moveTo"]');
    await expect(offered.first()).toBeVisible();
    // Only the free tables: never the table they are at.
    await expect(offered.filter({ hasText: "Table 1" })).toHaveCount(0);
    await offered.filter({ hasText: "Table 2" }).click();

    await expect(till.locator('[data-outcome="order-open"]')).toHaveText("Table 2");
    await expect(till.locator('[data-outcome="table-moved"]')).toHaveText("Moved from table 1");
    await expect(till.locator('[data-outcome="line-fired"]')).toHaveCount(1);

    const card = (label) => floor.locator('[data-step="onCard"]', { hasText: `Table ${label}` });
    await expect(card(1)).toContainText("Needs cleaning");
    await expect(card(2)).toContainText("Occupied");
    await expect(ticket).toContainText("Table 2");

    // Table 1 is not free until somebody clears it, so it is not offered as a way back.
    await till.locator('[data-step="openMove"]').click();
    await expect(offered.first()).toBeVisible();
    await expect(offered.filter({ hasText: "Table 1" })).toHaveCount(0);
    await card(1).click();
    await expect(card(1)).toContainText("Free");
    await expect(offered.filter({ hasText: "Table 1" })).toHaveCount(1);
  } finally {
    await edge.stop();
  }
});

// The guest count is a step of seating a dine-in table (ADR-0192): the default package's flow asks
// it as an optional step, so the pad offers Skip. The count rides the seat; Skip seats the table with
// the count unknown, as every seat did before; Cancel leaves the table free.
test("a free table asks how many guests, the count rides the seat, and Skip seats it without one", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    const seats = [];
    page.on("request", (request) => {
      if (request.method() === "POST" && /\/api\/tables\/[^/]+\/seat$/.test(new URL(request.url()).pathname)) {
        seats.push(request.postData() ?? "");
      }
    });
    const card = (label) => page.locator('[data-step="onCard"]', { hasText: `Table ${label}` });
    const pad = page.locator('[data-outcome="guest-pad"]');

    await card(1).click();
    await expect(pad).toContainText("Table 1: how many guests?");
    await pad.getByRole("button", { name: "Cancel" }).click();
    await expect(pad).toHaveCount(0);
    await expect(card(1)).toContainText("Free");

    await card(1).click();
    await answerGuests(page, 4);
    await expect(page.locator('[data-outcome="order-open"]')).toHaveText("Table 1");
    await expect.poll(() => seats).toEqual(['{"guest_count":4}']);

    await navigateTo(page, "/");
    await card(2).click();
    await page.locator('[data-step="skipGuests"]').click();
    await expect(page.locator('[data-outcome="order-open"]')).toHaveText("Table 2");
    await expect.poll(() => seats).toEqual(['{"guest_count":4}', ""]);
    // Optional: nothing waits for it.
    await addItem(page);
    await expect(page.locator('[data-outcome="flow-waits"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// A package can make the guest count required (`POS_DEMO_PROFILE=guests-required`): the pad offers
// no Skip, and the first line waits for the count. A table seated with none by another device is
// held on this till, which names the step and asks for the count in place (ADR-0254), and by the edge,
// which refuses the line and names it; the count given there lets the first dish go.
test("a required guest count is asked with no Skip, and a table seated without one is asked its count in place", async ({
  page,
}) => {
  const edge = await startEdge("guests-required");
  try {
    // This package's flow has a condition to answer, so the till fetches its rules module, as
    // WebAssembly from the edge it is embedded in, once the store has loaded (ADR-0193 decision 2).
    const fetched = page.waitForResponse((response) => new URL(response.url()).pathname.endsWith(".wasm"));
    await pair(page, edge);
    await signIn(page, edge);
    const module = await fetched;
    expect(module.status()).toBe(200);
    expect(module.headers()["content-type"]).toBe("application/wasm");
    const card = (label) => page.locator('[data-step="onCard"]', { hasText: `Table ${label}` });
    const pad = page.locator('[data-outcome="guest-pad"]');
    const header = page.locator('[data-outcome="order-open"]');

    await card(1).click();
    await expect(pad).toContainText("The store asks how many guests before the table is seated.");
    await expect(page.locator('[data-step="skipGuests"]')).toHaveCount(0);
    await answerGuests(page, 3);
    await expect(header).toHaveText("Table 1");
    await addItem(page);
    await expect(page.locator('[data-outcome="flow-waits"]')).toHaveCount(0);

    // Table 2, seated by another device that gave no count: this till hears it on its live link.
    await navigateTo(page, "/");
    const tableTwo = await page.evaluate(() =>
      fetch("/api/floor", {
        headers: { authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}` },
      })
        .then((response) => response.json())
        .then((body) => body.floor.areas.flatMap((area) => area.tables).find((table) => table.label === "2").table_id),
    );
    const seated = await page.evaluate(
      (tableId) =>
        fetch(`/api/tables/${tableId}/seat`, {
          method: "POST",
          headers: { authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}` },
        }).then((response) => response.status),
      tableTwo,
    );
    expect(seated).toBe(200);
    await expect(card(2)).toContainText("Occupied");
    await card(2).click();
    await expect(header).toHaveText("Table 2");
    // The till asks for the count in place (ADR-0254) rather than "give the table back".
    const asked = page.locator('[data-outcome="guests-asked"]');
    await expect(asked).toContainText("This table has no guest count");
    await expect(asked).toContainText("How many guests?");
    await expect(page.locator('[data-outcome="flow-waits"]')).toHaveCount(0);
    await expect(page.locator('[data-step="onItem"]').first()).toBeDisabled();

    // A till that reloads learns from the floor read that the table was seated without a count
    // (`guest_counts`, beside `seated_times`), and asks for it in place at once.
    await page.reload();
    await expect(header).toHaveText("Table 2");
    await expect(asked).toContainText("How many guests?");
    await expect(page.locator('[data-step="onItem"]').first()).toBeDisabled();

    // A till reading an edge older than `guest_counts` does not know the count, so it holds nothing
    // back; the edge refuses, naming the step in words, and the till then asks for the count in place.
    await page.route(/\/api\/floor$/, async (route) => {
      const response = await route.fetch();
      const body = await response.json();
      delete body.guest_counts;
      await route.fulfill({ response, json: body, headers: { ...response.headers(), etag: "" } });
    });
    await page.reload();
    await expect(header).toHaveText("Table 2");
    await page.locator('[data-step="onItem"]').first().click();
    await expect(page.getByRole("alert")).toContainText("puts another step first (the guest count)");
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(0);
    await expect(asked).toContainText("How many guests?");

    // One tap on the count records it on the table's order, and the first dish goes.
    await asked.locator('[data-step="countGuests"]').nth(3).click();
    await expect(asked).toHaveCount(0);
    await addItem(page);
  } finally {
    await edge.stop();
  }
});

// A till's live link is refused until the device pairs, and each refusal doubles its wait, up to five
// seconds. It used to wait that out after pairing, so a till that signed in quickly could seat a
// table inside the wait; the read its first connect made could not say how many guests sat at a table
// with nothing ordered yet, and the count the flow requires was never asked (CI run 51268888963).
// The link now connects the moment the device pairs. Here the pair screen is left open until the
// link has been refused four times (its next try five seconds away), so the window is reliably open.
test("a till that pairs after its link has backed off hears a table seated at once", async ({ page }) => {
  const edge = await startEdge("guests-required");
  try {
    let sockets = 0;
    page.on("websocket", () => {
      sockets += 1;
    });
    await page.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
    await expect.poll(() => sockets, { timeout: 15_000 }).toBeGreaterThanOrEqual(5);
    await page.locator("#pair-submit").click();
    await expect(page).toHaveURL(/\/signin$/);
    await signIn(page, edge);

    const tableTwo = await page.evaluate(() =>
      fetch("/api/floor", {
        headers: { authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}` },
      })
        .then((response) => response.json())
        .then((body) => body.floor.areas.flatMap((area) => area.tables).find((table) => table.label === "2").table_id),
    );
    const seated = await page.evaluate(
      (tableId) =>
        fetch(`/api/tables/${tableId}/seat`, {
          method: "POST",
          headers: { authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}` },
        }).then((response) => response.status),
      tableTwo,
    );
    expect(seated).toBe(200);
    const card = page.locator('[data-step="onCard"]', { hasText: "Table 2" });
    await expect(card).toContainText("Occupied");
    await card.click();
    await expect(page.locator('[data-outcome="order-open"]')).toHaveText("Table 2");
    await expect(page.locator('[data-outcome="guests-asked"]')).toContainText("This table has no guest count");
  } finally {
    await edge.stop();
  }
});

// A package's reactions run on the till under the signed-in person's permissions
// (`POS_DEMO_PROFILE=reactions`, ADR-0193 decision 5): a bill opened on an order with a line prints
// its check by itself, once the edge confirmed the bill; a seat would print an X report, which this
// person may not print, so the till never sends it.
test("a reaction prints the check when the bill opens, and one the person may not run is never sent", async ({
  page,
}) => {
  const edge = await startEdge("reactions");
  try {
    const sent = [];
    page.on("request", (request) => {
      const path = new URL(request.url()).pathname;
      if (request.method() === "POST" && (path.endsWith("/check/print") || path.endsWith(":print_x"))) {
        sent.push(path);
      }
    });
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
    await expect(page.locator('[data-outcome="writes-pending"]')).toHaveCount(0);
    expect(sent).toEqual([]);

    const printed = page.waitForRequest((request) => new URL(request.url()).pathname.endsWith("/check/print"));
    await page.locator('[data-step="takePayment"]').click();
    await expect(page).toHaveURL(/\/table\/[^/]+\/pay$/);
    await printed;
    await page.waitForLoadState("networkidle");
    expect(sent).toHaveLength(1);
    expect(sent[0]).toMatch(/\/check\/print$/);
  } finally {
    await edge.stop();
  }
});

// A package's own kind of record (`POS_DEMO_PROFILE=custom-data`, ADR-0194): a reservation is
// entered on the Records screen, listed with the labels the tenant's grid gives it (ADR-0043),
// its slip asked for, changed, and refused by the edge when its required party size is left out.
test("a reservation is entered and changed on the till, labelled from the tenant's grid", async ({ page }) => {
  const edge = await startEdge("custom-data");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/records");
    await expect(page.getByRole("button", { name: "Reservation", exact: true })).toBeVisible();
    const rows = page.locator('[data-step="chooseRecord"]');

    await page.locator('[data-step="newRecord"]').click();
    await page.getByLabel("Party size").fill("4");
    await page.getByLabel("Occasion").selectOption({ label: "Birthday" });
    await page.locator('[data-step="saveRecord"]').click();
    await expect(page.locator('[data-outcome="record-saved"]')).toBeVisible();
    await expect(rows.first()).toHaveText("4 · Birthday");

    // Its slip prints what the store's receipt template says (ADR-0207); this store has a template
    // and no printer, and the till says which.
    const slip = page.waitForRequest((request) => new URL(request.url()).pathname.endsWith("/slip"));
    await page.locator('[data-step="printSlip"]').click();
    await slip;
    await expect(page.locator('[data-outcome="record-slip"]')).toHaveText("No printer is set up for this store");

    await rows.first().click();
    await page.getByLabel("Party size").fill("6");
    await page.locator('[data-step="saveRecord"]').click();
    await expect(page.locator('[data-outcome="record-saved"]')).toBeVisible();
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toHaveText("6 · Birthday");

    await page.locator('[data-step="newRecord"]').click();
    await page.getByLabel("Occasion").selectOption({ label: "Business" });
    await page.locator('[data-step="saveRecord"]').click();
    await expect(page.locator('[data-outcome="record-refused"]')).toHaveText(
      "The store refused a value. Check each field and save again.",
    );
    await expect(rows).toHaveCount(1);

    // A reload reads the records back from the edge.
    await page.reload();
    await expect(rows.first()).toHaveText("6 · Birthday");
  } finally {
    await edge.stop();
  }
});

// A personal value's path on the till (ADR-0206), with a made-up note: the save waits for the
// consent box, the note is never drawn again or answered by any route but the subject read, the
// employee without `data.personal.read` is not offered it, the manager who holds it reads it back,
// and the edge's log never carries it. The slip of the save is asked for; what its paper holds (the
// note only on the person's copy) is `crates/pos-edge/tests/record_slip.rs`'s, as this store has no
// printer.
test("a personal value is saved behind its consent, never echoed, and read back only by a reader", async ({ page }) => {
  const edge = await startEdge("custom-data");
  const note = "DEMO-ONLY note 0000";
  const answered = [];
  page.on("response", async (response) => {
    const path = new URL(response.url()).pathname;
    if (path.startsWith("/api/") && !path.startsWith("/api/subjects/")) {
      answered.push(await response.text().catch(() => ""));
    }
  });
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/records");
    await page.locator('[data-step="newRecord"]').click();
    await page.getByLabel("Party size").fill("2");
    await page.getByLabel("Contact note").fill(note);
    const save = page.locator('[data-step="saveRecord"]');
    await expect(save).toBeDisabled();
    await page.getByLabel("The guest agreed: keep a contact note for this reservation").check();
    await save.click();
    await expect(page.locator('[data-outcome="record-saved"]')).toBeVisible();
    await expect(page.locator("body")).not.toContainText(note);

    // The save's own slip is asked for; this store has a template and no printer.
    await page.locator('[data-step="printSlip"]').click();
    await expect(page.locator('[data-outcome="record-slip"]')).toHaveText("No printer is set up for this store");

    // The employee does not hold `data.personal.read`: the record says a value is held, and offers
    // no way to show it.
    await page.locator('[data-step="chooseRecord"]').first().click();
    await expect(page.locator('[data-outcome="personal-held"]')).toHaveText("A personal value is held. It is not shown.");
    await expect(page.getByLabel("Contact note")).toHaveValue("");
    await expect(page.locator('[data-step="showPersonal"]')).toHaveCount(0);

    // The manager holds it, and reads the note back.
    await page.getByRole("button", { name: "Sign out" }).click();
    await page.locator("#signin-code").fill(edge.managerCode);
    await page.locator("#signin-pin").fill(edge.managerPin);
    await page.locator('[data-step="submit"]').click();
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
    await navigateTo(page, "/records");
    await page.locator('[data-step="chooseRecord"]').first().click();
    await page.locator('[data-step="showPersonal"]').click();
    await expect(page.locator('[data-outcome="personal-held"]')).toHaveText(note);

    expect(answered.filter((body) => body.includes(note))).toEqual([]);
    expect(edge.log()).not.toContain(note);
  } finally {
    await edge.stop();
  }
});

// The floor and a table's order screen stay mounted (`ui/src/screens/kept.tsx`), and a switch only
// shows one and hides the other. The order screen never shows one table's lines, figure or refusal
// on another: before the new table's figure lands it shows the dash. And while it is hidden it
// neither writes nor reads.
test("the order screen kept beside the floor never shows the last table's lines, figure or refusal", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    const header = page.locator('[data-outcome="order-open"]');
    const total = page.locator('[data-outcome="check-total"]');
    const lines = page.locator('[data-outcome="line-added"]');
    const card = (label) => page.locator('[data-step="onCard"]', { hasText: `Table ${label}` });

    // Table 1: a salad, and a send the edge refuses.
    await seatTable(page);
    await expect(header).toHaveText("Table 1");
    await addStarter(page);
    await expect(total).toContainText("97,900");
    await refusePost(page, "**/api/orders/*/fire", "TRANSITION_REFUSED");
    await page.locator('[data-step="fireOrder"]').click();
    await expect(page.getByRole("alert")).toContainText("That is not possible right now");
    await page.unroute("**/api/orders/*/fire");
    // The refused send puts the line back, and the screen reads the figure again once that is drawn:
    // a read of the screen while it shows, so the count of what the hidden screen does starts after.
    // So does the salad's own event, which arrives on the live link, not as a request the network
    // wait sees: its line is still sending until then, and its arrival reads the figure again.
    await expect(page.locator('[data-outcome="writes-pending"]')).toHaveCount(0);
    await page.waitForLoadState("networkidle");

    // On the floor the order screen is hidden: it writes nothing and reads nothing.
    const whileHidden = [];
    const record = (request) => whileHidden.push(`${request.method()} ${new URL(request.url()).pathname}`);
    page.on("request", record);
    await navigateTo(page, "/");
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
    await expect(header).toBeHidden();
    page.off("request", record);
    expect(whileHidden.filter((request) => request.startsWith("POST") || request.endsWith("/check"))).toEqual([]);

    // Table 2: no refusal, none of table 1's lines, and its own iced tea.
    await card(2).click();
    await answerGuests(page);
    await expect(header).toHaveText("Table 2");
    await expect(page.getByRole("alert")).toHaveCount(0);
    await expect(lines).toHaveCount(0);
    await addByName(page, "iced");
    await expect(lines).toHaveCount(1);
    await expect(total).toContainText("43,450");
    const iced = (await lines.first().textContent()) ?? "";

    // Back to table 1 with its figure held: the dash, never table 2's figure, and table 1's lines.
    let release = () => {};
    const released = new Promise((resolve) => {
      release = resolve;
    });
    await page.route("**/api/tables/*/check", async (route) => {
      await released;
      await route.continue();
    });
    await navigateTo(page, "/");
    await card(1).click();
    await expect(header).toHaveText("Table 1");
    await expect(lines).toHaveCount(1);
    await expect(lines.first()).not.toHaveText(iced);
    await expect(total).toContainText("—");
    await expect(total).not.toContainText("43,450");
    release();
    await expect(total).toContainText("97,900");
  } finally {
    await edge.stop();
  }
});

// Marking a dish sold out paints first (ADR-0196 decision 1): it shows sold out before the edge
// answers. A refusal puts it back with its sentence (substituted: the real edge marks any dish it
// knows); a mark whose answer is lost is put back and the menu is read again, which finds it marked.
test("a dish marked sold out shows at once, a refusal puts it back, a lost answer reads the menu", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await page.locator('[data-step="startMarking"]').click();
    await page.locator("#menu-search").fill("iced");
    const mark = page.locator('[data-step="toggleSoldOut"]');

    await refusePost(page, "**/api/menu/*/sold-out", "TRANSITION_REFUSED");
    await mark.click();
    await expect(page.getByRole("alert").first()).toContainText("That is not possible right now");
    await expect(page.locator('[data-outcome="item-sold-out"]')).toHaveCount(0);
    await page.unroute("**/api/menu/*/sold-out");

    const held = await holdPost(page, "**/api/menu/*/sold-out");
    await mark.click();
    await held.sent;
    await expect(page.locator('[data-outcome="item-sold-out"]')).toHaveText("Sold out");
    const answered = page.waitForResponse((response) => response.url().endsWith("/sold-out"));
    held.release();
    await answered;

    let restores = 0;
    let lost = () => {};
    const answerLost = new Promise((resolve) => {
      lost = resolve;
    });
    await page.route("**/api/menu/*/restore", async (route) => {
      restores += 1;
      await route.fetch();
      await route.abort("connectionreset");
      lost();
    });
    await mark.click();
    await expect(page.locator('[data-outcome="item-sold-out"]')).toHaveCount(0);
    // The request leaves after the frame that shows the change (ADR-0208), and only once.
    await answerLost;
    await expect.poll(() => restores).toBe(1);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// Clearing a table paints first: the card shows free at once. A clean whose answer never reached the
// edge is put back and the floor is read again, which still needs cleaning; a lost answer is read
// again and found made.
test("a table cleared shows free at once, and a lost or unsent clean is read again", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aSettledTable(page);
    await navigateTo(page, "/");
    const card = page.locator('[data-step="onCard"]', { hasText: "Table 1" });
    await expect(card).toContainText("Needs cleaning");

    await page.route("**/api/tables/*/clean", (route) => route.abort("connectionreset"));
    await card.click();
    await expect(page.getByRole("alert").first()).toBeVisible();
    await expect(card).toContainText("Needs cleaning");
    await page.unroute("**/api/tables/*/clean");

    let cleans = 0;
    await page.route("**/api/tables/*/clean", async (route) => {
      cleans += 1;
      await route.fetch();
      await route.abort("connectionreset");
    });
    await card.click();
    await expect(card).toContainText("Free");
    // The request leaves after the frame that paints the change (ADR-0208), so it is counted once
    // it has left, and the floor is read again after its answer is lost.
    await expect.poll(() => cleans).toBe(1);
    await expect(card).toContainText("Free");
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// Giving a table back paints first: the floor holds it free at once. A refusal puts it back seated
// with its sentence (substituted: the real edge releases any table with nothing sold); a release
// whose answer is lost is read again and found made.
test("a table given back shows free at once, a refusal keeps it seated, a lost answer is read again", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    const release = page.locator('[data-step="releaseTable"]');
    await refusePost(page, "**/api/tables/*/release", "TRANSITION_REFUSED");
    await release.click();
    await expect(page.getByRole("alert").first()).toContainText("That is not possible right now");
    await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
    await page.unroute("**/api/tables/*/release");

    let releases = 0;
    await page.route("**/api/tables/*/release", async (route) => {
      releases += 1;
      await route.fetch();
      await route.abort("connectionreset");
    });
    await release.click();
    await navigateTo(page, "/");
    await expect(page.locator('[data-step="onCard"]', { hasText: "Table 1" })).toContainText("Free");
    await expect.poll(() => releases).toBe(1);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// Opening a bill paints first: the table waits for payment at once. An opening whose answer is lost
// is read again and found made, so the next Take payment finds that bill rather than asking again.
test("a bill opened whose answer is lost is read again, and is not opened twice", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
    let opens = 0;
    await page.route("**/api/tables/*/bill", async (route) => {
      if (route.request().method() !== "POST") {
        await route.fallback();
        return;
      }
      opens += 1;
      await route.fetch();
      await route.abort("connectionreset");
    });
    await page.locator('[data-step="takePayment"]').click();
    await expect(page.getByRole("alert").first()).toBeVisible();
    await navigateTo(page, "/");
    await expect(page.locator('[data-step="onCard"]', { hasText: "Table 1" })).toContainText("Awaiting payment");
    await page.locator('[data-step="onCard"]', { hasText: "Table 1" }).click();
    await page.locator('[data-step="takePayment"]').click();
    await expect(page.locator('[data-step="payCash"]')).toBeEnabled();
    await expect.poll(() => opens).toBe(1);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// A table seated by mistake goes back to the floor, and every till follows (ADR-0163).
//
// Before this a seated table left the floor only by a bill, and a bill on nothing could never be
// paid, so the table stayed taken. With nothing sold on it, the order screen offers *Release table*
// where *Take payment* would be; once a dish is on it, the button is *Take payment* again, and a
// line voided before it was sent is nothing sold. The floor on a second device follows without
// reloading, and a reload still has the table free.
test("a table seated by mistake is released, and every till follows", async ({ context }) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    await pair(till, edge);
    await signIn(till, edge);
    const floor = await context.newPage();
    await floor.goto(`${edge.baseURL}/`);
    await expect(floor.locator('[data-outcome="floor"]')).toBeVisible();
    const card = floor.locator('[data-step="onCard"]', { hasText: "Table 1" });

    await seatTable(till);
    await expect(card).toContainText("Occupied");
    const release = till.locator('[data-step="releaseTable"]');
    const takePayment = till.locator('[data-step="takePayment"]');
    await expect(release).toBeVisible();
    await expect(takePayment).toHaveCount(0);

    // A dish on the table is something sold: the table pays or voids it first.
    await addItem(till);
    await expect(release).toHaveCount(0);
    await expect(takePayment).toBeVisible();
    await till.locator('[data-step="removeLine"]').first().click();
    await expect(till.locator('[data-outcome="line-unsent"]')).toHaveCount(0);
    await expect(till.locator('[data-outcome="line-voided"]')).toHaveCount(0);
    await expect(release).toBeVisible();

    await release.click();
    await till.waitForURL((url) => url.pathname === "/");
    const mine = till.locator('[data-step="onCard"]', { hasText: "Table 1" });
    await expect(mine).toContainText("Free");
    await expect(card).toContainText("Free");
    await expect(card.locator('[data-outcome="table-seated"]')).toHaveCount(0);

    await floor.reload();
    await expect(floor.locator('[data-outcome="floor"]')).toBeVisible();
    await expect(card).toContainText("Free");
  } finally {
    await edge.stop();
  }
});

// Not a flow: what the two declared reprints cannot say. Those prove the taps reach a copy; this
// proves each copy is **counted**, and by the edge rather than by the screen (ADR-0164). Two presses
// on the floor's *Paid* toast and one from Today are three copies of the one receipt, Today names the bill by
// its receipt number and its table, and a reload still says three, because the count comes back
// from the log. The demo store has no printer, which is the point too: a copy is counted when it is
// asked for, whatever the paper does.
test("every copy of a receipt is counted, and the count is the edge's", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aSettledTable(page);
    const press = async (step) => {
      const answered = page.waitForResponse(
        (response) =>
          response.url().endsWith("/receipt/reprint") && response.request().method() === "POST",
      );
      await page.locator(`[data-step="${step}"]`).click();
      expect((await answered).status()).toBe(200);
    };
    await press("printAgain");
    await press("printAgain");
    await expect(page.locator('[data-outcome="receipt-reprinted"]')).toHaveText(
      "No printer is set up for this store",
    );

    await navigateTo(page, "/today");
    const bill = page.locator('[data-step="chooseBill"]');
    await expect(bill).toHaveCount(1);
    await expect(bill).toContainText("Receipt #1");
    await expect(bill).toContainText("Table 1");
    const copies = page.locator('[data-outcome="receipt-copies"]');
    await expect(copies).toHaveText("2 copies");
    await bill.click();
    await press("reprintReceipt");
    await expect(copies).toHaveText("3 copies");

    await page.reload();
    await expect(copies).toHaveText("3 copies");
  } finally {
    await edge.stop();
  }
});

// A print says it is on its way from the tap and takes no second one (ADR-0196 decision 1). A print
// the edge refuses says why; a print whose answer is lost cannot be read back, so it is said not
// confirmed, and never sent again by the till (ADR-0204 decision 5). The refusal is substituted:
// the demo store prints a pre-bill for any order with a line on it.
test("a pre-bill says it is printing at once, holds no payment, a refusal says why, and a lost answer is not confirmed", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    const button = page.locator('[data-step="printPreBill"]');

    await refusePost(page, "**/check/print", "NOTHING_TO_PRINT");
    await button.click();
    await expect(page.getByRole("alert").first()).toContainText("There is nothing on this order to print yet.");
    await page.unroute("**/check/print");

    const held = await holdPost(page, "**/check/print");
    await button.click();
    await held.sent;
    await expect(button).toHaveText("Sending…");
    await expect(button).toBeDisabled();
    // A print changes no money: Take payment does not wait for the printer.
    await expect(page.locator('[data-step="takePayment"]')).toBeEnabled();
    held.release();
    await expect(button).toHaveText("Print pre-bill");

    let prints = 0;
    await page.route("**/check/print", async (route) => {
      prints += 1;
      await route.fetch();
      await route.abort("connectionreset");
    });
    await button.click();
    await expect(page.getByRole("alert").first()).toContainText("The print is not confirmed");
    await expect.poll(() => prints).toBe(1);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// A printed check is the edge's record (ADR-0218): the order screen shows when it printed, and once
// the order changes, that the paper is out of date.
test("a printed check shows on the order screen and turns out of date when a line is added", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await page.locator('[data-step="printPreBill"]').click();
    await expect(page.locator('[data-outcome="check-printed"]')).toContainText("copy 1");
    await addItem(page);
    await expect(page.locator('[data-outcome="check-printed-stale"]')).toContainText("out of date");
  } finally {
    await edge.stop();
  }
});

// A settle whose answer lands after the cashier has left the pay screen moves nothing (ADR-0339). The
// return to the floor is the pay screen's, for the person looking at it: one who walked away while
// the edge was slow and is taking the next table's order is not pulled off it, and is shown no toast
// for a bill they are no longer on. The bill is settled all the same, and on Today's list.
test("a settle answered after the cashier left the pay screen does not pull them off the next table", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    const settle = await holdPost(page, "**/api/bills/*/settle");
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settle-pending"]')).toBeVisible();
    await navigateTo(page, "/");
    await page.locator('[data-step="onCard"]').nth(1).click();
    await answerGuests(page);
    await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
    const order = new URL(page.url()).pathname;

    const answered = page.waitForResponse(
      (response) => /\/api\/bills\/[^/]+\/settle$/.test(response.url()) && response.request().method() === "POST",
    );
    settle.release();
    expect((await answered).status()).toBe(200);
    // Today lists the bill, so the edge settled it. A return to the floor on that answer would have
    // put the floor between the order and Today, and Back would land there instead of on the order.
    await navigateTo(page, "/today");
    await expect(page.locator('[data-step="chooseBill"]')).toHaveCount(1);
    await page.goBack();
    await expect(page).toHaveURL(new RegExp(`${order}$`));
    await expect(page.locator('[data-outcome="settled"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// A fee waived from the order screen is a money act as the pay screen's is (ADR-0204): one the edge
// did, whose answer was lost, used to be said to have failed, with the reason ready to be tapped again.
// It is sent again under the same key, which the edge carries out once (ADR-0354). The example store
// charges no fee, so one is added to its checks here until the edge is asked to waive it, and the second
// send is told what the edge says when it no longer has the first one's answer: the bill is read.
test("a fee waive the edge did not answer is made once from the order screen, and read off the bill", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    const table = new URL(page.url()).pathname.replace(/\/pay$/, "");
    const waives = [];
    const charged = (currency) => ({
      fee_id: "01J0000000000000000000FEE1",
      display_name: "Service charge",
      amount: { amount_minor: 5_000, currency_code: currency },
      waivable: true,
    });
    await page.route(/\/api\/(tables|bills)\/[^/]+\/check$/, async (route) => {
      const response = await fetchWhole(route);
      const check = await response.json();
      const fees = waives.length === 0 ? [charged(check.total_due.currency_code)] : [];
      await route.fulfill({ response, json: { ...check, fee_lines: fees } });
    });
    await page.route("**/api/bills/*/fees/*/waive", async (route) => {
      waives.push(route.request().headers()["idempotency-key"]);
      await (waives.length === 1
        ? route.abort("connectionreset")
        : route.fulfill({ status: 200, headers: { "idempotency-replayed": "true" }, body: "" }));
    });
    await page.locator(`a[href="${table}"]`).first().click();
    await page.locator('[data-outcome="order-open"]').waitFor();
    await page.locator('[data-step="askWaiveFee"]').click();
    if ((await page.locator("#waive-fee-approver-code").count()) > 0) {
      await page.locator("#waive-fee-approver-code").fill(edge.staffCode);
      await page.locator("#waive-fee-approver-pin").fill(edge.staffPin);
    }
    await page.locator('[data-step="waiveFeeReason"]').first().click();
    await expect(page.locator('[data-outcome="waive-pending"]')).toBeVisible();
    await expect(page.locator('[data-step="waiveFeeReason"]').first()).toBeDisabled();
    await expect(page.locator('[data-outcome="check-fee-waived"]')).toHaveText("Service charge waived");
    await expect(page.locator('[data-outcome="check-fee"]')).toHaveCount(0);
    expect(waives).toHaveLength(2);
    expect(waives[1]).toBe(waives[0]);
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// A copy of a receipt whose answer is lost is said not confirmed and not sent again; the edge, which
// made it, counts it, and Today shows the edge's count.
test("a receipt copy whose answer is lost is said not confirmed, and the edge's count shows it made once", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aSettledTable(page);
    let reprints = 0;
    await page.route("**/receipt/reprint", async (route) => {
      reprints += 1;
      await route.fetch();
      await route.abort("connectionreset");
    });
    await page.locator('[data-step="printAgain"]').click();
    await expect(page.locator('[data-outcome="settled"]').getByRole("alert")).toContainText("The print is not confirmed");
    await expect.poll(() => reprints).toBe(1);
    await page.unroute("**/receipt/reprint");

    await navigateTo(page, "/today");
    await expect(page.locator('[data-outcome="receipt-copies"]')).toHaveText("1 copy");
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// A paid bill voided whole from Today (ADR-0184), which the declared flow cannot replay because the
// approver is typed mid-flow. The demo employee holds every permission, so they approve their own
// void, as they do the bill void before payment. The panel says what to hand back, the row says
// Voided and offers no second void, and a reload still says so, because the edge lists it voided.
test("a paid bill is voided whole from today's bills, and stays voided", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aSettledTable(page);

    await navigateTo(page, "/today");
    const bill = page.locator('[data-step="chooseBill"]');
    await expect(bill).toHaveCount(1);
    await bill.click();
    await page.locator('[data-step="askVoidPaidBill"]').click();
    await page.locator("#void-paid-bill-approver-code").fill(edge.staffCode);
    await page.locator("#void-paid-bill-approver-pin").fill(edge.staffPin);
    const answered = page.waitForResponse(
      (response) =>
        response.url().endsWith("/void_settled") && response.request().method() === "POST",
    );
    await page.locator('[data-step="voidPaidBillReason"]').first().click();
    expect((await answered).status()).toBe(200);

    const outcome = page.locator('[data-outcome="paid-bill-voided"]');
    await expect(outcome).toContainText("Bill voided. Receipt #1 keeps its number.");
    await expect(outcome).toContainText("in cash.");
    await expect(bill).toContainText("Voided");
    await expect(page.locator('[data-step="askVoidPaidBill"]')).toHaveCount(0);

    await page.reload();
    await expect(bill).toContainText("Voided");
    await bill.click();
    await expect(page.locator('[data-step="askVoidPaidBill"]')).toHaveCount(0);
    await expect(page.locator('[data-step="reprintReceipt"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// On a phone or a tablet, a dish's choices open on screen, where the thumb that tapped it is.
//
// Below a terminal the menu is under the bill, and the picker was drawn in the bill's column, so it
// opened wherever the bill ended. A long menu, or a screen on its side, puts that out of sight: the
// server tapped the pizza and saw nothing happen. It is a sheet from the bottom of the screen there
// now. The test does not click its way to the choices, because a click scrolls to what it clicks;
// it asks whether they are on screen the moment the pizza is tapped. A phone on its side is the case
// the demo's five-dish menu can show failing. Upright, that menu is too short to push the end of
// the bill out of view, so the upright case guards the sheet itself.
// A phone, upright or on its side, draws the bill as the bar at the bottom of the screen (ADR-0312),
// so it waits there until it is tapped.
for (const device of [
  { name: "a phone", width: 390, height: 844, billBar: true },
  { name: "a phone on its side", width: 844, height: 390, billBar: true },
]) {
  test(`on ${device.name} a dish's choices open on screen, where the thumb is`, async ({ page }) => {
    const edge = await startEdge();
    try {
      await page.setViewportSize({ width: device.width, height: device.height });
      await pair(page, edge);
      await signIn(page, edge);
      await seatTable(page);
      // A table with a few dishes on it already, as it is mid-service.
      for (const query of ["salad", "iced", "water", "pho"]) {
        await addByName(page, query);
      }

      await page.locator("#menu-search").fill("margherita");
      await page.locator('[data-step="onItem"]').click();
      const confirm = page.locator('[data-step="confirmItem"]');
      await expect(confirm).toBeInViewport();
      await expect(page.locator('[data-step="chooseModifier"]').first()).toBeInViewport();

      await page.locator('[data-step="chooseModifier"]').first().click();
      await confirm.click();
      await expect(confirm).toHaveCount(0);
      if (device.billBar) {
        await page.locator('[data-outcome="bill-bar"]').click();
      }
      await expect(page.locator('[data-outcome="line-modifiers"]').first()).toBeVisible();
    } finally {
      await edge.stop();
    }
  });
}

// A real menu's size on every device class (ADR-0312): 96 dishes in eight tabs, drawn in the
// columns the default package gives the device class, with the bill where it puts it. On a phone and
// a tablet the bill is a bar at the foot of the screen, so the tabs and the dish the waiter taps next
// stay where they were however many lines the table has; on a terminal it is a column beside a menu
// that takes the rest of the screen. A dish from a tab other than the first is one tap on its tab and
// one on the dish, never a scroll or a search.
for (const device of [
  { name: "a phone", width: 390, height: 844, columns: 2, bar: true },
  { name: "a tablet upright", width: 820, height: 1180, columns: 3, bar: true },
  { name: "a small terminal", width: 1024, height: 768, columns: 3, bar: false },
  { name: "a terminal", width: 1366, height: 768, columns: 3, bar: false },
]) {
  test(`on ${device.name}, a large menu sells from its tabs in ${device.columns} columns`, async ({ page }) => {
    const edge = await startEdge("large-menu");
    try {
      await page.setViewportSize({ width: device.width, height: device.height });
      await pair(page, edge);
      await signIn(page, edge);
      await seatTable(page);
      const tabs = page.getByRole("group", { name: "Menu categories" }).getByRole("button");
      await expect(tabs).toHaveCount(8);
      await expect(tabs.first()).toHaveAttribute("aria-pressed", "true");
      const grid = page.locator('[data-step="onItem"]').first().locator("xpath=..");
      const columns = await grid.evaluate((node) => getComputedStyle(node).gridTemplateColumns.split(" ").length);
      expect(columns).toBe(device.columns);

      for (const [tab, dish] of [["Pizza", "Pizza 3"], ["Drinks", "Drinks 1"], ["Desserts", "Desserts 2"], ["Drinks", "Drinks 5"], ["Wine", "Wine 4"], ["Pasta", "Pasta 7"]]) {
        await page.getByRole("group", { name: "Menu categories" }).getByRole("button", { name: tab, exact: true }).click();
        await expect(page.getByRole("group", { name: "Menu categories" }).getByRole("button", { name: tab, exact: true })).toHaveAttribute("aria-pressed", "true");
        const button = page.locator('[data-step="onItem"]').filter({ has: page.getByText(dish, { exact: true }) });
        // Neither the tabs nor the dish moved off screen as the order grew.
        await expect(button).toBeInViewport();
        await button.click();
        await expectLineAdded(page);
      }
      await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(6);
      const bar = page.locator('[data-outcome="bill-bar"]');
      if (device.bar) {
        await expect(bar).toBeVisible();
        await expect(page.getByRole("group", { name: "Menu categories" }).getByRole("button", { name: "Pizza", exact: true })).toBeInViewport();
        await bar.click();
        await expect(page.locator('[data-outcome="line-added"]').first()).toBeVisible();
      } else {
        await expect(bar).toBeHidden();
        await expect(page.locator('[data-outcome="line-added"]').first()).toBeVisible();
        // The menu takes the screen beside the bill's column.
        const menuWidth = await grid.evaluate((node) => node.getBoundingClientRect().width);
        expect(menuWidth).toBeGreaterThan(device.width / 2);
      }
    } finally {
      await edge.stop();
    }
  });
}

// The store's opening tab and favourites row (ADR-0312 decision 3): the large menu opens on its
// Drinks tab, and four dishes from other tabs sit in a row above the tabs on every tab, sold in one
// tap; the favourites category is not offered as a tab of its own.
for (const device of [
  { name: "a phone", width: 390, height: 844 },
  { name: "a terminal", width: 1366, height: 768 },
]) {
  test(`on ${device.name}, the order screen opens on the store's tab under its favourites`, async ({ page }) => {
    const edge = await startEdge("large-menu-favourites");
    try {
      await page.setViewportSize({ width: device.width, height: device.height });
      await pair(page, edge);
      await signIn(page, edge);
      await seatTable(page);
      await expect(page.getByRole("group", { name: "Menu categories" }).getByRole("button")).toHaveCount(8);
      await expect(page.getByRole("group", { name: "Menu categories" }).getByRole("button", { name: "Drinks", exact: true })).toHaveAttribute("aria-pressed", "true");
      const row = page.locator('[data-outcome="favourites"]');
      await expect(row.locator('[data-step="onItem"]')).toHaveCount(4);
      await row.locator('[data-step="onItem"]').filter({ has: page.getByText("Pizza 1", { exact: true }) }).click();
      await expectLineAdded(page);
      await page.getByRole("group", { name: "Menu categories" }).getByRole("button", { name: "Wine", exact: true }).click();
      await expect(row).toBeVisible();
      await row.locator('[data-step="onItem"]').filter({ has: page.getByText("Salad 1", { exact: true }) }).click();
      await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(2);
    } finally {
      await edge.stop();
    }
  });
}

// Cash first on the pay screen (step 0.2 of the UI plan). The cash keys and **Take cash** come
// before the even split and the tip, and **Take cash** is anchored to the bottom of the screen. It
// used to sit under split and tip: 4 px into view on a 1366x768 terminal and half in view on a
// phone. Checked without clicking, because a click scrolls to what it clicks, and again with the
// keypad open, which is the tallest thing the cash block draws.
for (const device of [
  { name: "a phone", width: 390, height: 844 },
  { name: "a tablet upright", width: 820, height: 1180 },
  { name: "a terminal", width: 1366, height: 768 },
]) {
  test(`on ${device.name}, the pay screen shows cash first with Take cash wholly on screen`, async ({ page }) => {
    const edge = await startEdge();
    try {
      await page.setViewportSize({ width: device.width, height: device.height });
      await pair(page, edge);
      await signIn(page, edge);
      await seatTable(page);
      await addItem(page);
      await sendThenTakePayment(page);
      const take = page.locator('[data-step="payCash"]');
      await expect(take).toBeEnabled();
      await expect(take).toBeInViewport({ ratio: 1 });
      await expect(page.locator('[data-step="payExact"]')).toBeInViewport({ ratio: 1 });
      const top = async (locator) => (await locator.boundingBox())?.y ?? Number.NaN;
      const split = page.locator('[data-step="splitEvenly"]').first();
      if ((await split.count()) > 0) {
        expect(await top(page.locator('[data-outcome="quick-cash"]'))).toBeLessThan(await top(split));
      }
      await page.locator('[data-step="typeTender"]').click();
      await expect(page.locator('[data-outcome="typed-tender"]')).toBeVisible();
      await expect(take).toBeInViewport({ ratio: 1 });
    } finally {
      await edge.stop();
    }
  });

  // Exact cash in one tap (ADR-0321 decision 8, step 3.4a of the UI plan). **Exact** used to choose
  // the amount and **Take cash** took it; now Exact is the cash tender. A mis-tap is bounded the way
  // every settle is: the act waits for the edge, its pending screen replaces the keys at once, so a
  // second tap finds nothing to press and one settle goes out (ADR-0196, ADR-0204). An exact payment
  // owes no change, so none is shown, and with nothing left to say the till is back on the floor,
  // its *Paid* toast whole in view at the foot of the frame and no settled panel to leave (ADR-0339).
  test(`on ${device.name}, Exact takes the cash in one tap, a second tap sends nothing, and the till is back on the floor`, async ({ page }) => {
    const edge = await startEdge();
    try {
      await page.setViewportSize({ width: device.width, height: device.height });
      await pair(page, edge);
      await signIn(page, edge);
      await seatTable(page);
      await addItem(page);
      await sendThenTakePayment(page);
      let settles = 0;
      page.on("request", (request) => {
        if (request.method() === "POST" && /\/api\/bills\/[^/]+\/settle$/.test(request.url())) {
          settles += 1;
        }
      });
      const settle = await holdPost(page, "**/api/bills/*/settle");
      const exact = page.locator('[data-step="payExact"]');
      await expect(exact).toBeEnabled();
      await expect(exact.locator("[data-tender-label]")).toHaveText("Exact");
      await exact.dblclick();
      await expect(page.locator('[data-outcome="settle-pending"]')).toBeVisible();
      await expect(exact).toHaveCount(0);
      settle.release();
      await expectRoute(page, "/", "an exact cash settle");
      await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
      const toast = page.locator('[data-outcome="settled"]');
      await expect(toast).toHaveText(/Settled/);
      await expect(toast).toBeInViewport({ ratio: 1 });
      await expect(page.locator('[data-step="printAgain"]')).toBeInViewport({ ratio: 1 });
      await expect(page.locator('[data-outcome="change-due"]')).toHaveCount(0);
      await expect.poll(() => settles).toBe(1);
    } finally {
      await edge.stop();
    }
  });
}

// Which settles go back to the floor, and which keep the settled panel (ADR-0339). Exact cash leaves
// nothing to say: the till is on the floor, the toast says so and its OK takes it away. A note that
// owes change keeps the pay screen, with the change on it and no timer, until the cashier leaves by
// Back to floor; the floor they reach then has no toast, because the panel already said it.
test("a settle with nothing left to say is back on the floor, and one with change waits on the pay screen", async ({ page }) => {
  const edge = await startEdge();
  try {
    // One note, larger than the sale, so the key after Exact owes change (the demo store publishes none).
    await page.route("**/api/locale", async (route) => {
      const response = await fetchWhole(route);
      await route.fulfill({ response, json: { ...(await response.json()), cash_denominations: [500_000] } });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await aSettledTable(page);
    await expectRoute(page, "/", "an exact cash settle");
    const toast = page.locator('[data-outcome="settled"]');
    await expect(toast.getByRole("status")).toHaveText("Settled");
    await toast.getByRole("button", { name: "OK" }).click();
    await expect(toast).toHaveCount(0);

    await page.locator('[data-step="onCard"]').nth(1).click();
    await answerGuests(page);
    await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
    await addItem(page);
    await sendThenTakePayment(page);
    await page.locator('[data-step="setTender"]').first().click();
    await page.locator('[data-step="payCash"]').click();
    await expect(page.locator('[data-outcome="change-due"]')).toBeVisible();
    await expectRoute(page, "/table/:id/pay", "a cash settle that owes change");
    await page.getByRole("button", { name: "Back to floor" }).click();
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
    await expect(page.locator('[data-outcome="settled"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// On a phone, the panel a rare act opens is on screen the moment it opens (ADR-0304 decision 3).
//
// A void, a comp, a discount and a bill's void each open their panel under the button that asked
// for it. On a phone a table's order and the pay screen are taller than the screen, so the panel
// opened below its bottom edge: the waiter tapped **Void** and saw nothing happen, and the
// manager's code and PIN were out of sight. Like the choices test above, this does not click its way
// to the panel, because a click scrolls to what it clicks: it asks whether the panel's first control
// is on screen as soon as the panel is drawn. The bill's void is then finished with the manager's
// code and PIN typed where they appeared.
test("on a phone, a void, a comp, a discount and a bill's void open on screen, where they were asked", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await page.setViewportSize({ width: 390, height: 844 });
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    // A table mid-service: enough dishes that its order runs past the bottom of a phone.
    for (const query of ["salad", "iced", "water", "pho"]) {
      await addByName(page, query);
    }
    await sendOrder(page);

    // The lines wait behind the bill's bar on a phone (ADR-0312); a void starts from the open bill.
    await page.locator('[data-outcome="bill-bar"]').click();
    await page.locator('[data-step="askVoid"]').first().click();
    await expect(page.locator('[data-step="voidReason"]').first()).toBeInViewport();
    await page.getByRole("button", { name: "Cancel" }).click();
    await expect(page.locator('[data-step="voidReason"]')).toHaveCount(0);

    await sendThenTakePayment(page);
    await page.locator('[data-step="askComp"]').click();
    await expect(page.locator('[data-step="compLine"]').first()).toBeInViewport();
    await page.getByRole("button", { name: "Cancel" }).click();

    await page.locator('[data-step="askDiscount"]').click();
    await expect(page.locator("#discount-amount")).toBeInViewport();
    await page.getByRole("button", { name: "Cancel" }).click();

    await page.locator('[data-step="askVoidBill"]').click();
    await expect(page.locator("#void-bill-approver-code")).toBeInViewport();
    await expect(page.locator("#void-bill-approver-pin")).toBeInViewport();
    await page.locator("#void-bill-approver-code").fill(edge.staffCode);
    await page.locator("#void-bill-approver-pin").fill(edge.staffPin);
    await page.locator('[data-step="voidBillReason"]').first().click();
    await expect(page.locator('[data-outcome="bill-voided"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// ADR-0345: a bill covers frozen lines, so on a billed order a line is voided, never edited, and the
// comp given on it goes with it. It used to stay, and take its amount off the dishes still eaten.
test("a comped dish voided on an open bill takes its comp with it, and the till offers Void in place of an edit", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    const order = page.url();
    await addByName(page, "salad");
    await addByName(page, "iced");
    await expect(page.locator('[data-outcome="line-quantity"]')).toHaveCount(2);
    await sendThenTakePayment(page);
    await page.locator('[data-step="askComp"]').click();
    await page.locator('[data-step="compLine"]').filter({ hasText: "Garden salad" }).click();
    await page.locator("#comp-approver-code").fill(edge.staffCode);
    await page.locator("#comp-approver-pin").fill(edge.staffPin);
    await page.locator('[data-step="compReason"]').first().click();
    await expect(page.locator('[data-outcome="line-comped"]')).toBeVisible();

    await page.goto(order);
    await expect(page.locator('[data-step="askVoid"]')).toHaveCount(2);
    await expect(page.locator('[data-outcome="line-quantity"]')).toHaveCount(0);
    await expect(page.locator('[data-step="removeLine"]')).toHaveCount(0);
    await page.locator('[data-step="askVoid"]').first().click();
    await page.locator("#void-line-approver-code").fill(edge.staffCode);
    await page.locator("#void-line-approver-pin").fill(edge.staffPin);
    await page.locator('[data-step="voidReason"]').first().click();
    await expect(page.locator('[data-step="askVoid"]')).toHaveCount(1);
    // The iced tea alone, with its tax.
    await expect(page.locator('[data-outcome="check-total"]')).toContainText("43,450");
  } finally {
    await edge.stop();
  }
});

// A fired line's void is a sheet over the order screen (migration step 3.3): modal, so the bill under
// it takes no tap; the manager's code and PIN above the store's reasons, which wait for both; and a
// reason sends it, so the void is still the two taps the step gate declares (askVoid, voidReason).
// Escape closes it, as Cancel and a tap on the scrim do.
test("a fired line is voided from a sheet: the manager above the reasons, and a reason sends it", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);

    const sheet = page.locator('[data-outcome="void-sheet"]');
    await page.locator('[data-step="askVoid"]').first().click();
    await expect(sheet).toBeVisible();
    expect(await sheet.evaluate((dialog) => dialog.matches(":modal"))).toBe(true);
    await page.keyboard.press("Escape");
    await expect(sheet).toHaveCount(0);

    await page.locator('[data-step="askVoid"]').first().click();
    const reasons = sheet.locator('[data-step="voidReason"]');
    await expect(reasons.first()).toBeDisabled();
    // The bill under the sheet is inert while it is open.
    await expect(page.locator('[data-step="askVoid"]').first().click({ trial: true, timeout: 1_000 })).rejects.toThrow();
    await page.locator("#void-line-approver-code").fill(edge.staffCode);
    await page.locator("#void-line-approver-pin").fill(edge.staffPin);
    await expect(reasons.first()).toBeEnabled();
    // A refusal is said in the sheet, at the reasons, and the sheet stays open to try again.
    await refusePost(page, "**/api/lines/*/void", "VOID_REASON_NOT_VALID");
    await reasons.first().click();
    await expect(sheet.getByRole("alert")).toBeVisible();
    await expect(page.locator('[data-outcome="line-voided"]')).toHaveCount(0);
    await page.unroute("**/api/lines/*/void");
    await reasons.first().click();
    await expect(page.locator('[data-outcome="line-voided"]')).toBeVisible();
    await expect(sheet).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// The discount panel on every device class (step 0.7 of the UI plan). It opens with its heading on
// screen, as the phone's did (ADR-0304 decision 3) and the terminal's and tablet's did not; the
// entry mode chosen is filled and checked, not a border a shade different; a percentage is typed on
// a pad with no `000`; and who may take it off is said once. Then a percentage is taken off. Checked
// without clicking first, because a click scrolls to what it clicks.
for (const device of [
  { name: "a phone", width: 390, height: 844 },
  { name: "a tablet upright", width: 820, height: 1180 },
  { name: "a terminal", width: 1366, height: 768 },
]) {
  test(`on ${device.name}, the discount panel opens in view, marks its mode and takes a percentage`, async ({ page }) => {
    const edge = await startEdge();
    try {
      await page.setViewportSize({ width: device.width, height: device.height });
      await pair(page, edge);
      await signIn(page, edge);
      await seatTable(page);
      await addItem(page);
      await sendThenTakePayment(page);
      await page.locator('[data-step="askDiscount"]').click();
      const panel = page.locator('[data-outcome="discount-panel"]');
      await expect(panel.getByRole("heading")).toBeInViewport({ ratio: 1 });
      await expect(page.locator("#discount-amount")).toBeInViewport({ ratio: 1 });

      const byAmount = panel.getByRole("radio", { name: "Amount", exact: true });
      const byRate = panel.getByRole("radio", { name: "Percentage", exact: true });
      const pad = panel.locator('[data-step="discountKeypad"]');
      await expect(byAmount).toHaveAttribute("aria-checked", "true");
      await expect(byAmount.locator("svg")).toHaveCount(1);
      await expect(byRate.locator("svg")).toHaveCount(0);
      await expect(pad.getByRole("button", { name: "000", exact: true })).toHaveCount(1);
      await expect(panel.locator('[data-outcome="discount-limit"]')).toHaveCount(1);

      await byRate.click();
      await expect(byRate).toHaveAttribute("aria-checked", "true");
      await expect(byRate.locator("svg")).toHaveCount(1);
      await expect(byAmount.locator("svg")).toHaveCount(0);
      await expect(pad.getByRole("button", { name: "000", exact: true })).toHaveCount(0);

      await pad.getByRole("button", { name: "1", exact: true }).click();
      await pad.getByRole("button", { name: "0", exact: true }).click();
      await expect(page.locator("#discount-amount")).toHaveValue("10");
      const code = page.locator("#discount-approver-code");
      if ((await code.count()) > 0) {
        await code.fill(edge.staffCode);
        await page.locator("#discount-approver-pin").fill(edge.staffPin);
      }
      await page.locator('[data-step="discountReason"]').first().click();
      await expect(page.locator('[data-outcome="bill-discounted"]')).toBeVisible();
    } finally {
      await edge.stop();
    }
  });
}

// A tap on the discount mode already chosen keeps what was typed; switching to the other mode
// clears it, since an amount is not a percentage (`EntryChoice` in `DiscountPanel.tsx`).
test("the discount's chosen mode keeps the typed value, and the other mode clears it", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    await page.locator('[data-step="askDiscount"]').click();
    const panel = page.locator('[data-outcome="discount-panel"]');
    const byAmount = panel.getByRole("radio", { name: "Amount", exact: true });
    const byRate = panel.getByRole("radio", { name: "Percentage", exact: true });
    const pad = panel.locator('[data-step="discountKeypad"]');
    const field = page.locator("#discount-amount");
    await expect(byAmount).toHaveAttribute("aria-checked", "true");

    await pad.getByRole("button", { name: "5", exact: true }).click();
    await expect(field).toHaveValue("5");
    await byAmount.click();
    await expect(byAmount).toHaveAttribute("aria-checked", "true");
    await expect(field).toHaveValue("5");

    await byRate.click();
    await expect(byRate).toHaveAttribute("aria-checked", "true");
    await expect(field).toHaveValue("");
  } finally {
    await edge.stop();
  }
});

// On a tablet the menu is the screen and the bill slides up from the bottom of it.
//
// `docs/ui-ux.md` §1 principle 9 asks a tablet for "large item grid, bill slides up; usable
// one-handed". The order screen drew a tablet like a phone instead: the bill first and the menu
// under it, so a server scrolled past everything already ordered to reach the next dish. Now the
// menu is what a tablet shows, and the bill waits in a bar at the bottom of the screen, saying what
// is on it and what it comes to, with Send and Take payment one tap away; a tap on the bar slides
// the whole bill up, and another closes it.
test("on a tablet the menu fills the screen, and the bill slides up from the bottom", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await page.setViewportSize({ width: 768, height: 1024 });
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);

    const bar = page.locator('[data-outcome="bill-bar"]');
    await expect(page.locator("#menu-search")).toBeInViewport();
    await expect(bar).toBeInViewport();
    await expect(bar).toHaveAttribute("aria-expanded", "false");
    await expect(bar).toContainText("nothing yet");

    // A dish goes on from the menu with the bill closed: the bar counts it and prices the bill.
    await addByName(page, "salad");
    await expect(bar).toContainText("1 item");
    await expect(bar).toContainText("97,900");
    await expect(page.locator('[data-outcome="line-added"]').first()).toBeHidden();
    await expect(page.locator('[data-step="fireOrder"]')).toBeInViewport();
    await expect(page.locator('[data-step="takePayment"]')).toBeInViewport();

    // A tap on the bar slides the bill up, and another closes it.
    await bar.click();
    await expect(bar).toHaveAttribute("aria-expanded", "true");
    await expect(page.locator('[data-outcome="line-added"]').first()).toBeVisible();
    await expect(page.locator('[data-outcome="check-total"]')).toBeVisible();
    await bar.click();
    await expect(page.locator('[data-outcome="line-added"]').first()).toBeHidden();

    // And the order goes to the kitchen from the closed bar.
    await page.locator('[data-step="fireOrder"]').click();
    await expect(page.locator('[data-step="fireOrder"]')).toBeDisabled();
  } finally {
    await edge.stop();
  }
});

// On a tablet a refusal is seen with the bill open.
//
// The till shows a refusal at the top of the screen, and on a short tablet screen the open bill
// covers the top of it. So a tablet shows the refusal in the bill's panel, under the bar. The test
// checks that nothing covers it (a trial tap at it would land on it), because a message under the
// panel is still "in the viewport" and would pass a check that only asked that.
test("on a tablet a refusal shows under the bill's bar, where the open bill does not cover it", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await page.setViewportSize({ width: 800, height: 600 });
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    for (const query of ["salad", "iced", "water", "pho"]) {
      await addByName(page, query);
    }
    await page.locator('[data-outcome="bill-bar"]').click();

    // The store refuses the next change.
    await page.route("**/api/lines/*/quantity", (route) =>
      route.fulfill({ status: 503, contentType: "text/plain", body: "unavailable" }),
    );
    await page.locator('[data-step="setQuantity"]').first().click();

    const refusal = page.getByRole("alert");
    await expect(refusal).toBeVisible();
    await refusal.click({ trial: true, timeout: 3000 });
  } finally {
    await edge.stop();
  }
});

// A tip on a bill that is not a round number still settles.
//
// The pay screen computed its tip keys with `(total * percent) / 100` — a float division on a money
// path. For as long as every price in the fixture was a round thousand and the rate was ten percent
// exclusive, every total was a multiple of a hundred and every key came out whole, so neither the
// screen nor this gate had anything to show. Off that grid the 5% key of a 304,733₫ bill is
// 15,236.65; `Money.amount_minor` is an `i64` and the edge's deserializer refuses it outright.
//
// The cashier's experience is what makes it worth a test rather than a lint. The keys *look* right
// — the formatter truncates on the way to the screen, so 2,172.5 draws as "2,172₫". Nothing fails
// until the settle, and what fails there is the generic store error, with the guest's money already
// on the counter and no hint that the tip button was the cause.
//
// So this walks the whole tipped settle rather than reading the key: tap 5%, then Exact, which takes
// the sale plus the tip in one tap (ADR-0336), and the bill must be settled at the end. The iced tea
// is priced at 39,500₫ for exactly this — see the fixture note in `crates/pos-edge/src/demo.rs`.
test("a tip on a bill that is not a round number still settles", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);

    // The one demo item priced off a round thousand. 39,500₫ plus ten percent is 43,450₫, and five
    // percent of that is 2,172.5 — the half đồng this test exists for.
    await page.locator("#menu-search").fill("tea");
    await expect(page.locator('[data-step="onItem"]')).toHaveCount(1);
    await page.locator('[data-step="onItem"]').click();
    await expect(page.locator('[data-outcome="line-added"]').first()).toBeVisible();

    await sendThenTakePayment(page);
    // Asserted, not merely awaited: the tip keys are a share of this figure, so a test that tapped
    // before the check landed would take five percent of nothing and prove the opposite of the point.
    await expectAmountDue(page, "VND 43,450");

    await page.locator('[data-step="setTip"]').first().click();
    await page.locator('[data-step="payExact"]').click();

    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// Where the country rounds its cash, the tip keys round with it.
//
// `cash_rounding_increment` has been in ADR-0105 since it was written, and no fixture ever published
// one — so the posture had no browser gate over it at all. `POS_DEMO_PROFILE=cash-rounding`
// publishes Vietnam's own increment, 1,000 đồng, which is the smallest note in circulation.
//
// The salad is 89,000₫; ten percent exclusive tax makes 97,900₫, which the edge rounds to 98,000₫.
// Five, ten and fifteen percent of that are 4,900, 9,800 and 14,700 — whole numbers, and still three
// amounts no guest can put on a table. Snapped they are 5,000, 10,000 and 15,000, which is what
// somebody actually leaves.
//
// The amounts are asserted on the buttons rather than the arithmetic being restated: the row carries
// the figure and nothing else, so what the button says is the whole of what the cashier has to go on.
//
// They are grouped `98.000₫` rather than `98,000₫` because this fixture publishes Vietnam's own
// marks ([ADR-0136](../../docs/adr/0136-a-store-publishes-how-it-writes-numbers.md)) and the till
// now reads them. That is the assertion doing double duty: the figures below are the arithmetic, and
// their punctuation is the proof that the screen takes its typography from the store rather than
// from a compiled-in `en-US`. The `₫` after them is the same proof for the symbol: this fixture
// publishes it, and the default demo store, which publishes none, reads `VND 97,900` (ADR-0322).
test("a store whose country rounds its cash offers tips a guest can hand over", async ({ page }) => {
  const edge = await startEdge("cash-rounding");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addStarter(page);

    await sendThenTakePayment(page);
    // The rounded total, so the keys below are a share of a figure that has already been rounded
    // once — and so a check that has not landed cannot pass this test with three zeroes.
    await expectAmountDue(page, "98.000₫");

    const keys = page.locator('[data-step="setTip"]');
    await expect(keys.locator("[data-tender-amount]")).toHaveText(["5.000₫", "10.000₫", "15.000₫"]);

    // The exact key follows the tip at once and takes the sale plus the tip in its one tap
    // (ADR-0336): what it sends is that amount, in whole minor units, with the tip as its own figure.
    await keys.first().click();
    const exact = page.locator('[data-step="payExact"]');
    await expect(exact.locator("[data-tender-label]")).toHaveText("Exact");
    await expect(exact.locator("[data-tender-amount]")).toHaveText("103.000₫");
    const settle = page.waitForRequest((request) => request.method() === "POST" && /\/api\/bills\/[^/]+\/settle$/.test(request.url()));
    await exact.click();
    const [payment] = (await settle).postDataJSON().payments;
    expect(payment.method).toBe("PAYMENT_METHOD_CASH");
    expect(payment.tendered.amount_minor).toBe(103_000);
    expect(payment.applied_to_bill.amount_minor).toBe(98_000);
    expect(payment.tip.amount_minor).toBe(5_000);
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.locator('[data-outcome="change-due"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// On a bill too small for the increment, the snap stands down.
//
// The other half of the rule above, and the reason it is a rule rather than a rounding call. The
// bottled water is 9,000₫, which taxes to 9,900₫ and rounds to 10,000₫. Five, ten and fifteen
// percent of that snap to 1,000, 1,000 and 2,000: two buttons reading the same amount on a row whose
// buttons carry an amount and nothing else, so a cashier cannot tell which is which — and a 5% key
// that is really 10%.
//
// So the till shows the exact shares instead: 500₫, 1.000₫ and 1.500₫. Less tidy, and the only set
// of three a person can choose between.
test("a tiny bill keeps its exact tip keys rather than collapsing them", async ({ page }) => {
  const edge = await startEdge("cash-rounding");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);

    await page.locator("#menu-search").fill("water");
    await expect(page.locator('[data-step="onItem"]')).toHaveCount(1);
    await page.locator('[data-step="onItem"]').click();
    await expect(page.locator('[data-outcome="line-added"]').first()).toBeVisible();

    await sendThenTakePayment(page);
    await expectAmountDue(page, "10.000₫");

    await expect(page.locator('[data-step="setTip"] [data-tender-amount]')).toHaveText(["500₫", "1.000₫", "1.500₫"]);
  } finally {
    await edge.stop();
  }
});

// A store's own tip keys (ADR-0160 decision 2).
//
// `POS_DEMO_PROFILE=tender-keys` publishes keys of ten, nothing and twenty percent, so the row offers
// two keys in the store's order, without the one it hid: 9,790₫ and 19,580₫ of the salad's 97,900₫.
// Then the edge says the store hides every key, and the row is not drawn at all — with no amount to
// type, a lone "No tip" would offer nothing — while the cash tender still takes the money.
test("a store's own tip keys are offered in its order, and a store that hides them all has no tip row", async ({
  page,
}) => {
  const edge = await startEdge("tender-keys");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addStarter(page);
    const table = new URL(page.url()).pathname.split("/")[2];

    await sendThenTakePayment(page);
    await expectAmountDue(page, "VND 97,900");
    await expect(page.locator('[data-step="setTip"] [data-tender-amount]')).toHaveText(["VND 9,790", "VND 19,580"]);
    // Each key names the store's percentage it stands for, the amount under it.
    await expect(page.locator('[data-step="setTip"] [data-tender-label]')).toHaveText(["10%", "20%"]);
    await expect(page.getByRole("heading", { name: "Tip", exact: true })).toBeVisible();

    let hidden = 0;
    await page.route("**/api/menu*", async (route) => {
      const response = await fetchWhole(route);
      const book = await response.json();
      book.tip_percents = [];
      hidden += 1;
      await route.fulfill({ response, json: book });
    });
    await page.goto(`${edge.baseURL}/table/${table}/pay`);
    await expectAmountDue(page, "VND 97,900");
    await expect(page.locator('[data-step="payExact"]')).toBeVisible();
    await expect(page.locator('[data-step="setTip"]')).toHaveCount(0);
    await expect(page.getByRole("heading", { name: "Tip", exact: true })).toHaveCount(0);
    expect(hidden, "the price book the till read hid every key").toBeGreaterThan(0);

    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A store that sets no tip keys or split ways, and an edge too old to send them, both offer what the
// till always offered: tip keys of five, ten and fifteen percent, 4,895₫, 9,790₫ and 14,685₫ of the
// salad's 97,900₫, and an even split of two to six guests.
//
// The second half is the one only a browser can see. An edge from before the settings sends no
// `tip_percents` and no `split_ways_max`, and the till must fall back to its own rather than offer
// none. The price book is read from the real edge and the fields taken out on the way, which is what
// an older edge's answer is.
test("a store that sets nothing, and an edge too old to send the settings, offer today's keys and split", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addStarter(page);
    const table = new URL(page.url()).pathname.split("/")[2];
    const today = ["VND 4,895", "VND 9,790", "VND 14,685"];
    const twoToSix = ["2", "3", "4", "5", "6"];

    await sendThenTakePayment(page);
    await expectAmountDue(page, "VND 97,900");
    await expect(page.locator('[data-step="setTip"] [data-tender-amount]')).toHaveText(today);
    await expect(page.locator('[data-step="splitEvenly"]')).toHaveText(twoToSix);

    let older = 0;
    await page.route("**/api/menu*", async (route) => {
      const response = await fetchWhole(route);
      const book = await response.json();
      delete book.tip_percents;
      delete book.split_ways_max;
      older += 1;
      await route.fulfill({ response, json: book });
    });
    await page.goto(`${edge.baseURL}/table/${table}/pay`);
    await expectAmountDue(page, "VND 97,900");
    await expect(page.locator('[data-step="setTip"] [data-tender-amount]')).toHaveText(today);
    await expect(page.locator('[data-step="splitEvenly"]')).toHaveText(twoToSix);
    expect(older, "the price book the till read came from the older edge").toBeGreaterThan(0);
  } finally {
    await edge.stop();
  }
});

/**
 * Scans `code` as a keyboard-wedge scanner does: its digits and Enter, each key stamped with the
 * time the scanner sent it, 5 ms apart. The till tells a scan from typing by those stamps
 * (`src/state/scan-reader.ts`). `page.keyboard.type` stamps each key when the browser receives it,
 * so under parallel workers a busy machine could space two keys past the store's 50 ms window and
 * the till rightly read the rest as typing, losing the first digits; a hardware scanner's keys keep
 * the times they were sent.
 */
async function scanCode(page, code) {
  const cdp = await page.context().newCDPSession(page);
  const sent = Date.now() / 1000;
  const keys = [...code, "Enter"];
  for (const [index, key] of keys.entries()) {
    const enter = key === "Enter";
    const stamp = {
      key,
      code: enter ? "Enter" : `Digit${key}`,
      windowsVirtualKeyCode: enter ? 13 : key.charCodeAt(0),
      timestamp: sent + index * 0.005,
    };
    await cdp.send("Input.dispatchKeyEvent", { type: "keyDown", text: enter ? "\r" : key, ...stamp });
    await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", ...stamp });
  }
  await cdp.detach();
}

// A barcode scan adds the item (ADR-0222 decisions 2 and 7). The edge here sells by no barcode, so
// its menu read is given one, as a bakery's would carry: the scanner's digits and Enter, typed
// faster than a person, add the item whose barcode it is, and a code the menu does not carry says so.
test("a scan adds the item whose barcode it is, and an unknown code says so", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.route("**/api/menu*", async (route) => {
      const response = await fetchWhole(route);
      const book = await response.json();
      book.barcode_enabled = true;
      book.items[0].barcodes = ["40000015"];
      await route.fulfill({ response, json: book });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(0);
    await page.evaluate(() => document.activeElement instanceof HTMLElement && document.activeElement.blur());
    await scanCode(page, "40000015");
    await expectLineAdded(page);

    await scanCode(page, "40000022");
    await expect(page.locator('[data-outcome="scan-unknown"]')).toContainText("40000022");
  } finally {
    await edge.stop();
  }
});

// A store that splits a bill more ways keeps the split in one row (ADR-0160 decision 2).
//
// `POS_DEMO_PROFILE=tender-keys` lets an even split go up to twelve guests, the most a store may
// set: eleven keys, which a phone's width cannot hold. A second line of them would push the tenders
// down on every bill, split or not, so the row scrolls sideways instead, as the kitchen board's
// station tabs do: every key on one line, the last one reached by scrolling the row, and the first
// tender still on a phone's screen with the page where it opened. Then the edge says eight, and the
// row offers two to eight the same way.
test("a store that splits up to twelve ways keeps one row that scrolls, and the tenders on screen", async ({
  page,
}) => {
  const edge = await startEdge("tender-keys");
  try {
    await page.setViewportSize({ width: 390, height: 844 });
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addStarter(page);
    const table = new URL(page.url()).pathname.split("/")[2];
    await sendThenTakePayment(page);
    await expectAmountDue(page, "VND 97,900");

    const ways = page.locator('[data-step="splitEvenly"]');
    const offersInOneRow = async (most) => {
      await expect(ways).toHaveText(Array.from({ length: most - 1 }, (_, index) => `${index + 2}`));
      const lines = await ways.evaluateAll(
        (keys) => new Set(keys.map((key) => Math.round(key.getBoundingClientRect().top))).size,
      );
      expect(lines, "every guest count sits on one line").toBe(1);
      await expect(page.locator('[data-step="payExact"]')).toBeInViewport();
    };

    await offersInOneRow(12);
    const row = await ways
      .first()
      .evaluate((key) => ({ content: key.closest("[data-more]").scrollWidth, box: key.closest("[data-more]").clientWidth }));
    expect(row.content, "the row scrolls sideways rather than wrapping").toBeGreaterThan(row.box);
    await ways.last().click();
    await expect(ways.last()).toHaveAttribute("aria-pressed", "true");
    await expect(page.locator('[data-outcome="share-due"]')).toBeVisible();

    let rewritten = 0;
    await page.route("**/api/menu*", async (route) => {
      const response = await fetchWhole(route);
      const book = await response.json();
      book.split_ways_max = 8;
      rewritten += 1;
      await route.fulfill({ response, json: book });
    });
    await page.goto(`${edge.baseURL}/table/${table}/pay`);
    await expectAmountDue(page, "VND 97,900");
    await offersInOneRow(8);
    expect(rewritten, "the price book the till read said eight").toBeGreaterThan(0);
  } finally {
    await edge.stop();
  }
});

// A bill larger than the largest note takes any amount the guest hands over.
//
// The quick-cash keys were "every note at least as large as the bill". That is the same answer while
// the bill is smaller than the largest note, and no answer at all above it: Vietnam's largest note is
// 500,000₫, so a family dinner offered "Exact" and nothing else, and a cashier handed 1,300,000₫ could
// neither record it nor see the change. The keys are now the smallest pile of each note that covers
// the bill, and "Other amount" takes whatever pile no key names.
//
// The demo store publishes no notes, and an empty list means "the exact amount only", so this hands
// the till Vietnam's own six — the country pack's list — by changing that one field of
// `GET /api/locale`, as the exponent test below does with its field. Four pizzas are 596,000₫ plus
// ten percent: 655,600₫. Piles of 500,000₫, 200,000₫, 100,000₫ and 20,000₫ notes cover it at
// 1,000,000, 800,000, 700,000 and 660,000; before the change the row was "Exact" alone.
//
// Then the pad: a figure short of the bill says by how much and cannot be taken, and one that covers
// it settles with the change the screen showed.
test("a bill larger than the largest note takes any amount handed over", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.route("**/api/locale", async (route) => {
      const response = await fetchWhole(route);
      const body = await response.json();
      await route.fulfill({
        response,
        json: {
          ...body,
          cash_denominations: [10_000, 20_000, 50_000, 100_000, 200_000, 500_000],
        },
      });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    for (let pizza = 0; pizza < 4; pizza += 1) {
      await addItemWithAChoice(page);
    }

    await sendThenTakePayment(page);
    await expectAmountDue(page, "VND 655,600");
    await expect(page.locator('[data-step="payExact"] [data-tender-label]')).toHaveText("Exact");
    await expect(page.locator('[data-step="setTender"]')).toHaveText([
      "VND 660,000",
      "VND 700,000",
      "VND 800,000",
      "VND 1,000,000",
    ]);

    await page.locator('[data-step="typeTender"]').click();
    const keypad = page.locator('[data-step="tenderKeypad"]');
    // The pad names the field it types into, and that field wears the mark.
    await expect(keypad).toHaveAttribute("aria-controls", "typed-tender");
    await expect(page.locator("#typed-tender")).toHaveAttribute("data-bound", "");
    for (const digit of ["6", "0", "0", "0", "0", "0"]) {
      await keypad.getByRole("button", { name: digit, exact: true }).click();
    }
    await expect(page.locator('[data-outcome="typed-tender"]')).toHaveText("VND 600,000");
    await expect(page.getByText("Short by VND 55,600")).toBeVisible();
    await expect(page.locator('[data-step="payCash"]')).toBeDisabled();

    await keypad.getByRole("button", { name: "Clear the amount" }).click();
    for (const digit of ["1", "3", "0", "0", "0", "0", "0"]) {
      await keypad.getByRole("button", { name: digit, exact: true }).click();
    }
    await expect(page.locator('[data-outcome="typed-tender"]')).toHaveText("VND 1,300,000");
    await expect(page.getByText("VND 644,400", { exact: true })).toBeVisible();

    await page.locator('[data-step="payCash"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.getByText("VND 644,400", { exact: true })).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// The store's language is read only after sign-in, so the screens before it used to be English on a
// Vietnamese store after every reload (pilot run 2, N8). The till now remembers what the store said,
// and a language the operator chose on the device still wins over it.
test("a till remembers the store's language for the screens before sign-in", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.route("**/api/locale", async (route) => {
      const response = await fetchWhole(route);
      // A read that reaches the edge once nobody is signed in is refused, as it should be: it is
      // passed on as it came. On CI one landed just after the sign-out and its body was no JSON.
      if (!response.ok()) {
        await route.fulfill({ response });
        return;
      }
      const body = await response.json();
      await route.fulfill({ response, json: { ...body, display_language: "vi-VN" } });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await expect(page.locator("html")).toHaveAttribute("lang", "vi");

    await page.getByRole("button", { name: "Đăng xuất" }).click();
    await expect(page).toHaveURL(/\/signin$/);
    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("lang", "vi");
    await expect(page.getByText("Nhập mã nhân viên và mã PIN để bắt đầu ca làm.")).toBeVisible();

    await page.evaluate(() => localStorage.setItem("pos.locale", "en"));
    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("lang", "en");
    await expect(page.getByText("Enter your staff code and PIN to start your shift.")).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A device that has never signed in learns the store's language from the session read, which needs
// no sign-in (pilot run 2, N8): until then a fresh till drew its sign-in screen in English on a
// Vietnamese store, because the language came only from `GET /api/locale`, behind the sign-in.
// The operator's own choice on the device still wins.
test("a fresh device that never signed in shows the store's language", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.route("**/api/session", async (route) => {
      const response = await fetchWhole(route);
      const body = await response.json();
      await route.fulfill({ response, json: { ...body, display_language: "vi-VN" } });
    });
    await pair(page, edge);
    await expect(page.locator("html")).toHaveAttribute("lang", "vi");
    await expect(page.getByText("Nhập mã nhân viên và mã PIN để bắt đầu ca làm.")).toBeVisible();

    await page.evaluate(() => localStorage.setItem("pos.locale", "en"));
    await page.reload();
    await expect(page.getByText("Enter your staff code and PIN to start your shift.")).toBeVisible();
    await expect(page.locator("html")).toHaveAttribute("lang", "en");
  } finally {
    await edge.stop();
  }
});

// A bill split three ways settles with each guest's own tender, and the cash guest's change.
//
// The edge settles a bill in one step, with payments that add up to the total exactly, so the pay
// screen holds each guest's share until the last one lands. A share is what is left divided by the
// shares still to pay, rounded up: four pizzas are 655,600₫, and three ways that is 218,534₫, then
// 218,533₫ twice, which add back up to the bill to the đồng.
//
// The first guest's share is taken and then given back — "Undo" — to prove the shares are worked out
// again from what is left rather than remembered. Then QR, card, and the third guest pays cash with
// a 250,000₫ pile, which the quick keys offer for a 218,533₫ share once the till has Vietnam's notes
// (injected as in the test above). The settled panel's change is that guest's 31,467₫: the change
// is summed over every payment on the bill, and only the cash share has any.
test("a bill split three ways settles with each guest's own tender, and the cash guest's change", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await page.route("**/api/locale", async (route) => {
      const response = await fetchWhole(route);
      const body = await response.json();
      await route.fulfill({
        response,
        json: {
          ...body,
          cash_denominations: [10_000, 20_000, 50_000, 100_000, 200_000, 500_000],
        },
      });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    for (let pizza = 0; pizza < 4; pizza += 1) {
      await addItemWithAChoice(page);
    }

    await sendThenTakePayment(page);
    await expectAmountDue(page, "VND 655,600");
    await page.getByRole("button", { name: "Split between 3 guests" }).click();
    const share = page.locator('[data-outcome="share-due"]');
    await expect(share).toHaveText("VND 218,534");

    await page.locator('[data-step="payQr"]').click();
    await expect(page.locator('[data-outcome="share-taken"]')).toHaveCount(1);
    await expect(share).toHaveText("VND 218,533");

    await page.locator('[data-step="payCard"]').click();
    await expect(page.locator('[data-outcome="share-taken"]')).toHaveCount(2);
    await expect(share).toHaveText("VND 218,533");
    await expect(page.locator('[data-step="payExact"] [data-tender-label]')).toHaveText("Exact");
    await expect(page.locator('[data-step="setTender"]')).toHaveText([
      "VND 250,000",
      "VND 300,000",
      "VND 400,000",
      "VND 500,000",
    ]);
    await page.locator('[data-step="setTender"]').first().click();
    await page.locator('[data-step="payCash"]').click();

    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.getByText("VND 31,467", { exact: true })).toBeVisible();
  } finally {
    await edge.stop();
  }
});

/** The rendered font size of the first element `locator` matches, in pixels. */
async function fontSize(locator) {
  return locator.first().evaluate((element) => Number.parseFloat(getComputedStyle(element).fontSize));
}

// The change is what the cashier does next, so it is the largest figure once a cash payment settles,
// at a table and at the counter (UX-15). It was a line of small grey text under the receipt number.
test("the change to hand back is the largest figure once cash settles", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.route("**/api/locale", async (route) => {
      const response = await fetchWhole(route);
      const body = await response.json();
      // One note, larger than either sale: the key after "Exact" is that note whether or not the
      // amount has landed when it is tapped, so the change is never nothing. On the pay screen and
      // at the counter Exact takes the cash itself (ADR-0321 decision 8, ADR-0336), so the note is
      // the first `setTender` on both.
      const notes = [500_000]; await route.fulfill({ response, json: { ...body, cash_denominations: notes } });
    });
    await pair(page, edge);
    await signIn(page, edge);
    for (const [reach, note] of [
      [
        async () => {
          await seatTable(page);
          await addItem(page);
          await sendThenTakePayment(page);
        },
        0,
      ],
      [
        async () => {
          await aWalkInToCharge(page);
          await page.locator('[data-step="charge"]').first().click();
        },
        0,
      ],
    ]) {
      await reach();
      await page.locator('[data-step="setTender"]').nth(note).click();
      await page.locator('[data-step="payCash"]').click();
      const settled = page.locator('[data-outcome="settled"]');
      await expect(settled).toBeVisible();
      const change = page.locator('[data-outcome="change-due"]');
      await expect(change).toBeVisible();
      expect(await fontSize(change)).toBeGreaterThan(await fontSize(settled));
      // The largest type token (40 px), which grows with the device's text size, at both.
      expect(await fontSize(change)).toBe(40);
      await page.locator('a[href="/"]').first().click();
    }
  } finally {
    await edge.stop();
  }
});

// An even split's shares are the edge's (ADR-0220, UX-5): each is recorded as it is taken, so a
// reload, leaving and coming back, or another till finds the share already taken, what is paid and
// only the rest owed. It used to live in the tab's storage, and before that only on the screen, and
// a reopened bill was taken whole after a guest had paid their half.
test("an even split's shares are recorded as they are taken, and a reload or another tab sees them", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await addItem(page);
    await sendThenTakePayment(page);
    await page.getByRole("button", { name: "Split between 2 guests" }).click();
    const share = page.locator('[data-outcome="share-due"]');
    await expect(share).toBeVisible();
    await page.locator('[data-step="payCard"]').click();
    await expect(page.locator('[data-outcome="share-taken"]')).toHaveCount(1);
    await expect(page.locator('[data-outcome="paid-so-far"]')).toBeVisible();
    const rest = await share.textContent();

    await page.reload();
    await expect(page.locator('[data-outcome="share-taken"]')).toHaveCount(1);
    await expect(share).toHaveText(rest ?? "");

    // A tab with none of this one's storage reads the same bill from the edge: what is paid and
    // the share left.
    const other = await page.context().newPage();
    try {
      await other.goto(page.url());
      await expect(other.locator('[data-outcome="share-taken"]')).toHaveCount(1);
      await expect(other.locator('[data-outcome="share-due"]')).toHaveText(rest ?? "");
    } finally {
      await other.close();
    }

    // Leaving needs no warning now: nothing is held on this till.
    await page.getByRole("link", { name: "← Order" }).click();
    await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
    await page.locator('[data-step="takePayment"]').click();
    await expect(page.locator('[data-outcome="share-taken"]')).toHaveCount(1);
    await expect(share).toHaveText(rest ?? "");

    await page.locator('[data-step="payCash"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A part-paid bill is voided whole and gives each payment back (ADR-0220 decision 4): a guest's
// share taken by card, then the bill voided with the manager's PIN, and the screen says what was
// given back rather than that no money was taken.
test("a part-paid bill can be voided, and the screen says each payment was given back", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await addItem(page);
    await sendThenTakePayment(page);
    await page.getByRole("button", { name: "Split between 2 guests" }).click();
    await page.locator('[data-step="payCard"]').click();
    await expect(page.locator('[data-outcome="share-taken"]')).toHaveCount(1);

    await page.locator('[data-step="askVoidBill"]').click();
    await page.locator("#void-bill-approver-code").fill(edge.staffCode);
    await page.locator("#void-bill-approver-pin").fill(edge.staffPin);
    await page.locator('[data-step="voidBillReason"]').first().click();
    await expect(page.locator('[data-outcome="bill-voided"]')).toBeVisible();
    await expect(page.locator('[data-outcome="void-gave-back"]')).toContainText("given back");
  } finally {
    await edge.stop();
  }
});

// A discounted bill spells out its arithmetic (UX-11): the lines before tax, what came off, and the
// edge's tax on what is left, so the rows add up to the total. It used to show the discount and a
// total that was not the old one less the discount, with nothing to say the tax had changed.
test("a discounted bill shows its subtotal, the discount and the tax, and they add up", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await addItem(page);
    await sendThenTakePayment(page);
    await expect(page.locator('[data-outcome="bill-tax"]')).toHaveCount(0);

    await page.locator('[data-step="askDiscount"]').click();
    await page.locator("#discount-amount").fill("10000");
    const code = page.locator("#discount-approver-code");
    if ((await code.count()) > 0) {
      await code.fill(edge.staffCode);
      await page.locator("#discount-approver-pin").fill(edge.staffPin);
    }
    await page.locator('[data-step="discountReason"]').first().click();
    await expect(page.locator('[data-outcome="bill-discounted"]')).toBeVisible();

    const figure = async (selector) =>
      Number((await page.locator(selector).last().textContent()).replace(/[^0-9]/g, ""));
    const subtotal = await figure('[data-outcome="bill-subtotal"] span.tabular-nums');
    const discount = await figure('[data-outcome="bill-discounted"] span.tabular-nums');
    const tax = await figure('[data-outcome="bill-tax"] span.tabular-nums');
    const total = Number(
      (await page.locator("p.text-2xl.tabular-nums").first().textContent()).replace(/[^0-9]/g, ""),
    );
    expect(discount).toBe(10000);
    expect(subtotal - discount + tax).toBe(total);
  } finally {
    await edge.stop();
  }
});

// A price changed before the bill opens, and a line given away on the bill (ADR-0219): each cites a
// reason the store publishes for it, with a manager's badge and PIN where the store asks for one, and
// the edge's figures replace the till's: the line's new total, then the bill with the comp off it.
test("a line is repriced before the bill opens, and another is comped on the bill", async ({ page }) => {
  const edge = await startEdge();
  const approve = async (prefix) => {
    const code = page.locator(`#${prefix}-approver-code`);
    if ((await code.count()) > 0) {
      await code.fill(edge.staffCode);
      await page.locator(`#${prefix}-approver-pin`).fill(edge.staffPin);
    }
  };
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    // Two different dishes: the same one twice is one line of two (ADR-0321 decision 6).
    await addItem(page);
    await addByName(page, "iced");

    // Price is in the line's own menu, which keeps the line on one row.
    await page.getByRole("button", { name: /^More for / }).first().click();
    await page.locator('[data-step="askReprice"]').first().click();
    const keypad = page.locator('[data-step="repriceKeypad"]');
    for (const digit of ["5", "0", "0", "0", "0"]) {
      await keypad.getByRole("button", { name: digit, exact: true }).click();
    }
    await approve("reprice");
    await page.locator('[data-step="repriceReason"]').first().click();
    await expect(page.locator('[data-outcome="reprice-panel"]')).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-added"]').first()).toContainText("VND 50,000");

    await sendThenTakePayment(page);
    await expect(page.locator('[data-step="askReprice"]')).toHaveCount(0);
    await page.locator('[data-step="askComp"]').click();
    await page.locator('[data-step="compLine"]').first().click();
    await approve("comp");
    await page.locator('[data-step="compReason"]').first().click();
    await expect(page.locator('[data-outcome="line-comped"]')).toBeVisible();
    await expect(page.locator('[data-outcome="bill-subtotal"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A read of what is open, landing while a line's price is being typed, leaves the keypad where it is.
// The live read used to put a new object in place of every line, and the order screen, which lists
// lines by object, rebuilt every row and closed the open keypad (CI job 158341596348, once the debug
// edge answered faster). Here the read is made to land at that moment: the second line's own event is
// held back, so the till reads what is open after waiting for it (`state/optimistic.ts`), and that
// read is held until a digit has been typed.
test("a live read that lands while a price is typed keeps the keypad open", async ({ page }) => {
  const edge = await startEdge();
  let holding = false;
  await page.routeWebSocket(
    (url) => url.pathname === "/ws",
    (link) => {
      const edgeSide = link.connectToServer();
      edgeSide.onMessage((message) => {
        if (holding && String(message).includes("sales.order_line.added")) {
          return;
        }
        link.send(message);
      });
    },
  );
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);

    // The read the till makes for the held-back line is itself held until a digit is typed, so it
    // lands with the keypad open, every time.
    holding = true;
    let release = () => {};
    const released = new Promise((resolve) => {
      release = resolve;
    });
    let asked = () => {};
    const readAsked = new Promise((resolve) => {
      asked = resolve;
    });
    await page.route("**/api/orders/live", async (route) => {
      asked();
      await released;
      await route.continue();
    });
    // A different dish, so the tap adds a line rather than raising the first (ADR-0321 decision 6).
    await page.locator("#menu-search").fill("iced");
    await page.locator('[data-step="onItem"]').first().click();
    // Price is in the line's own menu, which keeps the line on one row.
    await page.getByRole("button", { name: /^More for / }).first().click();
    await page.locator('[data-step="askReprice"]').first().click();
    const keypad = page.locator('[data-step="repriceKeypad"]');
    await keypad.getByRole("button", { name: "5", exact: true }).click();
    await readAsked;
    const liveRead = page.waitForResponse((response) => new URL(response.url()).pathname === "/api/orders/live");
    release();
    await liveRead;

    await expect(page.locator('[data-outcome="reprice-panel"]')).toHaveCount(1);
    await expect(page.locator('[data-outcome="reprice-typed"]')).toHaveText("5");
    await keypad.getByRole("button", { name: "0", exact: true }).click();
    await expect(page.locator('[data-outcome="reprice-typed"]')).toHaveText("50");
  } finally {
    await edge.stop();
  }
});

// A table split by item charges each guest their own part, and waits for the last one (ADR-0128).
//
// The guest who only had a drink pays for the drink: the iced tea is split off, its part reads what
// it is for and its own 43,450₫, and it settles by QR. The salad's part is still open, so the table
// is still awaiting payment on the floor — it used to go to cleaning when the first guest paid, with
// half the bill never collected. The way back to the rest is the ordinary one, the table and then
// Take payment, which lands on the salad's part and its 97,900₫. Only once that settles does the
// table want cleaning, and that last settle, with no part left, is back on the floor by itself
// (ADR-0339), where the first, with a part still open, kept the settled panel.
test("a table split by item charges each guest their own part, and waits for the last", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aTableWithTheDrinkSplitOff(page);
    await page.locator('[data-step="payQr"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.locator('[data-step="nextBill"]')).toHaveText("Pay the next bill (1 left)");

    await page.getByRole("button", { name: "Back to floor" }).click();
    const firstDot = page.locator('[data-step="onCard"]').first().locator("span.rounded-full");
    await expect(firstDot).toHaveClass(/bg-awaiting/);

    await page.locator('[data-step="onCard"]').first().click();
    await sendThenTakePayment(page);
    await expect(page.locator('[data-outcome="bill-part"]')).toHaveText("For: 1 × Garden salad");
    await expectAmountDue(page, "VND 97,900");
    await page.locator('[data-step="payCard"]').click();
    await expectRoute(page, "/", "the last part's settle");
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.locator('[data-step="nextBill"]')).toHaveCount(0);
    await expect(firstDot).toHaveClass(/bg-cleaning/);
  } finally {
    await edge.stop();
  }
});

// A split table's food stays on the kitchen board until its last part is paid.
//
// The board draws the orders still owing money, and a settle took the order off it. With one bill per
// table that was right; with a split table it took the salad off the board when the guest with the
// drink paid, while the salad was still to be made. The order leaves the board with its last part.
test("a split table's food stays on the kitchen board until its last part is paid", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addByName(page, "salad");
    await addByName(page, "iced");
    await sendOrder(page);
    await sendThenTakePayment(page);
    await page.locator('[data-step="splitByItem"]').click();
    await page.locator('[data-step="pickLine"]', { hasText: "Iced tea" }).click();
    await page.locator('[data-step="splitOff"]').click();
    await expect(page.locator('[data-outcome="bill-part"]')).toHaveText("For: 1 × Iced tea");
    await page.locator('[data-step="payQr"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();

    await navigateTo(page, "/kds");
    await expect(page.getByText("Garden salad").first()).toBeVisible();

    await navigateTo(page, "/");
    await page.locator('[data-step="onCard"]').first().click();
    await sendThenTakePayment(page);
    await expect(page.locator('[data-outcome="bill-part"]')).toHaveText("For: 1 × Garden salad");
    await page.locator('[data-step="payQr"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await navigateTo(page, "/kds");
    await expect(page.getByText("Garden salad")).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// A table split by seat pays seat by seat, and the table's own dishes are a bill of their own.
//
// The seat each dish was ordered for is on the line, so the split is one tap with nothing to pick.
// Seat 1 had the salad and seat 2 the iced tea; the bottled water was ordered for the table, with no
// seat, and a line cannot be halved — so it becomes a third bill rather than landing on whichever
// seat the code happened to sort last. Each part says whose it is.
test("a table split by seat pays seat by seat, with the table's own dishes as a bill of their own", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    const seats = page.locator('[data-step="chooseSeat"]');
    await seats.nth(0).click();
    await addByName(page, "salad");
    await seats.nth(1).click();
    await addByName(page, "iced");
    // Tapping the chosen seat again clears it: the water is the table's.
    await seats.nth(1).click();
    await addByName(page, "water");

    await sendThenTakePayment(page);
    await expect(page.locator('[data-step="splitBySeat"]')).toHaveText("Split by seat (3 bills)");
    await page.locator('[data-step="splitBySeat"]').click();

    const part = page.locator('[data-outcome="bill-part"]');
    await expect(part).toHaveText("Seat 1 · For: 1 × Garden salad");
    await expectAmountDue(page, "VND 97,900");
    await page.locator('[data-step="payQr"]').click();
    await expect(page.locator('[data-step="nextBill"]')).toHaveText("Pay the next bill (2 left)");
    await page.locator('[data-step="nextBill"]').click();

    await expect(part).toHaveText("Seat 2 · For: 1 × Iced tea");
    await expectAmountDue(page, "VND 43,450");
    await page.locator('[data-step="payQr"]').click();
    await page.locator('[data-step="nextBill"]').click();

    await expect(part).toHaveText("For: 1 × Bottled water");
    await expectAmountDue(page, "VND 9,900");
    await page.locator('[data-step="payCash"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.locator('[data-step="nextBill"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// A split made by mistake is put back together: a merge into the bill on screen, which then owes the
// whole table again and settles as one.
test("a split made by mistake is put back together", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aTableWithTheDrinkSplitOff(page);
    await page.getByRole("button", { name: "Put the 2 bills back together" }).click();
    await expect(page.locator('[data-outcome="bill-part"]')).toHaveCount(0);
    await expectAmountDue(page, "VND 141,350");
    await page.locator('[data-step="payCash"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.locator('[data-step="nextBill"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// ADR-0204 for a split: a split the edge committed but whose answer never reached the till is not
// rolled back. The till reads the table's bills again and puts the part it split off on screen.
test("a split whose answer is lost is sent again under its key, and splits once", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addByName(page, "salad");
    await addByName(page, "iced");
    await sendThenTakePayment(page);
    const sent = await loseAnswer(page, "**/api/bills/*/split");
    await page.locator('[data-step="splitByItem"]').click();
    await page.locator('[data-step="pickLine"]', { hasText: "Iced tea" }).click();
    await page.locator('[data-step="splitOff"]').click();
    await expect(page.locator('[data-outcome="split-pending"]')).toContainText("Checking with the store server");
    await expect(page.locator('[data-outcome="bill-part"]')).toHaveText("For: 1 × Iced tea");
    await expect(page.locator('[data-outcome="money-refused"]')).toHaveCount(0);
    await expectSentAgain(sent);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// ADR-0204 for a split that never reached the edge: found not made, and only then rolled back.
test("a split that never reached the store server is sent again, and splits", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addByName(page, "salad");
    await addByName(page, "iced");
    await sendThenTakePayment(page);
    const sent = await loseAnswer(page, "**/api/bills/*/split", { reaches: false });
    await page.locator('[data-step="splitByItem"]').click();
    await page.locator('[data-step="pickLine"]', { hasText: "Iced tea" }).click();
    await page.locator('[data-step="splitOff"]').click();
    await expect(page.locator('[data-outcome="split-pending"]')).toBeVisible();
    await expect(page.locator('[data-outcome="bill-part"]')).toHaveText("For: 1 × Iced tea");
    await expectSentAgain(sent);
  } finally {
    await edge.stop();
  }
});

// Safeguard 3 for a split (ADR-0196): the edge's refusal rolls the screen back with its own
// sentence, which the cashier dismisses; nothing is split.
test("a split the store server refuses says why and leaves the bill whole", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addByName(page, "salad");
    await addByName(page, "iced");
    await sendThenTakePayment(page);
    await refusePost(page, "**/api/bills/*/split", "SPLIT_NOT_A_PARTITION");
    await page.locator('[data-step="splitByItem"]').click();
    await page.locator('[data-step="pickLine"]', { hasText: "Iced tea" }).click();
    await page.locator('[data-step="splitOff"]').click();
    await expect(page.locator('[data-outcome="money-refused"]')).toContainText(
      "Each item must be on exactly one part of the split.",
    );
    await expect(page.getByRole("alertdialog")).toBeVisible();
    await page.locator('[data-step="dismissRefusal"]').click();
    await expect(page.locator('[data-outcome="bill-part"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// The tap that took the money, or was refused, removes or disables its own button, so the focus was
// left nowhere: a keyboard began again at the top of the page and a screen reader said nothing.
test("the focus goes to what a payment left, and to a refusal and back", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addByName(page, "salad");
    await addByName(page, "iced");
    await sendThenTakePayment(page);
    await refusePost(page, "**/api/bills/*/split", "SPLIT_NOT_A_PARTITION");
    await page.locator('[data-step="splitByItem"]').click();
    await page.locator('[data-step="pickLine"]', { hasText: "Iced tea" }).click();
    await page.locator('[data-step="splitOff"]').click();
    const refusal = page.getByRole("alertdialog", { name: "Each item must be on exactly one part of the split." });
    await expect(refusal).toBeFocused();
    await expect(refusal).toBeInViewport();
    // The panel, not its button: the Enter that made the act must not dismiss the answer.
    await page.keyboard.press("Enter");
    await expect(refusal).toBeVisible();
    await page.keyboard.press("Tab");
    await expect(page.locator('[data-step="dismissRefusal"]')).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(refusal).toHaveCount(0);

    // With change to hand back, the panel stays (ADR-0339) and says how much.
    await page.locator('[data-step="typeTender"]').click();
    for (const digit of "200000") {
      await page.locator('[data-step="tenderKeypad"]').getByRole("button", { name: digit, exact: true }).click();
    }
    await page.locator('[data-step="payCash"]').click();
    const settled = page.getByRole("region", { name: "Settled" });
    await expect(settled).toBeFocused();
    await expect(settled).toHaveAccessibleDescription(/^Change/);
  } finally {
    await edge.stop();
  }
});

// ADR-0204 for a merge: committed with its answer lost, the till finds the absorbed bill merged and
// shows the bill whole again.
test("a merge whose answer is lost is sent again under its key, and the bill is whole again", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aTableWithTheDrinkSplitOff(page);
    const sent = await loseAnswer(page, "**/api/bills/*/merge");
    await page.getByRole("button", { name: "Put the 2 bills back together" }).click();
    await expect(page.locator('[data-outcome="merge-pending"]')).toBeVisible();
    await expectAmountDue(page, "VND 141,350");
    await expect(page.locator('[data-outcome="bill-part"]')).toHaveCount(0);
    await expect(page.locator('[data-outcome="money-refused"]')).toHaveCount(0);
    await expectSentAgain(sent);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// Safeguard 3 for a merge: the edge refuses bills of different orders with its own sentence.
test("a merge the store server refuses says why and keeps the parts", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aTableWithTheDrinkSplitOff(page);
    await refusePost(page, "**/api/bills/*/merge", "BILLS_ON_DIFFERENT_ORDERS");
    await page.getByRole("button", { name: "Put the 2 bills back together" }).click();
    await expect(page.locator('[data-outcome="money-refused"]')).toContainText("Bills on different orders cannot be merged");
    await page.locator('[data-step="dismissRefusal"]').click();
    await expect(page.locator('[data-outcome="bill-part"]')).toHaveText("For: 1 × Iced tea");
  } finally {
    await edge.stop();
  }
});

// A till that reloads mid-split still has every part to settle.
//
// The live read named one bill per order, the newest open one. A till that reloaded with both parts
// still owing learned only the salad's; it could settle that and then had no id for the drink, and
// asking for a bill again is refused while one is open — so the rest of the table could not be
// charged from that till. Every open part is on the read now. The reload lands on the pay screen
// itself, which reads what is open before it asks for anything, and offers the parts oldest first.
test("a till that reloads mid-split still has every part to settle", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aTableWithTheDrinkSplitOff(page);

    await page.reload();
    await expect(page.locator('[data-outcome="bill-part"]')).toHaveText("For: 1 × Iced tea");
    await expect(page.getByRole("button", { name: "Put the 2 bills back together" })).toBeVisible();
    await page.locator('[data-step="payQr"]').click();
    await expect(page.locator('[data-step="nextBill"]')).toHaveText("Pay the next bill (1 left)");
    await page.locator('[data-step="nextBill"]').click();
    await expect(page.locator('[data-outcome="bill-part"]')).toHaveText("For: 1 × Garden salad");
    await expectAmountDue(page, "VND 97,900");
    await page.locator('[data-step="payQr"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.locator('[data-step="nextBill"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

/** Opens the device menu (language, theme and text size) under the status bar, if it is not open already. */
async function openDeviceMenu(page) {
  if (!(await page.locator("#device-menu").isVisible())) {
    await page.locator('[data-outcome="device-menu-button"]').click();
  }
  await expect(page.locator("#device-menu")).toBeVisible();
}

// The language and the theme are in the device menu, not the status bar (step 0.9 of the UI plan):
// on every device class the bar holds one button for them, and the row it opens holds both. They
// took about 200 px of a terminal's header on every screen for something a till sets once.
for (const device of [
  { name: "a phone", width: 390, height: 844 },
  { name: "a tablet upright", width: 820, height: 1180 },
  { name: "a terminal", width: 1366, height: 768 },
]) {
  test(`on ${device.name}, the language and the theme are in the device menu`, async ({ page }) => {
    const edge = await startEdge();
    try {
      await page.setViewportSize({ width: device.width, height: device.height });
      await pair(page, edge);
      await signIn(page, edge);
      const header = page.locator("header");
      await expect(header.getByRole("button", { name: "Language" })).toHaveCount(0);
      await expect(header.getByRole("button", { name: "Dark theme" })).toHaveCount(0);
      const button = page.locator('[data-outcome="device-menu-button"]');
      await expect(button).toBeInViewport({ ratio: 1 });
      await expect(button).toHaveAttribute("aria-expanded", "false");
      await openDeviceMenu(page);
      await expect(button).toHaveAttribute("aria-expanded", "true");
      const menu = page.locator("#device-menu");
      await menu.getByRole("button", { name: "Dark theme" }).click();
      await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
      await expect(menu.getByRole("button", { name: "Light theme" })).toBeVisible();
      await menu.getByRole("button", { name: "Language" }).click();
      await expect(button).toHaveAttribute("aria-label", "Cài đặt thiết bị");
      await button.click();
      await expect(menu).toHaveCount(0);
    } finally {
      await edge.stop();
    }
  });
}

// A bright kitchen chooses light on the board, and a board that restarts comes back in it. The floor's
// screens on the same device are not touched, and a board nobody chose for stays dark.
test("a kitchen screen keeps the theme chosen on it across a reload, and is dark until then", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    const html = page.locator("html");
    await navigateTo(page, "/kds");
    await expect(html).toHaveAttribute("data-theme", "dark");
    await page.reload();
    await expect(html).toHaveAttribute("data-theme", "dark");

    await openDeviceMenu(page);
    await page.locator("#device-menu").getByRole("button", { name: "Light theme" }).click();
    await expect(html).toHaveAttribute("data-theme", "light");
    await page.reload();
    await untilStoreLoaded(page);
    await expect(page.locator('a[href="/expo"]').first()).toBeVisible();
    await expect(html).toHaveAttribute("data-theme", "light");
    await navigateTo(page, "/expo");
    await expect(html).toHaveAttribute("data-theme", "light");
    await navigateTo(page, "/");
    await expect(html).not.toHaveAttribute("data-theme");
  } finally {
    await edge.stop();
  }
});

// The text size is the device's (step 3.9): the device menu steps it standard, large, largest and
// back; the type grows with it and the page still does not scroll sideways; and it is still chosen
// after a reload, before anyone signs in again, because it is this screen's and not the person's.
test("the device menu sets this device's text size, and a reload keeps it", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.setViewportSize({ width: 390, height: 844 });
    await pair(page, edge);
    await signIn(page, edge);
    const html = page.locator("html");
    const bodySize = () => page.evaluate(() => parseFloat(getComputedStyle(document.body).fontSize));
    await expect(html).not.toHaveAttribute("data-text-scale");
    const standard = await bodySize();

    await openDeviceMenu(page);
    const menu = page.locator("#device-menu");
    await menu.getByRole("button", { name: "Large text" }).click();
    await expect(html).toHaveAttribute("data-text-scale", "large");
    await menu.getByRole("button", { name: "Largest text" }).click();
    await expect(html).toHaveAttribute("data-text-scale", "largest");
    expect(await bodySize()).toBeCloseTo(standard * 1.3, 1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);

    await page.reload();
    await expect(html).toHaveAttribute("data-text-scale", "largest");
    await openDeviceMenu(page);
    await menu.getByRole("button", { name: "Standard text" }).click();
    await expect(html).not.toHaveAttribute("data-text-scale");
    expect(await bodySize()).toBeCloseTo(standard, 1);
  } finally {
    await edge.stop();
  }
});

// Before anyone signs in, the status bar offers no destinations and no sign-out.
//
// Every destination only bounced back to sign-in, and a till that offers the kitchen before anyone
// has signed in looks as if it has forgotten who you are. The language and theme stay, because the
// first person to sign in may want them.
test("before anyone signs in, the status bar offers no destinations and no sign-out", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await expect(page.locator("header nav")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Sign out" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Language" })).toHaveCount(0);
    await openDeviceMenu(page);
    await expect(page.getByRole("button", { name: "Language" })).toHaveCount(1);

    await signIn(page, edge);
    await expect(page.locator("header nav")).toHaveCount(1);
    await expect(page.getByRole("button", { name: "Sign out" })).toHaveCount(1);
  } finally {
    await edge.stop();
  }
});

// On a terminal, the sign-in pad's digits are on screen without scrolling.
//
// Stacked under the fields, the pad's digit row sat below the fold of a 1366x768 till — the
// commonest Windows POS screen — so a PIN needed a scroll before its first digit. From a terminal
// up the fields and the pad sit side by side.
// On a 1024px till the status bar is one row in either language (UX-13). It wrapped to two or three
// rows, pushing every screen down. What does not fit of the destinations scrolls sideways, and the
// screen being shown is scrolled into view, so the cashier on the shift screen sees "Shift" lit.
test("on a 1024px till the status bar is one row, and the screen shown is in view", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.setViewportSize({ width: 1024, height: 768 });
    await pair(page, edge);
    await signIn(page, edge);
    const header = page.locator("header");
    for (const language of ["en", "vi"]) {
      for (const path of ["/", "/shift"]) {
        await navigateTo(page, path);
        const box = await header.boundingBox();
        expect(box?.height ?? 0, `${language} ${path}`).toBeLessThan(96);
        const shown = header.locator(`nav a[href="${path}"]`);
        await expect(shown).toBeInViewport({ ratio: 0.9 });
      }
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(1024);
      await openDeviceMenu(page);
      await page.getByRole("button", { name: language === "en" ? "Language" : "Ngôn ngữ" }).click();
    }
  } finally {
    await edge.stop();
  }
});

test("on a 1366x768 terminal the sign-in pad's digits are on screen without scrolling", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await page.setViewportSize({ width: 1366, height: 768 });
    await pair(page, edge);
    const zero = page.locator("#signin-pad").getByRole("button", { name: "0", exact: true });
    await expect(zero).toBeVisible();
    const box = await zero.boundingBox();
    expect(box, "the pad's 0 key has a box").not.toBeNull();
    expect((box?.y ?? 0) + (box?.height ?? 0)).toBeLessThanOrEqual(768);
  } finally {
    await edge.stop();
  }
});

// The Today screen names the shift in the till's language.
//
// The tile lower-cased the wire token and let CSS capitalise it, so a Vietnamese till read "Open"
// in English. It now uses the status bar's own sentences.
test("the Today screen names the shift in the till's language", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/today");
    await expect(page.locator('[data-outcome="today-shift"]')).toHaveText("none open");

    await openShift(page);
    await navigateTo(page, "/today");
    await expect(page.locator('[data-outcome="today-shift"]')).toHaveText("Shift open");
    await openDeviceMenu(page);
    await page.getByRole("button", { name: "Language" }).click();
    await expect(page.locator('[data-outcome="today-shift"]')).toHaveText("Đang mở ca");
  } finally {
    await edge.stop();
  }
});

// A guest's QR order shows its table by the floor's label, and the queue refreshes itself.
//
// The screen's classes were defined nowhere, so it rendered unstyled; it headed each card with the
// table's id rather than the label on the floor; and it loaded once, so an order placed after the
// screen opened sat unseen. The demo store takes no QR orders (they arrive from the cloud), so the
// queue's one route is answered here: empty on the first read, one order on the next. The page's
// clock is driven so the fifteen-second refresh happens now rather than in fifteen seconds.
test("a guest's QR order shows its table by the floor's label, and the queue refreshes itself", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await page.clock.install();
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    const table = new URL(page.url()).pathname.split("/")[2];
    await page.locator('a[href="/"]').first().click();

    let reads = 0;
    await page.route("**/api/orders/awaiting-confirmation", async (route) => {
      reads += 1;
      const money = (amount) => ({ amount_minor: amount, currency_code: "VND" });
      await route.fulfill({
        json: {
          orders:
            reads === 1
              ? []
              : [
                  {
                    order_id: "01J0000000000000000000GUES",
                    table_id: table,
                    items: [
                      {
                        display_name: "Iced tea",
                        quantity: { milli: 2000 },
                        line_total: money(79_000),
                        modifier_choices: [
                          { menu_item_id: "01J0000000000000000000LESS", display_name: "Less ice", quantity: 1 },
                        ],
                        note_present: true,
                        note: "No peanuts",
                      },
                    ],
                    total: money(86_900),
                  },
                ],
          reject_reasons: [],
        },
      });
    });

    await navigateTo(page, "/guests");
    await expect(page.getByText("No guest orders are waiting.")).toBeVisible();
    await page.clock.fastForward(16_000);

    const card = page.locator('[data-outcome="guest-order"]');
    await expect(card).toHaveCount(1);
    await expect(card.locator("h3")).toHaveText("Table 1");
    // What staff agree to is the whole of it: the options and the guest's note.
    await expect(card.locator('[data-outcome="waiting-choices"]')).toHaveText("Less ice");
    await expect(card.locator('[data-outcome="ticket-note"]')).toHaveText("! No peanuts");
    const accept = card.getByRole("button", { name: "Accept order" });
    const box = await accept.boundingBox();
    expect(box?.height ?? 0).toBeGreaterThanOrEqual(48);
  } finally {
    await edge.stop();
  }
});

// A guest order waits for somebody to look (ADR-0116), so every screen's bar says how many do, and on a
// phone the button the destinations fold behind.
test("the bar says how many guest orders wait for staff", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    const guests = page.locator('header nav a[href="/guests"]');
    await expect(guests).toHaveText("Guests");
    await page.route("**/api/sync", async (route) => {
      const response = await fetchWhole(route);
      await route.fulfill({ response, json: { ...(await response.json()), guest_orders_waiting: 2 } });
    });
    await page.reload();
    await expect(guests).toHaveText("Guests (2)");
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(page.locator('header button[aria-controls="status-menu"]')).toHaveText("More (2)");
  } finally {
    await edge.stop();
  }
});

// Confirming or refusing a guest's QR order paints first (ADR-0196 decision 1): the order leaves the
// queue on the tap. A refusal puts it back with its sentence; an answer that is lost puts it back and
// reads the queue again, which finds whether the store made it. The demo store takes no QR orders,
// so the queue and both acts are answered here, and each act is counted to show it is sent once.
// A delivery order whose app price differs from the menu past the vendor's tolerance is flagged on
// the guests' queue and the counter list before staff take it (ADR-0248 decision 1). minimal-edge
// takes no delivery order, so both reads are answered with a flagged one.
test("a delivery order priced off the menu is flagged on the guests' queue and the counter", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    const money = (amount) => ({ amount_minor: amount, currency_code: "VND" });
    const order = {
      order_id: "01J0000000000000000000DEL1",
      items: [{ display_name: "Margherita", quantity: { milli: 1000 } }],
      vendor_name: "Sandbox delivery",
      price_differs: true,
    };
    await page.route("**/api/orders/awaiting-confirmation", (route) =>
      route.fulfill({
        json: {
          orders: [{ ...order, table_id: "", items: [{ ...order.items[0], line_total: money(100_000) }], total: money(110_000), confirm_fires: false }],
          reject_reasons: [],
        },
      }),
    );
    await page.route("**/api/orders/open", (route) => route.fulfill({ json: [{ ...order, total_due: money(110_000) }] }));
    await navigateTo(page, "/guests");
    await expect(page.locator('[data-outcome="price-differs"]')).toHaveText(
      "The app's price differs from the menu. Check the order before accepting.",
    );
    await navigateTo(page, "/counter");
    await expect(page.locator('[data-step="charge"]').first()).toContainText("App price differs from the menu");
  } finally {
    await edge.stop();
  }
});

test("a guest's order confirmed or refused leaves the queue at once, and a refusal or a lost answer is read", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    const table = new URL(page.url()).pathname.split("/")[2];
    await page.locator('a[href="/"]').first().click();

    const money = (amount) => ({ amount_minor: amount, currency_code: "VND" });
    const waiting = new Set(["01J0000000000000000000GUE1", "01J0000000000000000000GUE2"]);
    await page.route("**/api/orders/awaiting-confirmation", (route) =>
      route.fulfill({
        json: {
          orders: [...waiting].map((order_id) => ({
            order_id,
            table_id: table,
            items: [{ display_name: "Iced tea", quantity: { milli: 1000 }, line_total: money(39_500) }],
            total: money(43_450),
          })),
          reject_reasons: [{ reason_code_id: "01J00000000000000000REASON", code: "KITCHEN_CLOSED", display_name: "Kitchen closed" }],
        },
      }),
    );
    await navigateTo(page, "/guests");
    const cards = page.locator('[data-outcome="guest-order"]');
    await expect(cards).toHaveCount(2);
    const accept = () => cards.first().getByRole("button", { name: "Accept order" });

    // Refused: the order is back, with the refusal's sentence.
    await refusePost(page, "**/api/orders/*/confirm", "TRANSITION_REFUSED");
    await accept().click();
    await expect(page.getByText("That is not possible right now").first()).toBeVisible();
    await expect(cards).toHaveCount(2);
    await page.unroute("**/api/orders/*/confirm");

    // Held: the order is off the queue before the edge answers, and stays off once it does.
    let answer = () => {};
    const answered = new Promise((resolve) => {
      answer = resolve;
    });
    let confirms = 0;
    await page.route("**/api/orders/*/confirm", async (route) => {
      confirms += 1;
      await answered;
      waiting.delete("01J0000000000000000000GUE1");
      await route.fulfill({ status: 204 });
    });
    await accept().click();
    await expect(cards).toHaveCount(1);
    answer();
    await expect(cards).toHaveCount(1);
    await expect.poll(() => confirms).toBe(1);

    // A refusal (to the kitchen) whose answer never came back from a store that made it: the order
    // comes back for a moment, and the queue's read takes it off again. Sent once.
    let rejects = 0;
    await page.route("**/api/orders/*/reject", async (route) => {
      rejects += 1;
      waiting.delete("01J0000000000000000000GUE2");
      await route.abort("connectionreset");
    });
    await cards.first().getByRole("button", { name: "Refuse" }).click();
    await page.getByRole("button", { name: "Kitchen closed" }).click();
    await expect(page.getByText("No guest orders are waiting.")).toBeVisible();
    // The request leaves after the frame that paints the change (ADR-0208).
    await expect.poll(() => rejects).toBe(1);
    await expect(page.getByText("No guest orders are waiting.")).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// Bumping a ticket paints first: it leaves the board on the tap. A bump the edge refuses brings it
// back with the refusal's sentence (substituted: the real edge bumps any fired line); a bump whose
// answer is lost brings it back and reads the open orders again, which find it bumped.
test("a ticket bumped leaves the board at once, a refusal brings it back, a lost answer is read again", async ({
  context,
}) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    await pair(till, edge);
    await signIn(till, edge);
    await seatTable(till);
    await addByName(till, "iced");
    await sendOrder(till);
    const board = await context.newPage();
    await board.goto(`${edge.baseURL}/kds`);
    const ticket = board.locator('[data-step="onBump"]');
    await expect(ticket).toHaveCount(1);

    await refusePost(board, "**/api/kds/bump", "TRANSITION_REFUSED");
    await ticket.click();
    await expect(board.locator('[data-outcome="kds-bump-refused"]')).toContainText("That is not possible right now");
    await expect(ticket).toHaveCount(1);
    await board.unroute("**/api/kds/bump");

    let bumps = 0;
    await board.route("**/api/kds/bump", async (route) => {
      bumps += 1;
      await route.fetch();
      await route.abort("connectionreset");
    });
    await ticket.click();
    await expect(board.locator('[data-outcome="kds-bump-refused"]')).toBeVisible();
    await expect(ticket).toHaveCount(0);
    await expect.poll(() => bumps).toBe(1);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await board.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// A guest's QR order that joins the table's order (ADR-0160 item 2, `docs/pos-spec.md` §13). The
// edge writes the guest's line on the guest's own order and then `sales.table.merged`, which puts
// it on the table's, and the till folds the two as they come. The frames are given the next
// positions on the stream, so they are heard as themselves, and the edge is asked nothing about
// them: what is on screen is the till's own fold of the merge, which is what this measures.
test("a guest's line that joins the table's order is on the table's order as it arrives", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    let link = null;
    let last = null;
    const carried = [];
    await page.routeWebSocket(
      (url) => url.pathname === "/ws",
      (socket) => {
        link = socket;
        socket.connectToServer().onMessage((message) => {
          const frame = JSON.parse(String(message));
          const { stream_id: streamId, sequence } = frame;
          last = typeof sequence === "number" ? { streamId, sequence } : last;
          carried.push(frame.event_type);
          socket.send(message);
        });
      },
    );
    await pair(page, edge);
    await signIn(page, edge);
    // The link's first attempt was refused before the device paired, and it retries on a back-off,
    // so it can still be down when the till reaches the floor. A line added then is announced to no
    // one and never carried. Seated and added once the link is open, the line's event is.
    await expect(page.getByText("Store connected")).toBeVisible();
    await seatTable(page);
    await addItem(page);
    const lines = page.locator('[data-outcome="line-added"]');
    await expect(lines).toHaveCount(1);
    // The link has carried the line's own event, so the frames below are the next ones after
    // everything the edge has said, rather than ones that race the line's.
    await expect.poll(() => carried.includes("sales.order_line.added")).toBe(true);
    const live = await page.evaluate(() =>
      fetch("/api/orders/live", {
        headers: { authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}` },
      }).then((response) => response.json()),
    );
    const tables = live[0].order_id;
    const guests = "01J0000000000000000000GUES";
    const next = (step) =>
      last === null ? {} : { stream_id: last.streamId, sequence: last.sequence + step };

    link.send(
      JSON.stringify({
        type: "event",
        event_type: "sales.order_line.added",
        payload: {
          order_id: guests,
          order_line_id: "01J0000000000000000000LINE",
          display_name: "Guest's iced tea",
          quantity: { milli: 1000 },
          line_total: { currency_code: "VND", amount_minor: 39_500 },
          note_present: false,
        },
        ...next(1),
      }),
    );
    // On the guest's own order, which this table does not show.
    await expect(page.getByText("Guest's iced tea")).toHaveCount(0);

    link.send(
      JSON.stringify({
        type: "event",
        event_type: "sales.table.merged",
        payload: { target_order_id: tables, merged_order_id: guests },
        ...next(2),
      }),
    );
    await expect(lines).toHaveCount(2);
    await expect(page.getByText("Guest's iced tea")).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A manager voids a bill on a till with no keyboard at all.
//
// The void, the fired-line void and the discount each asked for the manager's badge and PIN in
// plain inputs, which a fixed terminal with its on-screen keyboard switched off cannot fill — so on a
// POS Desktop touch screen none of the three could be approved. The panels now share
// `ApproverFields`, whose credential pad appears when a field takes focus and follows it: letters
// and digits for the badge, digits for the PIN.
//
// Driven with no `fill` after sign-in, like the keyboardless sign-in test, because `fill` is exactly
// what this device class lacks. The demo employee holds every permission, so they approve their own
// void. This is also the first browser run of the bill void, which the declared-flow harness skips
// because its credentials are typed mid-flow.
test("a manager voids a bill on a till with no keyboard, typing on the on-screen pad", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    await page.locator('[data-step="askVoidBill"]').click();

    const pad = page.locator("#void-bill-approver-pad");
    await expect(pad).toHaveCount(0);
    await page.locator("#void-bill-approver-code").click();
    for (const key of edge.staffCode.split("")) {
      await pad.getByRole("button", { name: key, exact: true }).click();
    }
    await expect(page.locator("#void-bill-approver-code")).toHaveValue(edge.staffCode);

    await page.locator("#void-bill-approver-pin").click();
    await expect(pad.getByRole("button", { name: "A", exact: true })).toHaveCount(0);
    for (const key of edge.staffPin.split("")) {
      await pad.getByRole("button", { name: key, exact: true }).click();
    }
    await expect(page.locator("#void-bill-approver-pin")).toHaveValue(edge.staffPin);

    await page.locator('[data-step="voidBillReason"]').first().click();
    await expect(page.locator('[data-outcome="bill-voided"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A drawer opened without a sale needs a manager's code and PIN and a reason (ADR-0165), which the
// declared flow cannot type between its taps. So this types them, and reads what the till says:
// the demo store has no drawer marked, so the opening is recorded and the till says to use the key.
test("a manager opens the drawer without a sale, and the till says what came of it", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/shift");
    await page.locator('[data-step="askOpenDrawer"]').click();
    await expect(page.locator('[data-step="drawerReason"]').first()).toBeDisabled();
    await page.locator("#no-sale-approver-code").fill(edge.staffCode);
    await page.locator("#no-sale-approver-pin").fill(edge.staffPin);
    await page.locator('[data-step="drawerReason"]').first().click();
    await expect(page.locator('[data-outcome="drawer-opened"]')).toBeVisible();
    await expect(page.locator('[data-outcome="drawer-opened"]')).toContainText("key");
  } finally {
    await edge.stop();
  }
});

// Cash paid in and out is the edge's to add up (ADR-0165): the shift shows the totals, a reload
// keeps them, and the close expects the float plus what came in less what went out.
test("cash paid in and out moves what the close expects, and a reload keeps it", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);

    await page.locator("#movement-amount").fill("20000");
    await page.locator('[data-step="askPaidIn"]').click();
    await page.locator('[data-step="movementReason"]').first().click();
    await expect(page.locator('[data-outcome="cash-moved"]')).toBeVisible();

    await page.locator("#movement-amount").fill("5000");
    await page.locator('[data-step="askPaidOut"]').click();
    await page.locator('[data-step="movementReason"]').first().click();
    await expect(page.locator('[data-outcome="cash-totals"]')).toContainText("20");
    await expect(page.locator('[data-outcome="cash-totals"]')).toContainText("5");

    await page.reload();
    await expect(page.locator('[data-outcome="cash-totals"]')).toBeVisible();

    // 100,000 float + 20,000 in - 5,000 out, and no sales.
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("115000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();
    await page.locator('[data-step="closeShift"]').click();
    const closed = page.locator('[data-outcome="shift-closed"]');
    await expect(closed).toBeVisible();
    await expect(closed.locator(".text-ok")).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A role may void a paid bill and not reprint one: the bar offered Today and the screen showed no bill
// to void. On a long day the bill is found by the number on the guest's receipt.
test("a person who may only void paid bills sees them, and finds one by its number", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await page.route("**/api/bills/settled", (route) =>
      route.fulfill({
        json: Array.from({ length: 12 }, (_, at) => ({
          bill_id: `01J00000000000000000000B${String(at + 1).padStart(2, "0")}`,
          order_id: `01J00000000000000000000A${String(at + 1).padStart(2, "0")}`,
          receipt_number: 1200 + at,
          total_due: { amount_minor: 86_900, currency_code: "VND" },
          settle_time: "2026-12-29T05:00:00Z",
          settle_clock: "12:00",
          copies: 0,
          voided: false,
        })),
      }),
    );
    await aSessionThatSays(page, true, () => ["billing.bill.void_settled"]);
    await page.reload();
    await navigateTo(page, "/today");
    const bills = page.locator('[data-step="chooseBill"]');
    await expect(bills).toHaveCount(12);
    await page.locator('[data-outcome="find-bill"]').fill("1207");
    await expect(bills).toHaveCount(1);
    await expect(bills).toContainText("Receipt #1207");
    await bills.click();
    await expect(page.locator('[data-step="askVoidPaidBill"]')).toBeVisible();
    await expect(page.locator('[data-step="reprintReceipt"]')).toHaveCount(0);
    await page.locator('[data-outcome="find-bill"]').fill("99");
    await expect(page.locator('[data-outcome="bill-not-found"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A cash bill voided after payment leaves the drawer of the till that voided it (ADR-0184): the
// count is the float alone and balances, and the close card says what the voids handed back.
test("a shift whose cash bill was voided closes balanced on its float and says so", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    await navigateTo(page, "/");
    await aSettledTable(page);

    await navigateTo(page, "/today");
    await page.locator('[data-step="chooseBill"]').click();
    await page.locator('[data-step="askVoidPaidBill"]').click();
    await page.locator("#void-paid-bill-approver-code").fill(edge.staffCode);
    await page.locator("#void-paid-bill-approver-pin").fill(edge.staffPin);
    await page.locator('[data-step="voidPaidBillReason"]').first().click();
    await expect(page.locator('[data-outcome="paid-bill-voided"]')).toBeVisible();

    await navigateTo(page, "/shift");
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("100000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();
    await page.locator('[data-step="closeShift"]').click();
    const closed = page.locator('[data-outcome="shift-closed"]');
    await expect(closed.locator(".text-ok")).toBeVisible();
    await expect(closed.locator('[data-outcome="shift-voided-after-payment"]')).toContainText(
      "Voided after payment: 1 bill, cash handed back",
    );
  } finally {
    await edge.stop();
  }
});

// A store's shift settings (ADR-0160 decision 2). The `shift-settings` store fills in a float of
// 500,000₫ and shows what the drawer should hold at the count; every other store fills in nothing
// and counts blind, as before the settings.
test("a store's float is filled in, the cashier changes it, and the count shows what the drawer should hold", async ({
  page,
}) => {
  const edge = await startEdge("shift-settings");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/shift");
    await expect(page.locator("#float")).toHaveValue("500000");

    // The drawer holds something else today, so the cashier types what is there.
    await page.locator("#float").fill("450000");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    await expect(page.locator('[data-outcome="shift-expected"]')).toHaveText(
      "The drawer should hold VND 450,000.",
    );

    // A salad paid in cash (97,900₫ with its tax) moves it, and the Shift screen reads it again
    // when it opens.
    await navigateTo(page, "/");
    await seatTable(page);
    await addByName(page, "salad");
    await sendThenTakePayment(page);
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await navigateTo(page, "/shift");
    await expect(page.locator('[data-outcome="shift-expected"]')).toHaveText(
      "The drawer should hold VND 547,900.",
    );

    // The variance is still the close's alone.
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("547900");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();
    await page.locator('[data-step="closeShift"]').click();
    const closed = page.locator('[data-outcome="shift-closed"]');
    await expect(closed.locator(".text-ok")).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// The till that opened a shift can hear its own `cash.shift.opened` after the edge's answer. The
// event carries no figures, so it must move the shift it already holds to open and keep what the
// answer said the drawer should hold, rather than replace it with a shift that says nothing. The
// live link holds the event, and every frame after it, until the answer is on screen.
test("a till that hears its own opened shift after the answer still shows what the drawer should hold", async ({
  page,
}) => {
  const edge = await startEdge("shift-settings");
  try {
    let link = null;
    let holding = false;
    let heard = false;
    const held = [];
    await page.routeWebSocket(
      (url) => url.pathname === "/ws",
      (socket) => {
        link = socket;
        socket.connectToServer().onMessage((message) => {
          const frame = JSON.parse(String(message));
          if (!heard && frame.event_type === "cash.shift.opened") {
            heard = true;
            holding = true;
          }
          if (holding) {
            held.push(message);
          } else {
            socket.send(message);
          }
        });
      },
    );
    await pair(page, edge);
    await signIn(page, edge);
    // The event reaches the till only on a link that is open when the shift opens.
    await expect(page.getByText("Store connected")).toBeVisible();
    await navigateTo(page, "/shift");
    await page.locator("#float").fill("450000");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    await expect(page.locator('[data-outcome="shift-expected"]')).toHaveText(
      "The drawer should hold VND 450,000.",
    );
    await expect.poll(() => heard).toBe(true);

    // The event lands after the answer. Hearing it reads the drawers again, so that read is the
    // moment the event has been applied.
    const applied = page.waitForRequest(
      (request) => request.method() === "GET" && new URL(request.url()).pathname === "/api/shifts",
    );
    holding = false;
    for (const message of held.splice(0)) {
      link.send(message);
    }
    await applied;
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    await expect(page.locator('[data-outcome="shift-expected"]')).toHaveText(
      "The drawer should hold VND 450,000.",
    );
  } finally {
    await edge.stop();
  }
});

test("a store that sets no float fills in nothing, and its count stays blind", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/shift");
    await expect(page.locator("#float")).toHaveValue("");
    await page.locator("#float").fill("100000");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    await pickShiftCard(page, "showCount");
    await expect(page.locator("#count")).toBeVisible();
    await expect(page.locator('[data-outcome="shift-expected"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// Once the bill is open the menu sells nothing, and says how to order more.
//
// A bill names the dishes it covers when it opens, so a dish rung onto the table afterwards was on no
// bill: the guest paid the old total and the dish left with the table, unpaid. The edge refuses it
// now (`BILL_ALREADY_OPEN`); the till does not offer it, and says what to do instead. Voiding the
// bill (the demo employee holds every permission, so approves their own void) gives the menu back.
test("once the bill is open the menu is locked, and voiding the bill gives it back", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    await page.getByRole("link", { name: "← Order" }).click();

    await expect(page.locator('[data-outcome="bill-open-locked"]')).toBeVisible();
    const items = page.locator('[data-step="onItem"]');
    await expect(items.first()).toBeVisible();
    for (const item of await items.all()) {
      await expect(item).toBeDisabled();
    }

    await sendThenTakePayment(page);
    await page.locator('[data-step="askVoidBill"]').click();
    await page.locator("#void-bill-approver-code").fill(edge.staffCode);
    await page.locator("#void-bill-approver-pin").fill(edge.staffPin);
    await page.locator('[data-step="voidBillReason"]').first().click();
    await expect(page.locator('[data-outcome="bill-voided"]')).toBeVisible();
    await page.getByRole("button", { name: "← Order" }).click();

    await expect(page.locator('[data-outcome="bill-open-locked"]')).toHaveCount(0);
    await addItem(page);
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(2);
  } finally {
    await edge.stop();
  }
});

// A pay screen whose bill is settled or voided on another till says so at once, with the way back
// (`docs/ui-ux.md` §3), rather than failing on the next tap against a bill that is closed. A till of
// its own does not see the notice for its own settle or void.
test("a pay screen says when another till paid or voided its bill, and offers the way back", async ({
  context,
}) => {
  const edge = await startEdge();
  try {
    const here = await context.newPage();
    await pair(here, edge);
    await signIn(here, edge);
    await seatTable(here);
    await addItem(here);
    await sendThenTakePayment(here);
    await expect(here.locator('[data-step="payCash"]')).toBeEnabled();
    const payUrl = here.url();
    const ended = here.locator('[data-outcome="bill-ended-elsewhere"]');

    // Voided on another till: the order is still on the table, so the way back is the order.
    const other = await context.newPage();
    await other.goto(payUrl);
    await untilStoreLoaded(other);
    await other.locator('[data-step="askVoidBill"]').click();
    await other.locator("#void-bill-approver-code").fill(edge.staffCode);
    await other.locator("#void-bill-approver-pin").fill(edge.staffPin);
    await other.locator('[data-step="voidBillReason"]').first().click();
    await expect(other.locator('[data-outcome="bill-voided"]')).toBeVisible();
    await expect(other.locator('[data-outcome="bill-ended-elsewhere"]')).toHaveCount(0);
    await expect(ended).toContainText("This bill was voided on another till");
    await here.locator('[data-step="leaveEndedBill"]').click();
    await expect(here.locator('[data-outcome="order-open"]')).toBeVisible();

    // Paid on another till: the table is done, so the way back is the floor.
    await sendThenTakePayment(here);
    await expect(here.locator('[data-step="payCash"]')).toBeEnabled();
    await other.goto(here.url());
    await other.locator('[data-step="payCash"]').click();
    await expect(other.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(other.locator('[data-outcome="bill-ended-elsewhere"]')).toHaveCount(0);
    await expect(ended).toContainText("This bill was paid on another till");
    await expect(here.locator('[data-step="payCash"]')).toHaveCount(0);
    await here.locator('[data-step="leaveEndedBill"]').click();
    await expect(here.locator('[data-outcome="floor"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A counter order on the kitchen board and the pass is called by the guest's number.
//
// Both screens labelled a counter ticket with the last four characters of the order's internal id
// ("Counter order …7K3Q"), which nobody at the counter can match to a guest holding a number. The
// number lives on the counter list, not on the live orders the boards are drawn from, so the boards
// read it from there for the counter orders they show. The first walk-in of a fresh demo day is
// number 1.
test("a counter order on the kitchen board and the pass is called by the guest's number", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await startWalkIn(page);
    await addItem(page);
    // The order screen's heading names the order the same way (UX Phase 1, ux-store #9).
    await expect(page.locator('[data-outcome="order-open"]')).toContainText("No. 1");
    await sendOrder(page);

    await navigateTo(page, "/kds");
    await expect(page.locator('[data-step="onBump"]').first()).toContainText("No. 1");
    await navigateTo(page, "/expo");
    await expect(page.getByText("No. 1", { exact: true })).toBeVisible();
    // The pass is on the kit's frame: its tickets in the one scrolling region, its title above it.
    await expect(page.locator("[data-screen] [data-scroll-region] [data-board]")).toBeVisible();
    await expect(page.locator("[data-screen] h1")).toBeVisible();
    await expect(page.locator("[data-screen] [data-scroll-region] h1")).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// The kitchen's density set follows the device class (ADR-0321 decision 4): a device published as a
// kitchen display draws the board at it, tickets 16px apart, and a tablet that opens the same board
// keeps its own spacing, 12px; on the pass a dish is 28px on the kitchen display and 16px on the
// tablet. The class is the one `GET /api/session` names, so the kitchen display is that answer with
// `device_class` set; the tablet names none and is read from its width.
test("the kitchen's density set is drawn on a kitchen display and not on a tablet", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.setViewportSize({ width: 820, height: 1180 });
    await pair(page, edge);
    await signIn(page, edge);
    await startWalkIn(page);
    await addItem(page);
    await sendOrder(page);

    await navigateTo(page, "/kds");
    await expect(page.locator("html")).toHaveAttribute("data-device-class", "tablet");
    const board = page.locator("[data-board]");
    await expect(page.locator('[data-step="onBump"]').first()).toBeVisible();
    await expect(board).toHaveCSS("row-gap", "12px");
    await navigateTo(page, "/expo");
    const dish = page.locator('[data-board] li > span').first();
    await expect(dish).toHaveCSS("font-size", "16px");

    await page.route("**/api/session", async (route) => {
      const response = await fetchWhole(route);
      const body = await response.json();
      await route.fulfill({ response, json: { ...body, device_class: "DEVICE_CLASS_KITCHEN_DISPLAY" } });
    });
    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("data-device-class", "kitchen_display");
    await expect(dish).toHaveCSS("font-size", "28px");
    await expect(board).toHaveCSS("row-gap", "16px");
    await navigateTo(page, "/kds");
    await expect(page.locator('[data-step="onBump"]').first()).toBeVisible();
    await expect(board).toHaveCSS("row-gap", "16px");
  } finally {
    await edge.stop();
  }
});

// A counter order is paid before it is cooked, so by the time the kitchen has it the order has left
// the open list, and the board called it "…AQ08" while the counter said "No. 8" (ux-store #10). The
// board finds its number on today's settled bills. Here the open list is answered empty and the
// order's own number is moved onto the settled list, which is where a paid order's number lives.
test("a paid counter order on the kitchen board is still called by the guest's number", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await startWalkIn(page);
    await addItem(page);
    await sendOrder(page);
    let open = [];
    await page.route(/\/api\/orders\/open$/, async (route) => {
      open = await (await route.fetch()).json();
      await route.fulfill({ json: [] });
    });
    await page.route(/\/api\/bills\/settled$/, async (route) => {
      await route.fulfill({
        json: open.map((order) => ({ order_id: order.order_id, queue_number: order.queue_number })),
      });
    });

    await navigateTo(page, "/kds");
    await expect(page.locator('[data-step="onBump"]').first()).toContainText("No. 1");
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// A delivery order is badged with its vendor on the counter and the kitchen board (ADR-0248
// decision 5). The edge names the vendor on its reads; minimal-edge takes no delivery order, so the
// reads are answered with the vendor's name added to the counter order the test opened.
test("a delivery order shows its vendor on the counter list and the kitchen board", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await startWalkIn(page);
    await addItem(page);
    await sendOrder(page);
    await page.route(/\/api\/orders\/(open|live|kitchen)$/, async (route) => {
      const answer = await route.fetch();
      const orders = (await answer.json()).map((order) => ({ ...order, vendor_name: "Sandbox delivery" }));
      await route.fulfill({ response: answer, json: orders });
    });

    await navigateTo(page, "/counter");
    await expect(page.locator('[data-step="charge"]').first()).toContainText("Delivery: Sandbox delivery");
    await navigateTo(page, "/kds");
    await expect(page.locator('[data-step="onBump"]').first()).toContainText("Delivery: Sandbox delivery");
    // The board keeps polling through the route: wait for any fetch in flight before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// A guest note reaches the kitchen board, and the next dish does not inherit it (ADR-0157).
//
// The note is typed before the tap and rides with that one add. The board reads it from the frame the
// add fanned out, and again from the live orders when it reloads, which is the path a board switched
// on mid-service takes. The second dish is added with the field empty, so a note that stuck to the
// screen instead of the line would show twice.
test("a note typed at the till is on the kitchen board, under that dish only", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await page.locator('[data-step="openNote"]').click();
    await page.locator("#line-note").fill("No ice, please");
    await addByName(page, "iced tea");
    await expect(page.locator('[data-outcome="line-note"]')).toHaveCount(1);
    // The note went with that dish: its field closes, and the button no longer carries it.
    await expect(page.locator("#line-note")).toHaveCount(0);
    await expect(page.locator('[data-step="openNote"]')).toHaveText("Note for the next item");
    await addItem(page);
    await expect(page.locator('[data-outcome="line-note"]')).toHaveCount(1);
    await sendOrder(page);

    await navigateTo(page, "/kds");
    await expect(page.locator('[data-outcome="ticket-note"]')).toHaveCount(1);
    await expect(page.locator('[data-outcome="ticket-note"]')).toContainText("No ice, please");
    // The pass checks the plate against the same note.
    await navigateTo(page, "/expo");
    await expect(page.locator('[data-outcome="ticket-note"]')).toHaveText("! No ice, please");
  } finally {
    await edge.stop();
  }
});

// The store server is slow, and the server's hands are not: a second tap on Add sells one dish, a dish
// tapped while the first is on its way carries no note, and a note typed meanwhile is not wiped.
test("a slow store server adds a dish once, and a note stays with its own dish", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    const adds = [];
    let answer = () => {};
    const slow = new Promise((resolve) => {
      answer = resolve;
    });
    await page.route("**/api/tables/*/lines", async (route) => {
      if (route.request().method() !== "POST") return route.fallback();
      adds.push(route.request().postDataJSON());
      await slow;
      return route.continue();
    });

    await page.locator('[data-step="openNote"]').click();
    await page.locator("#line-note").fill("No peanuts");
    await page.locator("#menu-search").fill("margherita");
    await page.locator('[data-step="onItem"]').click();
    await page.locator('[data-step="chooseModifier"]').first().click();
    await page.locator('[data-step="confirmItem"]').dblclick({ noWaitAfter: true });
    await expect(page.locator('[data-step="confirmItem"]')).toHaveCount(0);
    await addByName(page, "iced tea");
    await page.locator('[data-step="openNote"]').click();
    await page.locator("#line-note").fill("Extra hot");
    await expect.poll(() => adds.length).toBe(2);
    answer();
    await expect(page.locator('[data-outcome="writes-pending"]')).toHaveCount(0);
    expect(adds.map((add) => add.note)).toEqual(["No peanuts", undefined]);
    await expect(page.locator("#line-note")).toHaveValue("Extra hot");
  } finally {
    await edge.stop();
  }
});

// A dish the edge refuses gives its note back, and the sheet opens again with what was chosen.
test("a refused dish opens its choices again and keeps its note", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await page.route("**/api/tables/*/lines", (route) =>
      route.request().method() === "POST"
        ? route.fulfill({ status: 409, headers: { "pos-error-reason": "ITEM_NOT_AVAILABLE" }, body: "sold out" })
        : route.fallback(),
    );
    await page.locator('[data-step="openNote"]').click();
    await page.locator("#line-note").fill("No peanuts");
    await page.locator("#menu-search").fill("margherita");
    await page.locator('[data-step="onItem"]').click();
    await page.locator('[data-step="chooseModifier"]').first().click();
    await page.locator('[data-step="confirmItem"]').click();
    const sheet = page.locator('[data-sheet="sheet"]');
    await expect(sheet.getByRole("alert")).toBeVisible();
    await expect(sheet.locator('[data-step="chooseModifier"]').first()).toHaveAttribute("aria-pressed", "true");
    await sheet.getByRole("button", { name: "Cancel" }).click();
    await expect(page.locator('[data-step="openNote"]')).toContainText("No peanuts");
  } finally {
    await edge.stop();
  }
});

// The pass counts plates: two of a dish on one line reads as two, as on the kitchen board.
test("the pass says how many of a dish", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await addItem(page);
    await sendOrder(page);
    await navigateTo(page, "/expo");
    await expect(page.locator("[data-board] li > span").first()).toContainText("2×");
  } finally {
    await edge.stop();
  }
});

// A counter order paid before the kitchen made it stays on the board, note and all, until a station
// bumps it (ADR-0161).
//
// A counter takes the money first and cooks after. The board used to drop an order the moment its
// bill settled, so the ticket and the guest's allergy note vanished while the food was still to
// make. This walks the counter's own order of work: ring the dish with a note, send it, charge it,
// and only then look at the board, once live and once after a reload, the path a board switched on
// mid-service takes. The bump is what takes it off.
test("a counter order paid before the kitchen made it stays on the board until it is bumped", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await startWalkIn(page);
    await page.locator('[data-step="openNote"]').click();
    await page.locator("#line-note").fill("No peanuts");
    await addItem(page);
    await sendOrder(page);
    await page.locator('a[href="/counter"]').first().click();
    await page.waitForURL((url) => url.pathname === "/counter");
    await page.locator('[data-step="charge"]').first().click();
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();

    await navigateTo(page, "/kds");
    await expect(page.locator('[data-outcome="ticket-note"]')).toContainText("No peanuts");
    await page.reload();
    await expect(page.locator('[data-outcome="ticket-note"]')).toContainText("No peanuts");

    await page.locator('[data-step="onBump"]').first().click();
    await expect(page.locator('[data-step="onBump"]')).toHaveCount(0);
    await page.reload();
    await expect(page.locator('[data-outcome="ticket-note"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// A counter tip on a bill that is not a round number still settles.
//
// The table pay screen's float-division tip was fixed (the test above it here says how it failed);
// the counter's copy of the same line was not, and survived one file over. The iced tea's 43,450₫ is
// the bill it fails on: five percent is 2,172.5, which the edge refuses as a money amount — so this
// walks the whole tipped charge and asks only that it ends settled.
test("a counter tip on a bill that is not a round number still settles", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await startWalkIn(page);
    await page.locator("#menu-search").fill("tea");
    await expect(page.locator('[data-step="onItem"]')).toHaveCount(1);
    await page.locator('[data-step="onItem"]').click();
    await expect(page.locator('[data-outcome="line-added"]').first()).toBeVisible();
    await sendOrder(page);
    await page.locator('a[href="/counter"]').first().click();
    await page.waitForURL((url) => url.pathname === "/counter");

    await page.locator('[data-step="charge"]').first().click();
    await expect(page.getByText("VND 43,450", { exact: true }).first()).toBeVisible();
    await page.locator('[data-step="setTip"]').first().click();
    await page.locator('[data-step="payExact"]').click();

    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// The counter's list is a store's home where it has no tables, and an order from a kiosk, a delivery
// app or another till used to appear on it only once the cashier left the screen and came back. The
// other till here is a second tab. The read is the live link's event, not the 15-second one: the wait
// below is shorter than that. A card already listed stays the same element, and a read that fails
// keeps the list, which it used to empty under "No orders waiting".
test("an order opened on another till reaches the open counter list, and a failed read keeps it", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aWalkInToCharge(page);
    const cards = page.locator('[data-step="charge"]');
    await expect(cards).toHaveCount(1);
    await cards.first().evaluate((card) => {
      card.dataset.seen = "yes";
    });

    const other = await page.context().newPage();
    await other.goto(`${edge.baseURL}/counter`);
    await aWalkInToCharge(other);
    await expect(cards).toHaveCount(2, { timeout: 8_000 });
    await expect(page.locator('[data-step="charge"][data-seen="yes"]')).toHaveCount(1);

    await page.route("**/api/orders/open", (route) => route.fulfill({ status: 500, body: "" }));
    await aWalkInToCharge(other);
    await expect(page.locator('[data-outcome="read-failed"]')).toBeVisible();
    await expect(cards).toHaveCount(2);
    await other.close();
  } finally {
    await edge.stop();
  }
});

// The counter's Exact behaves as the table's (ADR-0336 decision 2). It waits until the order's bill
// is open on the edge, since before that there is nothing to settle and a tap would be lost; with a
// tip chosen it reads the sale plus the tip and takes exactly that, the tip as its own figure, in its
// one tap; and a second tap sends nothing, because the key waits for the settle's answer too. The
// tender-keys store's salad is 97,900₫ and its first tip key ten percent, 9,790₫.
test("the counter's Exact waits for the bill, takes the sale plus the tip in one tap, and a second tap sends nothing", async ({
  page,
}) => {
  const edge = await startEdge("tender-keys");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aWalkInToCharge(page);
    const opening = await holdPost(page, "**/api/orders/*/bill");
    await page.locator('[data-step="charge"]').first().click();
    const exact = page.locator('[data-step="payExact"]');
    await opening.sent;
    await expect(exact).toBeDisabled();
    opening.release();
    await expect(exact).toBeEnabled();

    await page.locator('[data-step="setTip"]').first().click();
    await expect(exact.locator("[data-tender-label]")).toHaveText("Exact");
    await expect(exact.locator("[data-tender-amount]")).toHaveText("VND 107,690");
    const bodies = [];
    page.on("request", (request) => {
      if (request.method() === "POST" && /\/api\/bills\/[^/]+\/settle$/.test(request.url())) {
        bodies.push(request.postDataJSON());
      }
    });
    const settle = await holdPost(page, "**/api/bills/*/settle");
    await exact.dblclick();
    await settle.sent;
    settle.release();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.locator('[data-outcome="change-due"]')).toHaveCount(0);
    expect(bodies).toHaveLength(1);
    const [payment] = bodies[0].payments;
    expect(payment.method).toBe("PAYMENT_METHOD_CASH");
    expect(payment.tendered.amount_minor).toBe(107_690);
    expect(payment.applied_to_bill.amount_minor).toBe(97_900);
    expect(payment.tip.amount_minor).toBe(9_790);
  } finally {
    await edge.stop();
  }
});

// The pad stays mounted between orders, so a tip chosen for one guest used to be charged on the next
// order opened from the list. Back waits too: an answer that landed after it showed the next order as paid.
test("a counter tip is not carried to the next order, and Back waits for a settle that is out", async ({ page }) => {
  const edge = await startEdge("tender-keys");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aWalkInToCharge(page);
    await aWalkInToCharge(page);
    const bodies = [];
    page.on("request", (request) => {
      if (request.method() === "POST" && /\/api\/bills\/[^/]+\/settle$/.test(request.url())) {
        bodies.push(request.postDataJSON());
      }
    });
    const exact = page.locator('[data-step="payExact"]');
    await page.locator('[data-step="charge"]').first().click();
    await expect(exact).toBeEnabled();
    await page.locator('[data-step="setTip"]').first().click();
    await expect(exact.locator("[data-tender-amount]")).toHaveText("VND 107,690");
    const settle = await holdPost(page, "**/api/bills/*/settle");
    await exact.click();
    await settle.sent;
    const back = page.locator('[data-outcome="counter"]').getByRole("button").first();
    await expect(back).toBeDisabled();
    settle.release();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();

    await page.getByRole("button", { name: "Next order" }).click();
    await page.locator('[data-step="charge"]').first().click();
    await expect(exact).toBeEnabled();
    await expect(exact.locator("[data-tender-amount]")).toHaveText("VND 97,900");
    await exact.click();
    await expect.poll(() => bodies.length).toBe(2);
    expect(bodies.map((body) => body.payments[0].tip.amount_minor)).toEqual([9_790, 0]);
  } finally {
    await edge.stop();
  }
});

// The counter's Take cash waits for the settle already out, as its Exact does: a double tap used to
// send a second settle behind the first, which the edge refused against a bill already paid.
test("the counter's Take cash sends one settle for a double tap, and says it is working", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aWalkInToCharge(page);
    await page.locator('[data-step="charge"]').first().click();
    const take = page.locator('[data-step="payCash"]');
    await expect(page.locator('[data-step="payExact"]')).toBeEnabled();
    let settles = 0;
    page.on("request", (request) => {
      if (request.method() === "POST" && /\/api\/bills\/[^/]+\/settle$/.test(request.url())) {
        settles += 1;
      }
    });
    const settle = await holdPost(page, "**/api/bills/*/settle");
    await take.dblclick();
    await settle.sent;
    await expect(take).toHaveAttribute("aria-busy", "true");
    await expect(page.locator('[data-step="payCard"]')).toBeDisabled();
    settle.release();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    expect(settles).toBe(1);
  } finally {
    await edge.stop();
  }
});

// A counter settle whose answer is lost is the table's money act (ADR-0204): the till said "The store
// did not respond." over a payment the edge had taken, and gave every tender back to be tapped again.
// It asks again under the same key, which the edge takes once (ADR-0354).
test("a counter settle whose answer is lost is taken once, and shows its receipt and change", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aWalkInToCharge(page);
    const keys = [];
    await page.route("**/api/bills/*/settle", async (route) => {
      keys.push(route.request().headers()["idempotency-key"]);
      const response = await route.fetch();
      await (keys.length === 1 ? route.abort("connectionreset") : route.fulfill({ response }));
    });
    await page.locator('[data-step="charge"]').first().click();
    await page.locator('[data-step="typeTender"]').click();
    for (const digit of "200000") {
      await page.locator('[data-step="tenderKeypad"]').getByRole("button", { name: digit, exact: true }).click();
    }
    await page.locator('[data-step="payCash"]').click();
    await expect(page.locator('[data-outcome="settle-pending"]')).toBeVisible();
    await expect(page.locator('[data-step="payCard"]')).toHaveCount(0);
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.getByText(/Receipt #\d+/)).toBeVisible();
    await expect(page.locator('[data-outcome="change-due"]')).toHaveText("VND 102,100");
    expect(keys).toHaveLength(2);
    expect(keys[1]).toBe(keys[0]);
  } finally {
    await edge.stop();
  }
});

// The open list can be older than its order, as after a dish added on another till: the pad charges the
// bill's own figure, where it charged the list's and the edge refused it.
test("the counter charges what the bill says, not what the list said when it was read", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await page.route("**/api/orders/open", async (route) => {
      const response = await fetchWhole(route);
      const orders = await response.json();
      await route.fulfill({ response, json: orders.map((order) => ({ ...order, total_due: { ...order.total_due, amount_minor: 1_000 } })) });
    });
    await aWalkInToCharge(page);
    await page.locator('[data-step="charge"]').first().click();
    const sent = page.waitForRequest((request) => /\/api\/bills\/[^/]+\/settle$/.test(request.url()));
    await page.locator('[data-step="payExact"]').click();
    expect((await sent).postDataJSON().payments[0].applied_to_bill.amount_minor).toBeGreaterThan(1_000);
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A company that buys at the counter asks for a tax invoice there too (ADR-0107): the pad had no
// fields for one. The buyer goes with its own order's settle and is gone from the next. Fake company.
test("a company buyer's details go with the counter's settle, and not with the next order's", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aWalkInToCharge(page);
    await aWalkInToCharge(page);
    const bodies = [];
    page.on("request", (request) => {
      if (request.method() === "POST" && /\/api\/bills\/[^/]+\/settle$/.test(request.url())) {
        bodies.push(request.postDataJSON());
      }
    });
    const exact = page.locator('[data-step="payExact"]');
    await page.locator('[data-step="charge"]').first().click();
    await page.getByText("Company invoice").click();
    await page.getByLabel("Company name").fill(" Example Trading Co ");
    await page.getByLabel("Tax registration number").fill("0100000000");
    await exact.click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await page.getByRole("button", { name: "Next order" }).click();
    await page.locator('[data-step="charge"]').first().click();
    await exact.click();
    await expect.poll(() => bodies.length).toBe(2);
    expect(bodies[0].buyer).toEqual({ name: "Example Trading Co", tax_code: "0100000000" });
    expect(bodies[1].buyer).toBeUndefined();
  } finally {
    await edge.stop();
  }
});

// A store that takes payment only against a printed check (ADR-0218) refuses it at the counter too, and
// the counter had no way to print one. The till says so before it sends, then prints and is paid. The
// example does not ask for a check, so the store's setting is turned on in the till's read of it.
test("a store that asks for a printed check gets it at the counter, before the payment", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.route(/\/api\/menu(\?|$)/, async (route) => {
      const response = await fetchWhole(route);
      await route.fulfill({ response, json: { ...(await response.json()), check_before_payment: true } });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await aWalkInToCharge(page);
    let settles = 0;
    page.on("request", (request) => {
      if (request.method() === "POST" && /\/api\/bills\/[^/]+\/settle$/.test(request.url())) {
        settles += 1;
      }
    });
    await page.locator('[data-step="charge"]').first().click();
    const exact = page.locator('[data-step="payExact"]');
    await exact.click();
    await expect(page.locator('[data-outcome="money-refused"]')).toBeVisible();
    expect(settles).toBe(0);
    await page.locator('[data-step="dismissRefusal"]').click();
    await page.locator('[data-outcome="bill-pre-bill"]').click();
    await expect(page.locator('[data-outcome="check-printed"]')).toContainText("copy 1");
    await exact.click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    expect(settles).toBe(1);
  } finally {
    await edge.stop();
  }
});

// The counter's paid panel shows the e-invoice the settle issued, as the table's does (ADR-0242
// decision 1; found in the phase-10 demo). The demo store issues none, so the edge's answer is given
// an invoice here: a fake number and lookup code.
test("the counter's paid panel shows the e-invoice number and lookup code", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.route("**/api/bills/*/settle", async (route) => {
      const response = await fetchWhole(route);
      const bill = await response.json();
      await route.fulfill({ response, json: { ...bill, invoice_number: "1C26MAA/00000042", invoice_lookup_code: "FAKECODE01" } });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await aWalkInToCharge(page);
    await page.locator('[data-step="charge"]').first().click();
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.locator('[data-outcome="einvoice"]')).toContainText("1C26MAA/00000042");
    await expect(page.locator('[data-outcome="einvoice"]')).toContainText("FAKECODE01");
  } finally {
    await edge.stop();
  }
});

// The counter's pay pad offers the store's own tip keys, in its order, and no tip row where the store
// hides every key (ADR-0160 decision 2), as the table pay screen does.
//
// It offered five, ten and fifteen percent at every store after the table pay screen took the
// store's keys. `POS_DEMO_PROFILE=tender-keys` publishes keys of ten, nothing and twenty percent, so a
// walk-in's salad, 97,900₫, offers 9,790₫ and 19,580₫ and settles in cash with the first. Then the
// edge says the store hides every key: the next walk-in's pad draws no tip row, and the cash tender
// still takes the money.
test("the counter's pay pad offers the store's own tip keys, and no tip row where it hides them all", async ({
  page,
}) => {
  const edge = await startEdge("tender-keys");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aWalkInToCharge(page);
    await page.locator('[data-step="charge"]').first().click();
    await expect(page.getByText("VND 97,900", { exact: true }).first()).toBeVisible();
    await expect(page.getByRole("heading", { name: "Tip", exact: true })).toBeVisible();
    // Each key is the kit's `TenderKey`, as on the table pay screen: the store's percentage is its
    // label and the amount it adds its second line.
    await expect(page.locator('[data-step="setTip"] [data-tender-amount]')).toHaveText(["VND 9,790", "VND 19,580"]);
    await expect(page.locator('[data-step="setTip"] [data-tender-label]')).toHaveText(["10%", "20%"]);
    await page.locator('[data-step="setTip"]').first().click();
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();

    let hidden = 0;
    await page.route("**/api/menu*", async (route) => {
      const response = await fetchWhole(route);
      const book = await response.json();
      book.tip_percents = [];
      hidden += 1;
      await route.fulfill({ response, json: book });
    });
    await page.goto(`${edge.baseURL}/counter`);
    await aWalkInToCharge(page);
    await page.locator('[data-step="charge"]').first().click();
    await expect(page.getByText("VND 97,900", { exact: true }).first()).toBeVisible();
    await expect(page.locator('[data-step="payExact"]')).toBeVisible();
    await expect(page.locator('[data-step="setTip"]')).toHaveCount(0);
    await expect(page.getByRole("heading", { name: "Tip", exact: true })).toHaveCount(0);
    expect(hidden, "the price book the till read hid every key").toBeGreaterThan(0);
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A store that sets no tip keys, and an edge too old to send them, offer the counter's guest what it
// always offered: five, ten and fifteen percent, 4,895₫, 9,790₫ and 14,685₫ of the salad's 97,900₫.
// The second half is the price book read with `tip_percents` taken out, which is an older edge's
// answer, and the same order's pad is opened again.
test("a store that sets no tip keys, and an edge too old to send them, offer today's keys at the counter", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aWalkInToCharge(page);
    const today = ["VND 4,895", "VND 9,790", "VND 14,685"];
    await page.locator('[data-step="charge"]').first().click();
    await expect(page.getByText("VND 97,900", { exact: true }).first()).toBeVisible();
    await expect(page.locator('[data-step="setTip"] [data-tender-amount]')).toHaveText(today);

    let older = 0;
    await page.route("**/api/menu*", async (route) => {
      const response = await fetchWhole(route);
      const book = await response.json();
      delete book.tip_percents;
      older += 1;
      await route.fulfill({ response, json: book });
    });
    await page.goto(`${edge.baseURL}/counter`);
    await page.locator('[data-step="charge"]').first().click();
    await expect(page.getByText("VND 97,900", { exact: true }).first()).toBeVisible();
    await expect(page.locator('[data-step="setTip"] [data-tender-amount]')).toHaveText(today);
    expect(older, "the price book the till read came from the older edge").toBeGreaterThan(0);
  } finally {
    await edge.stop();
  }
});

/** Adds the garden salad to the walk-in on screen, after seeing the counter offer it at `price`. */
async function sellTheSalad(page, price) {
  await page.locator("#menu-search").fill("salad");
  await expect(page.locator('[data-step="onItem"]')).toHaveCount(1);
  await expect(page.locator('[data-step="onItem"]')).toContainText(price);
  await page.locator('[data-step="onItem"]').click();
  await expectLineAdded(page);
}

// A walk-in is opened on the edge by its first item (UX-16). New order used to open it at the tap,
// and a guest who left before ordering left an order behind that had a queue number, nothing on it,
// and no way to be listed or closed. Leaving before the first item now leaves nothing.
test("a new counter order is opened by its first item, and leaving before then leaves nothing", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    let opened = 0;
    page.on("request", (request) => {
      if (request.method() === "POST" && new URL(request.url()).pathname === "/api/orders") {
        opened += 1;
      }
    });

    await startWalkIn(page);
    await expect(page).toHaveURL(/\/order\/new$/);
    await page.locator('a[href="/counter"]').first().click();
    await expect(page.locator('[data-step="newOrder"]')).toBeVisible();
    expect(opened).toBe(0);

    await startWalkIn(page);
    await addItem(page);
    await expect(page).toHaveURL(/\/order\/[0-9A-Z]{26}$/);
    await expect.poll(() => opened).toBe(1);
    // A different dish: the same one again would raise the first line (ADR-0321 decision 6).
    await addByName(page, "iced");
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(2);
    await expect.poll(() => opened).toBe(1);
    await sendOrder(page);
    await page.locator('a[href="/counter"]').first().click();
    await expect(page.locator('[data-step="charge"]')).toHaveCount(1);
  } finally {
    await edge.stop();
  }
});

// ADR-0321 decision 1: a terminal's bill pane keeps its own total on screen. The lines and the
// breakdown scroll; three lines used to push the total off a 1366x768 screen.
test("the order's total stays on a terminal's screen however long the bill", async ({ page }) => {
  await page.setViewportSize({ width: 1366, height: 768 });
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    const total = page.locator('[data-outcome="check-total"]');
    for (const dish of ["garden", "iced", "bottled"]) {
      await addByName(page, dish);
    }
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(3);
    await expect(total).not.toContainText("—");
    await expect(total).toBeInViewport({ ratio: 1 });
    await expect(page.locator('[data-step="takePayment"]')).toBeInViewport({ ratio: 1 });
  } finally {
    await edge.stop();
  }
});

const ORDER_SENTENCES = JSON.parse(readFileSync(new URL("../src/i18n/en.json", import.meta.url), "utf8"));

/** Counts the opens of a counter order that reach `/api/orders`, answering each with `answer`. */
async function routeOpens(page, answer) {
  const opens = { count: 0 };
  await page.route("**/api/orders", async (route) => {
    if (route.request().method() !== "POST") {
      await route.continue();
      return;
    }
    opens.count += 1;
    await answer(route, opens.count);
  });
  return opens;
}

// A draft's first open that the edge refuses opened nothing, so the next tap opens it (ADR-0204).
// The refusal is substituted: the demo store sells without a shift, so the real edge would not.
test("a draft walk-in whose first open is refused opens on the next tap", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    const opens = await routeOpens(page, async (route, count) => {
      if (count === 1) {
        const reason = "OPEN_SHIFT_REQUIRED";
        await route.fulfill({ status: 409, headers: { "pos-error-reason": reason }, body: reason });
        return;
      }
      await route.continue();
    });
    await startWalkIn(page);
    await page.locator('[data-step="onItem"]').first().click();
    await expect(page.getByRole("alert").first()).toContainText(ORDER_SENTENCES["error.open_shift_required"]);
    await expect(page).toHaveURL(/\/order\/new$/);
    await addItem(page);
    await expect(page).toHaveURL(/\/order\/[0-9A-Z]{26}$/);
    expect(opens.count).toBe(2);
  } finally {
    await edge.stop();
  }
});

// A draft's first open with no answer may have opened an order the till cannot tell from another
// till's, so the draft opens nothing more: every tap says the order is not confirmed, and the
// operator starts again from the counter (ADR-0204 decision 5). Never two orders from one draft.
test("a draft walk-in whose first open goes unanswered is not confirmed and opens no second order", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    const opens = await routeOpens(page, async (route) => {
      await route.fetch();
      await route.abort("connectionreset");
    });
    await startWalkIn(page);
    const unconfirmed = ORDER_SENTENCES["order.draft_unconfirmed"];
    await page.locator('[data-step="onItem"]').first().click();
    await expect(page.getByRole("alert").first()).toContainText(unconfirmed);
    await page.locator('[data-step="onItem"]').first().click();
    await expect(page.getByRole("alert").first()).toContainText(unconfirmed);
    await expect(page).toHaveURL(/\/order\/new$/);
    expect(opens.count).toBe(1);

    await page.unroute("**/api/orders");
    await page.locator('a[href="/counter"]').first().click();
    await startWalkIn(page);
    await addItem(page);
    await expect(page).toHaveURL(/\/order\/[0-9A-Z]{26}$/);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// A counter bill takes money off and is voided as a table's is (UX-10), with the same panels: the
// counter's pay pad offered neither, so a walk-in that needed either went to a manager elsewhere.
test("a counter bill takes a discount and is voided like a table's", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aWalkInToCharge(page);
    await page.locator('[data-step="charge"]').first().click();
    const total = page.locator("p.text-2xl.tabular-nums").first();
    await expect(total).toHaveText(/\d/);
    const before = Number((await total.textContent()).replace(/[^0-9]/g, ""));

    const manager = async (panel) => {
      const code = page.locator(`#${panel}-approver-code`);
      if ((await code.count()) > 0) {
        await code.fill(edge.staffCode);
        await page.locator(`#${panel}-approver-pin`).fill(edge.staffPin);
      }
    };
    await page.locator('[data-outcome="counter-discount"]').click();
    await page.locator("#discount-amount").fill("10000");
    await manager("discount");
    await page.locator('[data-step="discountReason"]').first().click();
    await expect(page.locator("#discount-amount")).toHaveCount(0);
    const after = Number((await total.textContent()).replace(/[^0-9]/g, ""));
    expect(after).toBeLessThan(before);

    await page.locator('[data-outcome="counter-void"]').click();
    await manager("void-bill");
    await page.locator('[data-step="voidBillReason"]').first().click();
    await expect(page.locator('[data-outcome="bill-voided"]')).toBeVisible();
    // The order is still there to charge again, on a new bill.
    await page.locator('[data-step="charge"]').first().click();
    await page.locator('[data-step="payCard"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A store whose walk-ins are eaten in sells them from the dining room's book (ADR-0160 decision 2).
//
// `POS_DEMO_PROFILE=walk-in-dine-in` prices the garden salad at 89,000₫ in the dining room and
// 79,000₫ to take away, and sets `counter.walk_in_channel` to dine-in. New order opens the walk-in at
// once, as on every store, and the counter offers the salad at the dining room's price: the book of
// the channel the edge opened it on, which charges 97,900₫ with its tax.
test("a store whose walk-ins are eaten in sells them from the dining room's book", async ({
  page,
}) => {
  const edge = await startEdge("walk-in-dine-in");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await startWalkIn(page);
    await expect(page.locator('[data-outcome="walk-in-channel"]')).toHaveCount(0);
    await sellTheSalad(page, "VND 89,000");
    await expect(page.locator('[data-outcome="check-total"]')).toContainText("VND 97,900");
  } finally {
    await edge.stop();
  }
});

// A store that sets no walk-in channel, and an edge too old to send one, sell a walk-in from the
// takeaway book, as the counter always has.
//
// `POS_DEMO_PROFILE=walk-in-takeaway` prices the salad at 79,000₫ to take away and publishes no
// `counter` node, so the edge opens a walk-in for takeaway and charges 86,900₫ for it. Then the price
// book is read with `walk_in_channel` taken out, which is an older edge's answer, and the counter
// still offers the takeaway book's price.
test("a store that sets no walk-in channel, and an edge too old to send one, sell from the takeaway book", async ({
  page,
}) => {
  const edge = await startEdge("walk-in-takeaway");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await startWalkIn(page);
    await expect(page.locator('[data-outcome="walk-in-channel"]')).toHaveCount(0);
    await sellTheSalad(page, "VND 79,000");
    await expect(page.locator('[data-outcome="check-total"]')).toContainText("VND 86,900");

    let older = 0;
    await page.route("**/api/menu*", async (route) => {
      const response = await fetchWhole(route);
      const book = await response.json();
      delete book.walk_in_channel;
      older += 1;
      await route.fulfill({ response, json: book });
    });
    await page.goto(`${edge.baseURL}/counter`);
    await startWalkIn(page);
    await sellTheSalad(page, "VND 79,000");
    await expect(page.locator('[data-outcome="check-total"]')).toContainText("VND 86,900");
    expect(older, "the price book the till read came from the older edge").toBeGreaterThan(0);
  } finally {
    await edge.stop();
  }
});

// A store that asks each walk-in guest opens the order on their answer (ADR-0160 decision 2).
//
// `POS_DEMO_PROFILE=walk-in-ask` prices the salad at 89,000₫ in the dining room and 79,000₫ to take
// away, and sets `counter.walk_in_channel` to ask. New order offers two large answers instead of
// opening the order. Eat in opens it on the dining room's channel: the header says so, the counter
// offers the dining room's price and the edge charges 97,900₫. It still says so after a reload, which
// the till learns from the live orders. Take away opens the next one on takeaway, at 79,000₫ and
// 86,900₫, with the next queue number.
//
// Then the price book is read with `walk_in_channel` taken out, which is an older edge's answer: New
// order opens the order at one tap, as it always did, with no answer on the header, from the
// takeaway book, and the edge opens it for takeaway because the till named no channel.
test("a store that asks each walk-in guest opens the order eaten in or taken away, as they answer", async ({
  page,
}) => {
  const edge = await startEdge("walk-in-ask");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    const answer = page.locator('[data-outcome="walk-in-channel"]');
    const opensOn = async (step, label, price, total) => {
      await navigateTo(page, "/counter");
      // Collapsed, rather than absent, once the till has read that the store asks.
      await expect(page.locator('[data-step="newOrder"]')).toHaveAttribute("aria-expanded", "false");
      await page.locator('[data-step="newOrder"]').click();
      await expect(page.locator('[data-step="eatIn"]')).toBeVisible();
      await expect(page.locator('[data-step="takeAway"]')).toBeVisible();
      await page.locator(`[data-step="${step}"]`).click();
      await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
      await expect(answer).toHaveText(label);
      await sellTheSalad(page, price);
      await expect(page.locator('[data-outcome="check-total"]')).toContainText(total);
    };

    await opensOn("eatIn", "Eat in", "VND 89,000", "VND 97,900");
    await page.reload();
    await untilStoreLoaded(page);
    await expect(answer).toHaveText("Eat in");
    await page.locator("#menu-search").fill("salad");
    await expect(page.locator('[data-step="onItem"]')).toContainText("VND 89,000");
    await page.locator("#menu-search").fill("");

    await opensOn("takeAway", "Take away", "VND 79,000", "VND 86,900");
    await navigateTo(page, "/counter");
    await expect(page.locator('[data-step="charge"]')).toHaveCount(2);
    // The list names each order by what the guest answered, then its number (UX Phase 4).
    await expect(page.getByText("Take away · No. 2", { exact: true })).toBeVisible();

    let older = 0;
    await page.route("**/api/menu*", async (route) => {
      const response = await fetchWhole(route);
      const book = await response.json();
      delete book.walk_in_channel;
      older += 1;
      await route.fulfill({ response, json: book });
    });
    await page.goto(`${edge.baseURL}/counter`);
    await startWalkIn(page);
    await expect(answer).toHaveCount(0);
    await sellTheSalad(page, "VND 79,000");
    await expect(page.locator('[data-outcome="check-total"]')).toContainText("VND 86,900");
    expect(older, "the price book the till read came from the older edge").toBeGreaterThan(0);
  } finally {
    await edge.stop();
  }
});

// The till draws money with the exponent the store published, not one it guessed.
//
// `ui/src/lib/money.ts` used to hold `MINOR_DIGITS[code] ?? 0` and that `?? 0` was the defect: it is
// right for the đồng and the yen — the two currencies this app started with — and silently wrong for
// the rupee, whose country pack has shipped since ADR-0105. ₹261.45 drew as `INR 26,145`, and the
// *input* path was out by a hundred the other way, so a cashier's typed discount sent a different
// amount of money than the one they meant.
//
// The exponent now arrives on `GET /api/locale`. This intercepts that one response and changes that
// one field, because the demo store is VND and VND's published exponent and the old table's guess
// agree by construction — which is exactly why the bug survived every run of this gate. Two decimals
// on the đồng is not a real store; it is the smallest change that makes "the till used the published
// value" observable at all.
test("the till draws money with the exponent the store published", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.route("**/api/locale", async (route) => {
      const response = await fetchWhole(route);
      const body = await response.json();
      await route.fulfill({ response, json: { ...body, currency_exponent: 2 } });
    });

    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addStarter(page);
    await sendThenTakePayment(page);

    // The salad is 89,000 plus ten percent, so the check is 97,900 minor units. Read with the
    // store's published exponent of two that is 979.00; read with the old table's guess for the
    // đồng it is 97,900. The demo store publishes no symbol, so the ISO code leads (ADR-0322
    // decision 3), which this does not touch.
    await expectAmountDue(page, "VND 979.00");
    await expect(page.getByText("VND 97,900", { exact: true })).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// declaration, where the reason is read by anyone looking at the map — silently dropping out of the
// browser gate is how coverage rots.
// A cashier with no keyboard can still open the shift.
//
// `docs/ui-ux.md` has asked for "a large numeric keypad for cash" since it was written, and the
// quick-cash buttons beside it were built while this was not. On a phone or a tablet the gap hid
// itself: `inputmode="numeric"` summons the OS keypad and the field fills. On the 13"+ terminal a
// counter is run from it summons one only where the platform's on-screen keyboard is enabled, and
// where it is not, the float field cannot be filled and the shift cannot be opened.
//
// Driven entirely through the keys, with no `fill` anywhere: `fill` is what every other test here
// uses and it is exactly the affordance a keyboardless terminal does not have. The digits are
// pressed by their own faces, so the assertion is that a person pressing 1-0-0-0-0-0 gets 100000
// rather than that a component exists.
test("a cashier with no keyboard can enter a float on the keypad", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/shift");

    // The label names the store's own currency rather than a word compiled into the catalogue.
    //
    // It read "Opening float (đồng)" in both catalogues until now, which is not an example but a
    // claim about what the field holds: a Japanese cashier counting yen was told to count đồng.
    //
    // What this pins is that the label is *derived* — the word is gone and `storeCurrency()` is what
    // fills the gap. It does not prove the six-market behaviour, because every demo store trades in
    // đồng and there is no fixture in another currency to read it on.
    await expect(page.getByText("Opening float (VND)")).toBeVisible();

    const keypad = page.locator('[data-step="floatKeypad"]');
    for (const digit of ["1", "0", "0", "0", "0", "0"]) {
      await keypad.getByRole("button", { name: digit, exact: true }).click();
    }
    await expect(page.locator("#float")).toHaveValue("100000");

    // The correction keys matter as much as the digits: a cashier who mis-taps on a terminal has no
    // other way back, and a keypad without them would make every slip a reload.
    //
    // Found by its accessible name rather than its face: the key draws `⌫`, and a glyph is not a
    // name a screen reader can say, so the button carries an `aria-label` that becomes its name.
    // Asking for the glyph here failed, which is the assertion working — a keypad whose correction
    // keys were unnamed would be unusable with a reader and this test would not have noticed.
    await keypad.getByRole("button", { name: "Delete the last digit" }).click();
    await expect(page.locator("#float")).toHaveValue("10000");

    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// Đồng has no minor unit, so every amount ends in zeros: the pad has a `000` key, and the float,
// the cash paid in or out and the count add the store's own notes with one tap each
// (`docs/ui-ux.md` §2).
test("a till trading in đồng types thousands with one key, and adds a note with one tap", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    // The demo store publishes no notes of its own, so this one is given Vietnam's larger notes.
    await page.route("**/api/locale", async (route) => {
      const response = await fetchWhole(route);
      const body = await response.json();
      const notes = [10_000, 20_000, 50_000, 100_000, 200_000, 500_000];
      await route.fulfill({ response, json: { ...body, cash_denominations: notes } });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/shift");
    const keypad = page.locator('[data-step="floatKeypad"]');
    await keypad.getByRole("button", { name: "Clear the amount" }).click();
    await keypad.getByRole("button", { name: "000", exact: true }).click();
    await expect(page.locator("#float")).toHaveValue("0");
    for (const key of ["1", "5", "000"]) {
      await keypad.getByRole("button", { name: key, exact: true }).click();
    }
    await expect(page.locator("#float")).toHaveValue("15000");

    // Each note key adds one note to what is typed, in whole đồng: the largest four are offered.
    await keypad.getByRole("button", { name: "Clear the amount" }).click();
    const notes = keypad.locator('[data-outcome="keypad-notes"] button');
    await expect(notes).toHaveText(["+VND 50,000", "+VND 100,000", "+VND 200,000", "+VND 500,000"]);
    await notes.last().click();
    await notes.last().click();
    await notes.first().click();
    await expect(page.locator("#float")).toHaveValue("1050000");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();

    // The count's pad offers them too.
    await pickShiftCard(page, "showCount");
    await expect(page.locator('[data-step="countKeypad"] [data-outcome="keypad-notes"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A float of nothing where the drawer starts with one is asked again, not recorded (found in the
// phase-10 demo): an untouched note counter totals 0, and a shift opened on 0 that holds its float
// closes over by the float. The second tap opens on 0, which the cashier then meant.
test("opening a shift with nothing counted asks first, and the second tap opens on nothing", async ({ page }) => {
  const edge = await startEdge("shift-settings");
  try {
    await page.route("**/api/locale", async (route) => {
      const response = await fetchWhole(route);
      const body = await response.json();
      const counting = [1_000, 2_000, 5_000, 10_000, 20_000, 50_000, 100_000, 200_000, 500_000];
      await route.fulfill({ response, json: { ...body, cash_count_denominations: counting } });
    });
    const sent = [];
    page.on("request", (request) => {
      if (request.method() === "POST" && /\/api\/shifts$/.test(request.url())) sent.push(request.postDataJSON());
    });
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/shift");
    await expect(page.locator('[data-outcome="denomination-counter"]')).toBeVisible();

    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="float-empty"]')).toContainText("VND 500,000");
    await expect(page.locator('[data-outcome="shift-open"]')).toHaveCount(0);
    expect(sent).toHaveLength(0);
    // Counting clears the question.
    await page.locator('[data-outcome="denomination-counter"]').getByRole("button", { name: "One more VND 500,000" }).click();
    await expect(page.locator('[data-outcome="float-empty"]')).toHaveCount(0);
    await page.locator('[data-outcome="denomination-counter"]').getByRole("button", { name: "One VND 500,000 fewer" }).click();

    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-step="openShift"]')).toHaveText("Open with nothing counted");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    expect(sent).toHaveLength(1);
    expect(sent[0].opening_float.amount_minor).toBe(0);
  } finally {
    await edge.stop();
  }
});

// A store that counts by note (ADR-0186 decision 3) gets a counter on the float, the count and a drop
// to the safe: − and + per note, the keypad into the row tapped, a loose amount, and the total,
// which is what is sent with its rows. The sum is the till's, so it always adds up; the close card
// lists the rows the edge kept. The demo store publishes no counting list, so this one is given
// Vietnam's.
test("a drawer is counted note by note, and the close card lists the notes", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.route("**/api/locale", async (route) => {
      const response = await fetchWhole(route);
      const body = await response.json();
      const counting = [1_000, 2_000, 5_000, 10_000, 20_000, 50_000, 100_000, 200_000, 500_000];
      await route.fulfill({ response, json: { ...body, cash_count_denominations: counting } });
    });
    const sent = [];
    page.on("request", (request) => {
      if (request.method() === "POST" && /\/api\/shifts(\/[^/]+\/(count|safe-drop))?$/.test(request.url())) {
        sent.push(request.postDataJSON());
      }
    });
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/shift");

    // The float: two 500,000₫ notes on +, three 100,000₫ on the keypad, into the row tapped.
    const counter = page.locator('[data-outcome="denomination-counter"]');
    await expect(page.locator("#float")).toHaveCount(0);
    await counter.getByRole("button", { name: "One more VND 500,000" }).click();
    await counter.getByRole("button", { name: "One more VND 500,000" }).click();
    await counter.getByRole("textbox", { name: "How many VND 100,000" }).click();
    await page.locator('[data-step="floatKeypad"]').getByRole("button", { name: "3", exact: true }).click();
    await expect(page.locator('[data-outcome="counter-total"]')).toHaveText("Total VND 1,300,000");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    expect(sent[0].opening_float.amount_minor).toBe(1_300_000);
    expect(sent[0].denomination_counts).toEqual([
      { denomination: { amount_minor: 100_000, currency_code: "VND" }, quantity: 3 },
      { denomination: { amount_minor: 500_000, currency_code: "VND" }, quantity: 2 },
    ]);

    // A drop to the safe is counted the same way, and carries its notes.
    await page.getByRole("button", { name: "Drop to safe" }).click();
    const drop = page.locator('[data-outcome="safe-drop"]');
    await drop.getByRole("button", { name: "One more VND 500,000" }).click();
    await drop.locator('[data-step="dropToSafe"]').click();
    await expect(page.locator('[data-outcome="cash-moved"]')).toContainText("VND 500,000");
    expect(sent[1].amount_minor).toBe(500_000);
    expect(sent[1].denomination_counts).toEqual([
      { denomination: { amount_minor: 500_000, currency_code: "VND" }, quantity: 1 },
    ]);

    // The count: 800,000₫ left, one note on +, two typed, and 100,000₫ loose that the list does not name.
    await pickShiftCard(page, "showCount");
    await counter.getByRole("button", { name: "One more VND 500,000" }).click();
    await counter.getByRole("textbox", { name: "How many VND 100,000" }).fill("2");
    await counter.locator('[data-outcome="counter-uncounted"]').fill("100000");
    await expect(page.locator('[data-outcome="counter-total"]')).toHaveText("Total VND 800,000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();
    expect(sent[2].counted_minor).toBe(800_000);
    expect(sent[2].uncounted_amount).toEqual({ amount_minor: 100_000, currency_code: "VND" });

    await page.locator('[data-step="closeShift"]').click();
    const closed = page.locator('[data-outcome="shift-closed"]');
    await expect(closed.locator(".text-ok")).toBeVisible();
    const rows = closed.locator('[data-outcome="counted-rows"] li');
    await expect(rows).toHaveText([
      "VND 100,000 × 2 = VND 200,000",
      "VND 500,000 × 1 = VND 500,000",
      "Other / loose VND 100,000",
    ]);
  } finally {
    await edge.stop();
  }
});

// A shift is handed over at the till (ADR-0187): the outgoing cashier counts and closes, the
// incoming one signs in on the same till and counts; a count that differs is counted once more and
// then confirmed, and the opening names the shift it took over. The X reads the shift without
// closing it, and once the day's only drawer is closed the till says every till is.
test("a shift is handed over at the till, the X reads it, and the day closes on the till", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    const opened = [];
    page.on("request", (request) => {
      if (request.method() === "POST" && request.url().endsWith("/api/shifts")) {
        opened.push(request.postDataJSON());
      }
    });
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);

    // The X, which closes nothing: the shift is still open after it.
    await page.locator('[data-step="readX"]').click();
    await expect(page.locator('[data-outcome="x-figures"]')).toBeVisible();
    await expect(page.locator('[data-outcome="x-expected"]')).toHaveText("VND 100,000");
    // At a glance, as the console's X/Z: sales, cash, card, voids and discounts; the rest under
    // "Details", closed until asked for (ux-store #18).
    const headline = page.locator('[data-outcome="x-headline"] dt');
    await expect(headline).toHaveText(["Sales", "Cash", "Card", "Voids", "Discounts", "Expected in drawer"]);
    await expect(page.locator('[data-outcome="x-details"] dl')).toBeHidden();
    await page.locator('[data-outcome="x-details"] summary').click();
    await expect(page.locator('[data-outcome="x-details"] dl dt').first()).toHaveText("Bills");
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();

    // The cash in and out keypad shows at once (UX-14).
    await expect(page.locator('[data-step="movementKeypad"]')).toBeVisible();

    await pickShiftCard(page, "showHandover");
    await page.locator('[data-step="beginHandover"]').click();
    await page.locator("#handover-out").fill("100000");
    await page.locator('[data-step="handOut"]').click();
    await expect(page.locator('[data-outcome="handover-closed"]')).toContainText("VND 100,000");
    // No other opening is offered in the middle of a handover.
    await expect(page.locator('[data-step="openShift"]')).toHaveCount(0);

    await page.locator("#handover-incoming-code").fill(edge.staffCode);
    await page.locator("#handover-incoming-pin").fill(edge.staffPin);
    await page.locator('[data-step="handoverSignIn"]').click();
    await page.locator("#handover-in").fill("90000");
    await page.locator('[data-step="handIn"]').click();
    await expect(page.locator('[data-outcome="handover-differs"]')).toContainText("Count the drawer once more");
    await page.locator("#handover-in").fill("90000");
    await page.locator('[data-step="handIn"]').click();
    await expect(page.locator('[data-outcome="handover-differs"]')).toContainText("Confirm");
    await page.locator('[data-step="confirmHandIn"]').click();
    await expect(page.locator('[data-outcome="handover-done"]')).toContainText("-VND 10,000");
    expect(opened.at(-1).opening_float.amount_minor).toBe(90_000);
    expect(opened.at(-1).handed_over_from_shift_id).toBeTruthy();
    // The slip prints again from the Shift screen, for a person who reads an X's expected cash.
    await page.locator('[data-step="reprintSlip"]').click();
    await expect(page.locator('[data-outcome="handover-slip-again"]')).toBeVisible();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();

    // The day's last drawer closes: the till says every till is closed, with the store's figures.
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("90000");
    await page.locator('[data-step="countShift"]').click();
    await page.locator('[data-step="closeShift"]').click();
    await expect(page.locator('[data-outcome="shift-closed"]')).toBeVisible();
    const day = page.locator('[data-outcome="all-tills-closed"]');
    await expect(day).toContainText("All tills closed for the day");
    // The close card comes first, above the next opening (UX-14).
    const closedBox = await page.locator('[data-outcome="shift-closed"]').boundingBox();
    const openBox = await page.locator('[data-step="openShift"]').boundingBox();
    expect(closedBox.y).toBeLessThan(openBox.y);
  } finally {
    await edge.stop();
  }
});

// A drop to the safe may say why, from the store's reasons for a drop (ADR-0186 amendment), in one
// tap like a paid out, or go without one; the Shift screen shows what the shift has dropped beside
// what it paid in and out, and so does the close card.
//
// The close card used to lose what was dropped when the shift's own `cash.shift.closed` reached the
// live link after the close's answer: the event replaced the shift with its four figures and dropped
// the rest. The event is held here until the answer has landed, which is the order that lost it.
test("a drop says why if the cashier picks a reason, and the shift shows what it dropped", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    let closedHeard = false;
    let answered = () => {};
    const closeAnswered = new Promise((resolve) => {
      answered = resolve;
    });
    await page.routeWebSocket(
      (url) => url.pathname === "/ws",
      (socket) => {
        socket.connectToServer().onMessage(async (message) => {
          const closing = String(message).includes("cash.shift.closed");
          if (closing) await closeAnswered;
          socket.send(message);
          if (closing) closedHeard = true;
        });
      },
    );
    page.on("response", (response) => {
      if (response.request().method() === "POST" && /\/api\/shifts\/[^/]+\/close$/.test(response.url())) {
        answered();
      }
    });
    const drops = [];
    page.on("request", (request) => {
      if (request.method() === "POST" && request.url().endsWith("/safe-drop")) {
        drops.push(request.postDataJSON());
      }
    });
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);

    await page.getByRole("button", { name: "Drop to safe" }).click();
    await page.locator("#drop-amount").fill("50000");
    await page.locator('[data-step="dropReason"]').first().click();
    await expect(page.locator('[data-outcome="cash-dropped"]')).toHaveText("Dropped to safe VND 50,000");
    expect(drops[0].reason_code_id).toBeTruthy();

    // Skipped: the plain button records it with no reason.
    await page.getByRole("button", { name: "Drop to safe" }).click();
    await page.locator("#drop-amount").fill("30000");
    await page.locator('[data-step="dropToSafe"]').click();
    await expect(page.locator('[data-outcome="cash-dropped"]')).toHaveText("Dropped to safe VND 80,000");
    expect(drops[1].reason_code_id ?? null).toBeNull();

    // 100,000 float - 80,000 dropped.
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("20000");
    await page.locator('[data-step="countShift"]').click();
    await page.locator('[data-step="closeShift"]').click();
    const closed = page.locator('[data-outcome="shift-closed"]');
    await expect(closed.locator(".text-ok")).toBeVisible();
    await expect(closed.locator('[data-outcome="shift-dropped"]')).toContainText("VND 80,000");
    // And once the held event has landed after it.
    await expect.poll(() => closedHeard).toBe(true);
    await expect(closed.locator('[data-outcome="shift-dropped"]')).toContainText("VND 80,000");
  } finally {
    await edge.stop();
  }
});

// The till reads its shift again when it hears of a drop and when the screen opens. Such a read can answer
// after the close, with no shift open, and it took the closed shift's figures off the screen. Here the one
// the screen makes is held until the close has answered.
test("a read of the shift that answers after its close leaves the closed shift's figures", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    await page.getByRole("button", { name: "Drop to safe" }).click();
    await page.locator("#drop-amount").fill("50000");
    await page.locator('[data-step="dropToSafe"]').click();
    await expect(page.locator('[data-outcome="cash-dropped"]')).toHaveText("Dropped to safe VND 50,000");
    await navigateTo(page, "/today");
    let release = () => {};
    const closing = new Promise((resolve) => (release = resolve));
    const late = [];
    await page.route("**/api/shifts/current", async (route) => {
      await closing;
      const response = await fetchWhole(route);
      late.push(await response.text());
      await route.fulfill({ response });
    });
    const asked = page.waitForRequest("**/api/shifts/current");
    await navigateTo(page, "/shift");
    await asked;
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("50000");
    await page.locator('[data-step="countShift"]').click();
    await page.locator('[data-step="closeShift"]').click();
    const dropped = page.locator('[data-outcome="shift-closed"] [data-outcome="shift-dropped"]');
    await expect(dropped).toContainText("VND 50,000");
    const applied = page.waitForResponse("**/api/shifts/current");
    release();
    await applied;
    expect(late[0]).toBe("null");
    // Long enough for the late answer to be applied.
    await page.evaluate(() => new Promise((resolve) => setTimeout(resolve, 200)));
    await expect(dropped).toContainText("VND 50,000");
  } finally {
    await edge.stop();
  }
});

// A shift starts on a terminal with no keyboard of any kind.
//
// The float keypad above closed this for cash. It did not close it for the screen that comes first.
// `docs/ui-ux.md` §2 asks for "a shared component for numeric and text entry on touch devices
// without a physical keyboard"; only the numeric half existed, and sign-in needs the other one. The
// badge code is free text — the console's own placeholder for it reads `e.g. A01` — so on a fixed
// terminal whose on-screen keyboard is switched off, `inputmode` asked the platform for a keyboard
// that never came and the field could not be filled. Not one awkward field: a till nobody can sign
// in to, and therefore every field on every later screen.
//
// Driven with no `fill` anywhere, like the keypad flow, because `fill` is precisely the affordance
// the device class in question does not have. Run at phone size, since that is the tightest of the
// three and a pad that does not fit is a pad that is not there.
test("a shift starts with no keyboard at all — badge code and PIN typed on the on-screen pad", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await page.setViewportSize({ width: 390, height: 844 });
    await pair(page, edge);

    // The fixture has to carry a letter or this flow proves nothing it claims to. The demo badge
    // code was four digits for a year, which is exactly how a keyboardless terminal's real problem
    // stayed invisible behind a gate that was otherwise thorough.
    expect(
      edge.staffCode,
      "the demo badge code is all digits again — a numeric keypad would serve it, and this flow no longer proves a text pad is needed",
    ).toMatch(/[A-Z]/);

    const pad = page.locator("#signin-pad");
    const press = async (characters) => {
      for (const character of characters) {
        await pad.getByRole("button", { name: character, exact: true }).click();
      }
    };

    // Tapping the field is how an operator chooses it, and it is what tells the pad which alphabet
    // to draw.
    await page.locator("#signin-code").click();
    await press(edge.staffCode);
    await expect(page.locator("#signin-code")).toHaveValue(edge.staffCode);

    // The caret never left the field the keys were filling. A button takes focus on `pointerdown`,
    // so without refusing that the first key press moves the cursor off the input and the operator
    // watches the rest of their code go nowhere.
    await expect(page.locator("#signin-code")).toBeFocused();

    await page.locator("#signin-pin").click();

    // The letters are gone, because the PIN field strips anything that is not a digit. Offering a
    // key whose press does nothing is worse than offering no key: the operator presses it, nothing
    // appears, and they have no way to tell that from a dead screen.
    await expect(
      pad.getByRole("button", { name: "A", exact: true }),
      "the pad still offers letters on the PIN field, which strips them — a key that swallows a press",
    ).toHaveCount(0);

    await press(edge.staffPin);
    await expect(page.locator("#signin-pin")).toHaveValue(edge.staffPin);

    // Correction keys, for the same reason the float keypad has them: a mis-tap on a terminal with
    // no keyboard has no other way back, and without them every slip is a reload. Found by their
    // accessible names — `C` and `⌫` are glyphs, and a glyph is not a name a reader can say.
    await pad.getByRole("button", { name: "Delete the last character" }).click();
    await expect(page.locator("#signin-pin")).toHaveValue(edge.staffPin.slice(0, -1));
    await press(edge.staffPin.slice(-1));

    // Nothing is cut off sideways on the tightest device, with the letter grid drawn.
    await page.locator("#signin-code").click();
    const overflow = await page.evaluate(() => {
      const root = document.documentElement;
      return root.scrollWidth - root.clientWidth;
    });
    expect(overflow, "the sign-in pad runs wider than a phone").toBeLessThanOrEqual(1);

    await page.locator('[data-step="submit"]').click();
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A box being claimed (ADR-0148) shows its claim page and nothing of a till. `pos-edge claim` serves
// only that page and `/api/claim`, so a status bar, navigation or sign-out drawn around it offered a
// person reading a code off the box a row of places that all failed — which is what the round-two
// demo found. The example store answers `/api/claim` with nothing, and that is fine here: the
// assertion is about what surrounds the page, not what the claim is doing.
test("a box being claimed shows its claim page and no till around it", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.goto(`${edge.baseURL}/claim`);
    await expect(page.locator('[data-outcome="claim"]')).toBeVisible();
    await expect(page.locator("header")).toHaveCount(0);
    await expect(page.locator("nav")).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// What the signed-in person may do, as a store that enforces each person's own permissions reports
// it (ADR-0158 decision 6). The example store enforces nothing, so this rewrites the session read's
// three fields and nothing else; `granted()` is asked on every read, so a test can change it.
async function aSessionThatSays(page, enforced, granted, withApproval = []) {
  await page.route("**/api/session", async (route) => {
    const response = await fetchWhole(route);
    if (!response.ok()) {
      await route.fulfill({ response });
      return;
    }
    const body = await response.json();
    await route.fulfill({
      response,
      json: {
        ...body,
        permissions_enforced: enforced,
        permissions: granted(),
        permissions_with_approval: withApproval,
      },
    });
  });
}

/** The status bar's destinations that are drawn, by address. */
async function destinations(page) {
  return page.locator("nav a").evaluateAll((links) => links.map((link) => link.getAttribute("href")));
}

// A store that enforces hides what the person may not do. This person seats, rings, sends and opens
// the bill, and opens the drawer alone. With a manager's approval they void a bill, and they go above
// a discount ceiling, but they hold no discount itself. They also move guests "with approval", which
// no act takes, so it lets them do nothing.
// A cook's bar is the kitchen and the pass, and a cook lands on the kitchen (ux-store #1, UX Phase 3):
// the bar keys on what a person may do, never on a role's name.
test("a cook signs in to the kitchen, and the bar offers the kitchen and the pass only", async ({ page }) => {
  const edge = await startEdge();
  try {
    await aSessionThatSays(page, true, () => ["sales.ticket.bump", "sales.item.mark_unavailable"], []);
    await pair(page, edge);
    await page.locator("#signin-code").fill(edge.staffCode);
    await page.locator("#signin-pin").fill(edge.staffPin);
    await page.locator('[data-step="submit"]').click();
    await page.waitForURL((url) => url.pathname === "/kds");
    await expect.poll(() => destinations(page)).toEqual(["/kds", "/expo"]);
  } finally {
    await edge.stop();
  }
});

test("a store that enforces each person's own permissions hides what they may not do", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    const granted = [
      "billing.bill.open",
      "cash.drawer.open_no_sale",
      "sales.line.add",
      "sales.line.fire",
      "sales.table.manage",
    ];
    const withApproval = [
      "billing.bill.void",
      "billing.discount.override_ceiling",
      "sales.order.transfer",
    ];
    await aSessionThatSays(page, true, () => granted, withApproval);
    await pair(page, edge);
    await signIn(page, edge);
    // A paired device is not offered Pairing again (UX Phase 1, ux-store #20). Today is for whoever
    // takes payments or acts on the day's bills (UX Phase 3), and this person does neither.
    await expect.poll(() => destinations(page)).toEqual(["/", "/counter", "/shift"]);
    await expect(page.getByRole("button", { name: "Sign out" })).toBeVisible();

    // Void follows the line: a cancel before the kitchen has it, `sales.line.void_fired` after.
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
    await expect(page.locator('[data-step="askVoid"]')).toHaveCount(0);
    await addItem(page);
    await expect(page.locator('[data-outcome="line-unsent"]')).toHaveCount(1);
    // One the kitchen never saw comes off with no reason (ADR-0263).
    await expect(page.locator('[data-step="removeLine"]')).toHaveCount(1);
    await expect(page.locator('[data-step="askVoid"]')).toHaveCount(0);
    for (const hidden of ["openMove", "startMarking"]) {
      await expect(page.locator(`[data-step="${hidden}"]`)).toHaveCount(0);
    }

    await sendThenTakePayment(page);
    await expect(page.locator('[data-step="askVoidBill"]')).toBeVisible();
    for (const hidden of ["payExact", "setTender", "payCash", "payCard", "splitEvenly", "askDiscount"]) {
      await expect(page.locator(`[data-step="${hidden}"]`)).toHaveCount(0);
    }
    // With approval: the manager's fields are asked for before the void is sent.
    await page.locator('[data-step="askVoidBill"]').click();
    await expect(page.locator("#void-bill-approver-code")).toBeVisible();
    await expect(page.locator('[data-step="voidBillReason"]').first()).toBeDisabled();
    // The void is a modal sheet: closed before the status bar's link can be followed.
    await page.locator('[data-outcome="void-bill-sheet"]').getByRole("button", { name: "Cancel" }).click();

    // Directly: the drawer opens with nobody's PIN, and the shift itself is not theirs to open.
    await navigateTo(page, "/shift");
    await expect(page.locator('[data-step="openShift"]')).toHaveCount(0);
    await page.locator('[data-step="askOpenDrawer"]').click();
    await expect(page.locator("#no-sale-approver-code")).toHaveCount(0);
    await expect(page.locator('[data-step="drawerReason"]').first()).toBeEnabled();
  } finally {
    await edge.stop();
  }
});

// A person who may not bump still sees the board, and is told why its tickets answer no tap
// (pilot run 2, N7: a cashier saw every card disabled and nothing saying why).
test("the kitchen board says why a person who may not bump cannot", async ({ page }) => {
  const edge = await startEdge();
  try {
    await aSessionThatSays(page, true, () => ["sales.line.add", "sales.line.fire", "sales.table.manage"]);
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
    await page.goto(`${edge.baseURL}/kds`);
    await expect(page.locator('[data-outcome="ticket-waiting"]').first()).toBeDisabled();
    await expect(page.locator('[data-outcome="kds-bump-not-allowed"]')).toHaveText(
      "You can see these tickets but not bump them: that needs the permission to mark a kitchen ticket done. Ask a manager.",
    );
  } finally {
    await edge.stop();
  }
});

// A store that does not enforce hides nothing, whatever the two lists say: every store today.
test("a store that does not enforce each person's own permissions hides nothing", async ({ page }) => {
  const edge = await startEdge();
  try {
    await aSessionThatSays(page, false, () => []);
    await pair(page, edge);
    await signIn(page, edge);
    await expect.poll(() => destinations(page)).toEqual([
      "/",
      "/counter",
      "/guests",
      "/kds",
      "/expo",
      "/today",
      "/shift",
      // No "/pair": the device is paired, and pairing is a once-per-device job (ux-store #20).
      "/devices",
    ]);

    await seatTable(page);
    await addItem(page);
    for (const shown of ["fireOrder", "openMove", "startMarking", "removeLine"]) {
      await expect(page.locator(`[data-step="${shown}"]`).first()).toBeVisible();
    }
    await sendThenTakePayment(page);
    for (const shown of ["payExact", "payCash", "askDiscount", "askVoidBill"]) {
      await expect(page.locator(`[data-step="${shown}"]`).first()).toBeVisible();
    }
    // A manager approves the void, as on every store today.
    await page.locator('[data-step="askVoidBill"]').click();
    await expect(page.locator("#void-bill-approver-code")).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// What the store has taken today (ADR-0160 decision 2): one figure for the store and how many bills,
// on the Today screen, to a person whose own role grants `reports.takings.view` — which the demo
// employee's does, holding every permission — and to nobody else, even where the store does not
// enforce each person's own permissions, as no store here does.
test("the Today screen shows the day's takings to a person whose role grants them", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    // A salad paid in cash: 97,900₫ with its tax.
    await seatTable(page);
    await addByName(page, "salad");
    await sendThenTakePayment(page);
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();

    await navigateTo(page, "/today");
    const tile = page.locator('[data-outcome="today-takings"]');
    await expect(tile).toContainText("VND 97,900");
    await expect(tile).toContainText("Takings today");
    await expect(tile).toContainText("1 bill");
  } finally {
    await edge.stop();
  }
});

test("the Today screen shows no takings to a person whose role does not grant them", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await aSessionThatSays(page, false, () => []);
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/today");
    await expect(page.locator('[data-outcome="today-shift"]')).toBeVisible();
    await expect(page.locator('[data-outcome="today-takings"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// A manager makes this device one of the store's tills on its Devices screen (ADR-0112, ADR-0160
// decision 4). The `tills` store publishes two terminals and the edge decides every answer: the
// bind, this device refused a second till, a second device refused the till this one is, and a
// release that asks first and then frees the till for the other device. The second device is a
// second browser, paired with a code this manager gets on the same screen.
test("a manager binds this device to a till, and releases it for another device", async ({
  page,
  browser,
}) => {
  const edge = await startEdge("tills");
  const other = await browser.newPage();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/devices");
    const card = page.locator('[data-outcome="till"]');
    const status = card.locator('[data-outcome="till-status"]');
    const outcome = card.locator('[data-outcome="till-outcome"]');
    const till = (name) => card.locator("button[aria-pressed]").filter({ hasText: name });
    await expect(status).toHaveText("This device is not one of the store's tills yet.");

    await till("Bar till").click();
    await card.getByRole("button", { name: "Bind this device to Bar till" }).click();
    await expect(outcome).toHaveText("Bound.");
    await expect(status).toHaveText("This device is Bar till.");
    await expect(till("Bar till")).toContainText("This device");

    await till("Counter till").click();
    await card.getByRole("button", { name: "Bind this device to Counter till" }).click();
    await expect(outcome).toHaveText("This device is already another till. Release that one first.");
    await expect(status).toHaveText("This device is Bar till.");

    await page.getByRole("button", { name: "Get a pairing code" }).click();
    const link = page.getByText(/\/pair\?code=\d{6}$/);
    const code = /code=(\d{6})/.exec((await link.textContent()) ?? "")?.[1];
    await other.goto(`${edge.baseURL}/pair?code=${code}`);
    await other.locator("#pair-submit").click();
    await expect(other).toHaveURL(/\/signin$/);
    await signIn(other, edge);
    await navigateTo(other, "/devices");
    const otherCard = other.locator('[data-outcome="till"]');
    const otherTill = (name) => otherCard.locator("button[aria-pressed]").filter({ hasText: name });
    const otherOutcome = otherCard.locator('[data-outcome="till-outcome"]');
    await expect(otherTill("Bar till")).toContainText("Another device is this till");
    await otherTill("Bar till").click();
    await otherCard.getByRole("button", { name: "Bind this device to Bar till" }).click();
    await expect(otherOutcome).toHaveText(
      "Another device is already that till. Release it on that device first.",
    );

    // Release asks first, and nothing is released until the answer.
    const releases = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/api/print/agent/revoke") {
        releases.push(request.postDataJSON());
      }
    });
    await card.getByRole("button", { name: "Release" }).click();
    await expect(card.getByText("Release Bar till? This device stops being that till.")).toBeVisible();
    expect(releases).toHaveLength(0);
    await card.getByRole("button", { name: "Release" }).click();
    await expect(outcome).toHaveText("Released.");
    await expect(status).toHaveText("This device is not one of the store's tills yet.");
    expect(releases).toHaveLength(1);
    expect(releases[0]).toEqual({ agent_device_id: expect.any(String) });

    await otherCard.getByRole("button", { name: "Bind this device to Bar till" }).click();
    await expect(otherOutcome).toHaveText("Bound.");
    await expect(otherCard.locator('[data-outcome="till-status"]')).toHaveText(
      "This device is Bar till.",
    );
  } finally {
    await other.close();
    await edge.stop();
  }
});

// A device bound by hand, through the store server, to a till the store does not list was stuck: the
// card said it was none of the store's tills, Bind answered that it was already another, and nothing
// offered to release it. The store server names that till to the device that holds it, and the card
// says so and releases it, asking first as it does for one of the store's tills.
test("a device bound to a till the store no longer has is told so, and releases it", async ({
  page,
}) => {
  const edge = await startEdge("tills");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    // A till the `tills` store does not publish, claimed the way a call made by hand claims one.
    const gone = "0000000000000000000000000Z";
    const claimed = await page.evaluate(
      (agent) =>
        fetch("/api/print/agent", {
          method: "POST",
          headers: {
            authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}`,
            "content-type": "application/json",
          },
          body: JSON.stringify({ agent_device_id: agent }),
        }).then((response) => response.json()),
      gone,
    );
    expect(claimed).toEqual({ outcome: "BOUND" });

    await navigateTo(page, "/devices");
    const card = page.locator('[data-outcome="till"]');
    const status = card.locator('[data-outcome="till-status"]');
    const outcome = card.locator('[data-outcome="till-outcome"]');
    const till = (name) => card.locator("button[aria-pressed]").filter({ hasText: name });
    await expect(status).toHaveText("This device is bound to a till the store no longer has.");
    await expect(till("Counter till")).not.toContainText("This device");
    await expect(till("Bar till")).not.toContainText("This device");

    // Bind still refuses, and the card now shows what to release.
    await till("Bar till").click();
    await card.getByRole("button", { name: "Bind this device to Bar till" }).click();
    await expect(outcome).toHaveText("This device is already another till. Release that one first.");
    await expect(status).toHaveText("This device is bound to a till the store no longer has.");

    // Release asks first, and nothing is released until the answer.
    const releases = [];
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/api/print/agent/revoke") {
        releases.push(request.postDataJSON());
      }
    });
    await card.getByRole("button", { name: "Release" }).click();
    await expect(
      card.getByText(
        "Release the till the store no longer has? This device stops being that till.",
      ),
    ).toBeVisible();
    expect(releases).toHaveLength(0);
    await card.getByRole("button", { name: "Release" }).click();
    await expect(outcome).toHaveText("Released.");
    await expect(status).toHaveText("This device is not one of the store's tills yet.");
    expect(releases).toEqual([{ agent_device_id: gone }]);

    await card.getByRole("button", { name: "Bind this device to Bar till" }).click();
    await expect(outcome).toHaveText("Bound.");
    await expect(status).toHaveText("This device is Bar till.");
  } finally {
    await edge.stop();
  }
});

// A store that publishes no till lists nothing to release from, so the till the store no longer has
// is said, and released, above the line that says where tills are created.
test("a device bound to a till in a store that lists none releases it all the same", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    const claimed = await page.evaluate(
      (agent) =>
        fetch("/api/print/agent", {
          method: "POST",
          headers: {
            authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}`,
            "content-type": "application/json",
          },
          body: JSON.stringify({ agent_device_id: agent }),
        }).then((response) => response.json()),
      "0000000000000000000000000Z",
    );
    expect(claimed).toEqual({ outcome: "BOUND" });

    await navigateTo(page, "/devices");
    const card = page.locator('[data-outcome="till"]');
    const status = card.locator('[data-outcome="till-status"]');
    await expect(status).toHaveText("This device is bound to a till the store no longer has.");
    await expect(card.locator('[data-outcome="till-empty"]')).toBeVisible();

    await card.getByRole("button", { name: "Release" }).click();
    await card.getByRole("button", { name: "Release" }).click();
    await expect(card.locator('[data-outcome="till-outcome"]')).toHaveText("Released.");
    await expect(status).toHaveCount(0);
    await expect(card.locator("button")).toHaveCount(0);
    await expect(card.locator('[data-outcome="till-empty"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// The card is drawn only for a person who may manage devices, as retiring one is (ADR-0158
// decision 8). Where the store enforces each person's own permissions, somebody whose role does not
// grant `admin.device.manage` is offered no Devices destination, and the screen reached by its
// address draws without the card.
test("the This device card is not drawn for a person who may not manage devices", async ({
  page,
}) => {
  const edge = await startEdge("tills");
  try {
    await aSessionThatSays(page, true, () => ["sales.line.add", "sales.table.manage"]);
    await pair(page, edge);
    await signIn(page, edge);
    await page.goto(`${edge.baseURL}/devices`);
    // The destinations are drawn once the session read has landed, so this waits for what the
    // person may do rather than passing on a bar not drawn yet.
    await expect
      .poll(async () => {
        const drawn = await destinations(page);
        return drawn.includes("/") && !drawn.includes("/devices");
      })
      .toBe(true);
    await expect(page.locator('[data-outcome="integrations"]')).toBeVisible();
    await expect(page.locator('[data-outcome="till"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// The store server decides who may see the tills from the person's own role in every store, so in
// a store that does not enforce each person's own set it refuses somebody the till offers the card
// to. The card is then not drawn, and the screen carries no error for it. The refusal is the
// store server's own words, because the demo's one employee holds every permission.
test("a person the store server refuses the tills to sees no card and no error", async ({ page }) => {
  const edge = await startEdge("tills");
  try {
    await page.route("**/api/print/agent", async (route) => {
      if (route.request().method() !== "GET") {
        await route.fallback();
        return;
      }
      await route.fulfill({
        status: 403,
        headers: { "pos-error-reason": "PERMISSION_DENIED" },
        body: "binding a print agent needs a manager signed in on this device",
      });
    });
    await pair(page, edge);
    await signIn(page, edge);
    const read = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/api/print/agent" &&
        response.request().method() === "GET",
    );
    await navigateTo(page, "/devices");
    await read;
    await expect(page.locator('[data-outcome="integrations"]')).toBeVisible();
    await expect(page.locator('[data-outcome="till"]')).toHaveCount(0);
    await expect(page.getByRole("alert")).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// A store that publishes no terminal has no till to bind to, and the card says where tills come
// from in one line.
test("a store that publishes no till says where tills are created", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/devices");
    const card = page.locator('[data-outcome="till"]');
    await expect(card.locator('[data-outcome="till-empty"]')).toHaveText(
      "The store has no tills yet: they are created in POS Console under Devices → Tills.",
    );
    await expect(card.locator("button")).toHaveCount(0);
    await expect(card.locator('[data-outcome="till-status"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// A drawer per till (ADR-0167). The `drawers` store keeps one for each of its two tills, the
// counter's on the store's float of 500,000₫ and the bar's on its own 200,000₫. A device becomes a
// till the way a manager makes it one, on the Devices screen, and the demo's one employee approves
// another till's drawer with their own badge and PIN, as a manager would.

/** Makes this device one of the store's tills on its Devices screen, then opens the Shift screen. */
async function bindTill(page, name) {
  await navigateTo(page, "/devices");
  const card = page.locator('[data-outcome="till"]');
  await card.locator("button[aria-pressed]").filter({ hasText: name }).click();
  await card.getByRole("button", { name: `Bind this device to ${name}` }).click();
  await expect(card.locator('[data-outcome="till-status"]')).toHaveText(`This device is ${name}.`);
  await navigateTo(page, "/shift");
}

/** A till's drawer in the Shift screen's list of every till's drawer. */
const drawerRow = (page, name) => page.locator('[data-step="pickDrawer"]').filter({ hasText: name });

/** Types the demo manager's badge and PIN where another till's drawer asks for them. */
async function approve(page, edge, pin = edge.staffPin) {
  await page.locator("#drawer-approver-code").fill(edge.staffCode);
  await page.locator("#drawer-approver-pin").fill(pin);
}

/** Every start this page asks the store server for, as it sent them. */
function startsSent(page) {
  const starts = [];
  page.on("request", (request) => {
    if (request.method() === "POST" && new URL(request.url()).pathname === "/api/shifts") {
      starts.push(request.postDataJSON());
    }
  });
  return starts;
}

// The second device pairs with a code this one gets on its Devices screen, as in the tills test.
test("a till's own drawer comes first on its own float, and another till's shift leaves it be", async ({
  page,
  browser,
}) => {
  const edge = await startEdge("drawers");
  const other = await browser.newPage();
  const heardOnLink = [];
  page.on("websocket", (socket) =>
    socket.on("framereceived", (frame) => {
      const text = String(frame.payload);
      if (text.includes("cash.shift.opened")) heardOnLink.push(text);
    }),
  );
  try {
    await pair(page, edge);
    await signIn(page, edge);
    // This till hears the counter's drawer open on its live link, which retries on a back-off
    // after its refusal before pairing and can still be down here; an event sent then never
    // reaches it.
    await expect(page.getByText("Store connected")).toBeVisible();
    await bindTill(page, "Bar till");
    await expect(page.locator('[data-outcome="own-drawer"]')).toHaveText(
      "Bar till — this till's drawer",
    );
    await expect(page.locator("#float")).toHaveValue("200000");

    await navigateTo(page, "/devices");
    await page.getByRole("button", { name: "Get a pairing code" }).click();
    const link = page.getByText(/\/pair\?code=\d{6}$/);
    const code = /code=(\d{6})/.exec((await link.textContent()) ?? "")?.[1];
    await other.goto(`${edge.baseURL}/pair?code=${code}`);
    await other.locator("#pair-submit").click();
    await expect(other).toHaveURL(/\/signin$/);
    await signIn(other, edge);
    await bindTill(other, "Counter till");
    await expect(other.locator("#float")).toHaveValue("500000");

    // The counter opens its own drawer. This till hears it, reads the drawers again — the read that
    // shows the counter's open is the one the event set off — and still shows its own closed.
    //
    // The Shift screen reads the drawers as it opens. That read is held here, answered by the edge
    // before the counter opens but delivered after the event, which is the race that made this test
    // flaky under load: the event's read used to join the read already out, whose answer predates
    // the open, and the till never read again.
    let deliver = () => {};
    const delivered = new Promise((resolve) => {
      deliver = resolve;
    });
    let heldOne = false;
    await page.route("**/api/shifts", async (route) => {
      if (heldOne || route.request().method() !== "GET") {
        await route.continue();
        return;
      }
      heldOne = true;
      const response = await fetchWhole(route);
      await delivered;
      await route.fulfill({ response });
    });
    await navigateTo(page, "/shift");
    await expect.poll(() => heldOne).toBe(true);
    const heard = page.waitForResponse(
      async (response) =>
        new URL(response.url()).pathname === "/api/shifts" &&
        response.request().method() === "GET" &&
        (await response.json()).drawers.some((drawer) => drawer.shift !== null),
    );
    await other.locator('[data-step="openShift"]').click();
    await expect(other.locator('[data-outcome="shift-open"]')).toBeVisible();
    // The held read lands only once this till's live link has heard the open.
    await expect.poll(() => heardOnLink.length).toBeGreaterThan(0);
    deliver();
    await expect(page.locator("#float")).toHaveValue("200000");
    await heard;
    await expect(page.locator('[data-outcome="shift-open"]')).toHaveCount(0);
    await expect(page.locator("header").getByText("No shift open")).toBeVisible();
    await expect(page.locator("#float")).toHaveValue("200000");
  } finally {
    await other.close();
    await edge.stop();
  }
});

test("a device that is no till says so, offers no drawer of its own, and is refused cash", async ({
  page,
}) => {
  const edge = await startEdge("drawers");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/shift");
    await expect(page.locator('[data-outcome="no-till"]')).toHaveText(
      "This device is not one of the store's tills, so it has no drawer of its own: cash is taken at a till. A manager binds a device to a till on the Devices screen, under This device. A store with no tills yet creates them in POS Console, under Devices → Tills, and publishes them to the store.",
    );
    await expect(page.locator('[data-outcome="own-drawer"]')).toHaveCount(0);
    await expect(page.locator('[data-step="openShift"]')).toHaveCount(0);
    await expect(page.locator('[data-step="askOpenDrawer"]')).toHaveCount(0);

    // A manager's tablet in the back office still starts a till's drawer, by naming it.
    await drawerRow(page, "Counter till").click();
    await approve(page, edge);
    await page.locator('[data-step="startDrawers"]').click();
    await expect(page.locator('[data-outcome="drawers-started"]')).toHaveText(
      "Started: Counter till.",
    );

    // Cash is refused here in the till's own words; a card still works.
    await navigateTo(page, "/");
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    await page.locator('[data-step="payExact"]').click();
    await expect(
      page.getByText(
        "Cash is taken at a till, and this device is not one of the store's tills: a manager binds it to a till on the Devices screen. Cards and other ways to pay still work here.",
      ),
    ).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("a manager starts another till's drawer on that till's float, with a manager's PIN", async ({
  page,
}) => {
  const edge = await startEdge("drawers");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await bindTill(page, "Counter till");
    // This till's own drawer comes first, on the store's float, since the counter sets none.
    await expect(page.locator('[data-outcome="own-drawer"]')).toHaveText(
      "Counter till — this till's drawer",
    );
    await expect(page.locator("#float")).toHaveValue("500000");
    await expect(drawerRow(page, "Counter till")).toContainText("This till");
    const bar = drawerRow(page, "Bar till");
    await expect(bar).toContainText("Closed");
    await expect(bar).toContainText("Float VND 200,000");

    const starts = startsSent(page);
    await bar.click();
    await expect(page.locator("#drawer-float")).toHaveValue("200000");
    const start = page.locator('[data-step="startDrawers"]');
    await expect(start).toHaveText("Start this drawer");
    await expect(start).toBeDisabled();
    await approve(page, edge);
    await start.click();
    await expect(page.locator('[data-outcome="drawers-started"]')).toHaveText("Started: Bar till.");
    expect(starts).toEqual([
      {
        opening_float: { currency_code: "VND", amount_minor: 200_000 },
        terminal_device_id: expect.any(String),
        approver_code: edge.staffCode,
        approver_pin: edge.staffPin,
      },
    ]);
    await expect(bar).toContainText(/Open since \d\d:\d\d/);
    // It was the bar's drawer that started: this till's own is still closed.
    await expect(drawerRow(page, "Counter till")).toContainText("Closed");
    await expect(page.locator('[data-step="openShift"]')).toBeVisible();
    // The manager's code and PIN went with that act alone.
    await bar.click();
    await expect(page.locator("#drawer-approver-code")).toHaveValue("");
    await expect(page.locator("#drawer-approver-pin")).toHaveValue("");
  } finally {
    await edge.stop();
  }
});

test("starting several drawers stops at the first refusal and says which did not start", async ({
  page,
}) => {
  const edge = await startEdge("drawers");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await bindTill(page, "Bar till");
    const starts = startsSent(page);
    await drawerRow(page, "Counter till").click();
    await drawerRow(page, "Bar till").click();
    const start = page.locator('[data-step="startDrawers"]');
    await expect(start).toHaveText("Start 2 drawers");
    await expect(page.locator("#drawer-float")).toHaveCount(0);

    // A wrong PIN refuses the counter's drawer, and the bar's is not tried after it.
    await approve(page, edge, edge.staffPin === "0000" ? "1111" : "0000");
    await start.click();
    await expect(page.locator('[data-outcome="drawers-not-started"]')).toHaveText(
      "Not started: Counter till, Bar till.",
    );
    await expect(page.getByText("That manager PIN cannot authorise this.")).toBeVisible();
    await expect(page.locator('[data-outcome="drawers-started"]')).toHaveCount(0);
    expect(starts).toHaveLength(1);
    await expect(page.locator("#drawer-approver-code")).toHaveValue("");
    await expect(page.locator("#drawer-approver-pin")).toHaveValue("");
    // The refusal stands in place until it is dismissed (ADR-0196 safeguard 3).
    await page.locator('[data-step="dismissRefusal"]').click();

    // Both are still picked, and each starts on its own till's float.
    await approve(page, edge);
    await start.click();
    await expect(page.locator('[data-outcome="drawers-started"]')).toHaveText(
      "Started: Counter till, Bar till.",
    );
    expect(starts.slice(1).map((sent) => sent.opening_float.amount_minor)).toEqual([500_000, 200_000]);
    // This till's own drawer took no approver, and shows open at the top of the screen.
    expect(starts[1]?.approver_pin).toBe(edge.staffPin);
    expect(starts[2]?.approver_pin).toBeUndefined();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("two counted drawers close together, and each shows its figures", async ({ page }) => {
  const edge = await startEdge("drawers");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await bindTill(page, "Counter till");
    // This till's drawer from the top of the screen, as every store opens one; the bar's from the
    // list, with a manager's PIN.
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    await drawerRow(page, "Bar till").click();
    await approve(page, edge);
    await page.locator('[data-step="startDrawers"]').click();
    await expect(page.locator('[data-outcome="drawers-started"]')).toHaveText("Started: Bar till.");

    // Counted blind, drawer by drawer: this till's at the top, the bar's from the list.
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("500000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();
    await drawerRow(page, "Bar till").click();
    await expect(page.getByText("should hold")).toHaveCount(0);
    await page.locator("#drawer-count").fill("190000");
    await approve(page, edge);
    await page.locator('[data-step="countDrawer"]').click();
    await expect(page.locator('[data-outcome="drawer-counted"]')).toHaveText(
      "Bar till counted. Close it to reveal the variance.",
    );
    await expect(drawerRow(page, "Bar till")).toContainText("Counted, waiting to close");

    const closes = [];
    page.on("request", (request) => {
      if (request.method() === "POST" && new URL(request.url()).pathname.startsWith("/api/shifts:")) {
        closes.push(request.postDataJSON());
      }
    });
    await drawerRow(page, "Counter till").click();
    await drawerRow(page, "Bar till").click();
    await approve(page, edge);
    await page.locator('[data-step="closeDrawers"]').click();
    const closed = page.locator('[data-outcome="drawers-closed"]');
    await expect(closed).toContainText("2 drawers closed");
    const counter = closed.locator('[data-outcome="drawer-closed"]').nth(0);
    const bar = closed.locator('[data-outcome="drawer-closed"]').nth(1);
    await expect(counter).toContainText("Counter till");
    await expect(counter).toContainText("Expected VND 500,000");
    await expect(counter).toContainText("Variance VND 0");
    await expect(bar).toContainText("Bar till");
    await expect(bar).toContainText("Expected VND 200,000");
    await expect(bar).toContainText("counted VND 190,000");
    await expect(bar).toContainText("Variance -VND 10,000");
    // Each drawer's report prints where it is closed, and this store has no printer to print it.
    await expect(counter).toContainText("No printer is set up for this store");
    await expect(bar).toContainText("No printer is set up for this store");
    expect(closes).toEqual([
      {
        shift_ids: [expect.any(String), expect.any(String)],
        approver_code: edge.staffCode,
        approver_pin: edge.staffPin,
      },
    ]);
    // This till's own drawer shows its close at the top of the screen too.
    await expect(page.locator('[data-outcome="shift-closed"]')).toBeVisible();
    await expect(drawerRow(page, "Bar till")).toContainText("Closed");
  } finally {
    await edge.stop();
  }
});

// A close over or short by more than the store allows gives a reason (ADR-0167 decision 12). The
// `drawers` store asks one beyond 20,000₫, and the framework's own reasons offer two for it: Staff
// error, `00000000000000000000000004`, and Counting difference, `00000000000000000000000009`.
test("a close beyond the store's limit shows the variance and closes with the reason picked", async ({
  page,
}) => {
  const edge = await startEdge("drawers");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await bindTill(page, "Counter till");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("450000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();

    const closes = [];
    page.on("request", (request) => {
      if (/^\/api\/shifts\/[^/]+\/close$/.test(new URL(request.url()).pathname)) {
        closes.push(request.postDataJSON());
      }
    });
    await page.locator('[data-step="closeShift"]').click();
    const owed = page.locator('[data-outcome="variance-owed"]');
    await expect(owed).toContainText("Over or short by more than the store allows. Why?");
    await expect(owed).toContainText("Expected VND 500,000 · counted VND 450,000");
    await expect(owed).toContainText("Variance -VND 50,000");
    await expect(page.locator('[data-outcome="shift-closed"]')).toHaveCount(0);
    await owed.getByRole("button", { name: "Counting difference" }).click();
    await expect(page.locator('[data-outcome="shift-closed"]')).toContainText("-VND 50,000");
    await expect(owed).toHaveCount(0);
    expect(closes).toEqual([null, { reason_code_id: "00000000000000000000000009" }]);
  } finally {
    await edge.stop();
  }
});

// ADR-0204 for the drawer list: a start whose answer is lost is read again from the list of drawers,
// and the drawer shows started; a batch close whose answer is lost is found made because none of its
// shifts is listed any more, and its figures, which only the close's answer gives, are left to the
// shift's report rather than worked out here.
test("a start and a batch close from the list whose answers are lost are sent again and done once", async ({
  page,
}) => {
  const edge = await startEdge("drawers");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await bindTill(page, "Counter till");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    const starts = startsSent(page);
    const sent = await loseAnswer(page, "**/api/shifts");
    await drawerRow(page, "Bar till").click();
    await approve(page, edge);
    await page.locator('[data-step="startDrawers"]').click();
    await expect(page.locator('[data-outcome="open-pending"]')).toContainText("Checking with the store server");
    await expect(page.locator('[data-outcome="drawers-started"]')).toHaveText("Started: Bar till.");
    await expect(drawerRow(page, "Bar till")).toContainText("Open");
    await expectSentAgain(sent);
    expect(starts[1]).toEqual(starts[0]);
    await page.unroute("**/api/shifts");

    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("500000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();
    await drawerRow(page, "Bar till").click();
    await page.locator("#drawer-count").fill("200000");
    await approve(page, edge);
    await page.locator('[data-step="countDrawer"]').click();
    await expect(page.locator('[data-outcome="drawer-counted"]')).toBeVisible();

    const closes = await loseAnswer(page, "**/api/shifts:batch_close");
    await drawerRow(page, "Counter till").click();
    await drawerRow(page, "Bar till").click();
    await approve(page, edge);
    await page.locator('[data-step="closeDrawers"]').click();
    await expect(page.locator('[data-outcome="close-pending"]')).toBeVisible();
    await expect(drawerRow(page, "Bar till")).toContainText("Closed");
    await expectSentAgain(closes);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// ADR-0204: a count from the list that never reached the edge is found not made, and says so.
test("a count from the list that never reached the store server is sent again, and counts", async ({ page }) => {
  const edge = await startEdge("drawers");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await bindTill(page, "Counter till");
    await drawerRow(page, "Bar till").click();
    await approve(page, edge);
    await page.locator('[data-step="startDrawers"]').click();
    await expect(page.locator('[data-outcome="drawers-started"]')).toHaveText("Started: Bar till.");
    const sent = await loseAnswer(page, "**/api/shifts/*/count", { reaches: false });
    await drawerRow(page, "Bar till").click();
    await page.locator("#drawer-count").fill("200000");
    await approve(page, edge);
    await page.locator('[data-step="countDrawer"]').click();
    await expect(page.locator('[data-outcome="count-pending"]')).toBeVisible();
    await expect(page.locator('[data-outcome="drawer-counted"]')).toBeVisible();
    await expect(drawerRow(page, "Bar till")).toContainText("Counted");
    await expectSentAgain(sent);
  } finally {
    await edge.stop();
  }
});

// ADR-0204 for a handover: the outgoing count and close whose answers are lost are read again, and
// the incoming cashier is shown the count the edge recorded (90,000₫ for one typed as 100,000₫, as
// when another device's count reached it first), never the one typed; the incoming opening whose
// answer is lost is found made as the shift that took the outgoing one over.
test("a handover whose answers are lost goes on with the edge's count, each act done once", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    const change = (body) => ({ ...body, counted_minor: 90000 });
    const counts = await loseAnswer(page, "**/api/shifts/*/count", { change });
    const closes = await loseAnswer(page, "**/api/shifts/*/close");
    await pickShiftCard(page, "showHandover");
    await page.locator('[data-step="beginHandover"]').click();
    await page.locator("#handover-out").fill("100000");
    await page.locator('[data-step="handOut"]').click();
    await expect(page.locator('[data-outcome="close-pending"]')).toBeVisible();
    await expect(page.locator('[data-outcome="handover-closed"]')).toContainText("VND 90,000");
    // The count's answer lost, then the close's: each round sends the count again under its key.
    await expectSentAgain(closes);
    expect(counts).toHaveLength(3);
    expect(new Set(counts).size).toBe(1);

    const opens = await loseAnswer(page, "**/api/shifts");
    await page.locator("#handover-incoming-code").fill(edge.staffCode);
    await page.locator("#handover-incoming-pin").fill(edge.staffPin);
    await page.locator('[data-step="handoverSignIn"]').click();
    await page.locator("#handover-in").fill("90000");
    await page.locator('[data-step="handIn"]').click();
    await expect(page.locator('[data-outcome="open-pending"]')).toBeVisible();
    await expect(page.locator('[data-outcome="handover-done"]')).toContainText("VND 0");
    await expectSentAgain(opens);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

test("drawers closed together each take the reason the store asks, under the one approver", async ({
  page,
}) => {
  const edge = await startEdge("drawers");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await bindTill(page, "Counter till");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    await drawerRow(page, "Bar till").click();
    await approve(page, edge);
    await page.locator('[data-step="startDrawers"]').click();
    await expect(page.locator('[data-outcome="drawers-started"]')).toHaveText("Started: Bar till.");

    // The counter's 30,000₫ short and the bar's 50,000₫ short, each beyond the limit.
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("470000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();
    await drawerRow(page, "Bar till").click();
    await page.locator("#drawer-count").fill("150000");
    await approve(page, edge);
    await page.locator('[data-step="countDrawer"]').click();
    await expect(page.locator('[data-outcome="drawer-counted"]')).toBeVisible();

    const closes = [];
    page.on("request", (request) => {
      if (request.method() === "POST" && new URL(request.url()).pathname.startsWith("/api/shifts:")) {
        closes.push(request.postDataJSON());
      }
    });
    await drawerRow(page, "Counter till").click();
    await drawerRow(page, "Bar till").click();
    await approve(page, edge);
    await page.locator('[data-step="closeDrawers"]').click();
    const owed = page.locator('[data-outcome="drawer-variance-owed"]');
    await expect(owed).toHaveCount(2);
    await expect(owed.nth(0)).toContainText("Counter till");
    await expect(owed.nth(0)).toContainText("Variance -VND 30,000");
    await expect(owed.nth(1)).toContainText("Bar till");
    await expect(owed.nth(1)).toContainText("Expected VND 200,000 · counted VND 150,000");
    // A reason for each drawer, and the close goes again once the last one has its own.
    await owed.nth(0).getByRole("button", { name: "Staff error" }).click();
    await expect(page.locator('[data-outcome="drawers-closed"]')).toHaveCount(0);
    await owed.nth(1).getByRole("button", { name: "Counting difference" }).click();
    await expect(page.locator('[data-outcome="drawers-closed"]')).toContainText("2 drawers closed");
    const batch = {
      shift_ids: [expect.any(String), expect.any(String)],
      approver_code: edge.staffCode,
      approver_pin: edge.staffPin,
    };
    expect(closes).toEqual([
      batch,
      {
        ...batch,
        variance_reasons: [
          { shift_id: expect.any(String), reason_code_id: "00000000000000000000000004" },
          { shift_id: expect.any(String), reason_code_id: "00000000000000000000000009" },
        ],
      },
    ]);
  } finally {
    await edge.stop();
  }
});

test("every till's drawer is listed only for a person who may act on another till's", async ({
  page,
}) => {
  const edge = await startEdge("drawers");
  try {
    // A cashier takes orders too, so they sign in on the floor (UX Phase 3: a person who may do
    // nothing there lands on their first screen instead).
    const granted = ["cash.shift.open", "cash.shift.close", "admin.device.manage", "sales.line.add"];
    const withApproval = [];
    await aSessionThatSays(page, true, () => granted, withApproval);
    await pair(page, edge);
    await signIn(page, edge);
    await bindTill(page, "Counter till");
    // A cashier keeps to their own till's drawer.
    await expect(page.locator('[data-outcome="own-drawer"]')).toBeVisible();
    await expect(page.locator('[data-outcome="drawers"]')).toHaveCount(0);

    // With a manager's approval they may act on another till's, which asks for the manager there.
    withApproval.push("cash.shift.manage_other_till");
    await page.goto(`${edge.baseURL}/shift`);
    await drawerRow(page, "Bar till").click();
    await expect(page.locator("#drawer-approver-code")).toBeVisible();
    // Their own till's drawer asks for nobody.
    await drawerRow(page, "Counter till").click();
    await drawerRow(page, "Bar till").click();
    await expect(page.locator('[data-step="startDrawers"]')).toHaveText("Start this drawer");
    await expect(page.locator("#drawer-approver-code")).toHaveCount(0);

    // Held directly, another till's asks for nobody either.
    granted.push("cash.shift.manage_other_till");
    await page.goto(`${edge.baseURL}/shift`);
    await drawerRow(page, "Bar till").click();
    await expect(page.locator('[data-step="startDrawers"]')).toBeVisible();
    await expect(page.locator("#drawer-approver-code")).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// The example keeps the machine's clock, and its business day is fixed when it boots, so no drawer
// passes its day's end within a test. The two shift reads are rewritten to say one has, as
// `aSessionThatSays` rewrites a session, and the store as waiting to change back to one drawer.
test("a drawer open past its business day is flagged, and a change of model waits in words", async ({
  page,
}) => {
  const edge = await startEdge("drawers");
  try {
    const ended = (shift) => (shift === null ? null : { ...shift, day_ended: true });
    await page.route("**/api/shifts/current", async (route) => {
      const response = await fetchWhole(route);
      await route.fulfill({ response, json: ended(await response.json()) });
    });
    await page.route("**/api/shifts", async (route) => {
      if (route.request().method() !== "GET") {
        await route.fallback();
        return;
      }
      const response = await fetchWhole(route);
      const read = await response.json();
      await route.fulfill({
        response,
        json: {
          ...read,
          waiting_drawer_model: "DRAWER_MODEL_PER_STORE",
          drawers: read.drawers.map((drawer) => ({ ...drawer, shift: ended(drawer.shift) })),
        },
      });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await bindTill(page, "Counter till");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    // Read again when the screen opens, as a till does on a shift still trading.
    await navigateTo(page, "/");
    await navigateTo(page, "/shift");
    await expect(page.locator('[data-outcome="day-ended"]')).toHaveText(
      "This drawer's shift began on an earlier business day. Count and close it.",
    );
    await expect(
      drawerRow(page, "Counter till").locator('[data-outcome="drawer-day-ended"]'),
    ).toHaveText("Past its business day: count and close it");
    await expect(drawerRow(page, "Bar till").locator('[data-outcome="drawer-day-ended"]')).toHaveCount(0);
    await expect(page.locator('[data-outcome="model-waiting"]')).toHaveText(
      "The store changes to one drawer for the whole store once every till's drawer is closed.",
    );
  } finally {
    await edge.stop();
  }
});

// The example shares its drawers, so the two shift reads are rewritten to say the store assigns them
// and that this till's drawer is another person's.
async function anotherPersonsDrawers(page) {
  const another = (shift) =>
    shift === null ? null : { ...shift, assigned_employee_id: "01ANOTHERPERS0NAAAAAAAAAAA" };
  await page.route("**/api/shifts/current", async (route) => {
    const response = await fetchWhole(route);
    await route.fulfill({ response, json: another(await response.json()) });
  });
  await page.route("**/api/shifts", async (route) => {
    if (route.request().method() !== "GET") {
      await route.fallback();
      return;
    }
    const response = await fetchWhole(route);
    const read = await response.json();
    await route.fulfill({
      response,
      json: {
        ...read,
        drawer_access: "DRAWER_ACCESS_ASSIGNED",
        drawers: read.drawers.map((drawer) => ({ ...drawer, shift: another(drawer.shift) })),
      },
    });
  });
}

// The counter takes money into the same drawer the table does, and asked nobody: on another person's
// drawer the edge refused every payment there, and no field took the approver it asks for.
test("the counter asks for the approver on another person's drawer, and the payment carries it", async ({ page }) => {
  const edge = await startEdge("drawers");
  try {
    await anotherPersonsDrawers(page);
    await pair(page, edge);
    await signIn(page, edge);
    await bindTill(page, "Counter till");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    await navigateTo(page, "/");
    await aWalkInToCharge(page);
    await page.locator('[data-step="charge"]').first().click();
    await expect(page.locator('[data-drawer-owner="other"]')).toBeVisible();
    await page.locator("#override-approver-code").fill(edge.staffCode);
    await page.locator("#override-approver-pin").fill(edge.staffPin);
    const sent = page.waitForRequest((request) => /\/api\/bills\/[^/]+\/settle$/.test(request.url()));
    await page.locator('[data-step="payExact"]').click();
    expect((await sent).postDataJSON()).toMatchObject({ approver_code: edge.staffCode, approver_pin: edge.staffPin });
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// Where a store assigns drawers (ADR-0167 decision 9), the till says whose a drawer is by id alone,
// asks for the override approver on another person's, and asks whom another till's drawer is for by
// staff code.
test("an assigned drawer says whose it is and asks for the override on another person's", async ({
  page,
}) => {
  const edge = await startEdge("drawers");
  try {
    await anotherPersonsDrawers(page);
    await pair(page, edge);
    await signIn(page, edge);
    await bindTill(page, "Counter till");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    await navigateTo(page, "/");
    await navigateTo(page, "/shift");
    await expect(page.locator('[data-drawer-owner="other"]').first()).toHaveText(
      "Another person's drawer for this shift.",
    );
    await expect(page.locator("#override-approver-code")).toBeVisible();
    await drawerRow(page, "Bar till").click();
    await expect(page.locator("#drawer-assignee")).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A role changed in the console reaches an open till with the configuration, without a new sign-in:
// the edge says `config_applied` on the live link (ADR-0160 decision 7) and the till reads the
// session again. The frame is given the next position on the stream, so it is heard as itself.
test("a till hears a new configuration and reads again what the person may do", async ({ page }) => {
  const edge = await startEdge();
  try {
    const granted = ["sales.line.add", "sales.table.manage"];
    await aSessionThatSays(page, true, () => granted);
    let link = null;
    let last = null;
    const carried = [];
    await page.routeWebSocket(
      (url) => url.pathname === "/ws",
      (socket) => {
        link = socket;
        socket.connectToServer().onMessage((message) => {
          const frame = JSON.parse(String(message));
          const { stream_id: streamId, sequence } = frame;
          last = typeof sequence === "number" ? { streamId, sequence } : last;
          carried.push(frame.event_type);
          socket.send(message);
        });
      },
    );
    await pair(page, edge);
    await signIn(page, edge);
    // The link's first attempt was refused before the device paired, and it retries on a back-off,
    // so it can still be down when the till reaches the floor. A line added then is announced to no
    // one and never carried. Seated and added once the link is open, the line's event is.
    await expect(page.getByText("Store connected")).toBeVisible();
    await seatTable(page);
    await addItem(page);
    await expect(page.locator('[data-step="fireOrder"]')).toHaveCount(0);
    // The link has carried the line's own event, so the frame below is the next one after
    // everything the edge has said, rather than one that races the line's.
    await expect.poll(() => carried.includes("sales.order_line.added")).toBe(true);

    granted.push("sales.line.fire");
    const position = last === null ? {} : { stream_id: last.streamId, sequence: last.sequence + 1 };
    link.send(JSON.stringify({ type: "config_applied", config_version_id: "replay", ...position }));
    await expect(page.locator('[data-step="fireOrder"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// The idle lock (ADR-0160 decision 2, `docs/pos-spec.md` §16). The `idle-lock` store publishes
// `session.idle_lock_seconds` = 120, the value a new store is given, and the page's clock is the
// test's, so two minutes pass in one call rather than in two minutes.

/** Who the store server says is signed in on this device, read the way the till reads it. */
const sessionRead = () =>
  fetch("/api/session", {
    headers: { authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}` },
  }).then((response) => response.json());

test("a till left untouched locks, signs its person out, and opens again with their PIN where they were", async ({
  page,
}) => {
  const edge = await startEdge("idle-lock");
  try {
    await page.clock.install();
    await pair(page, edge);
    await signIn(page, edge);
    await seatTableAnswered(page);
    const where = new URL(page.url()).pathname;

    await page.clock.fastForward(119_000);
    await expect(page.locator('[data-outcome="locked"]')).toHaveCount(0);
    await page.clock.fastForward(2_000);
    await expect(page.locator('[data-outcome="locked"]')).toBeVisible();

    // The store server has let the sign-in go, so the covered screen can do nothing.
    await expect.poll(async () => (await page.evaluate(sessionRead)).signed_in).toBe(false);

    // The person comes back. Their PIN alone opens the till, on the screen they left.
    await expect(page.locator("#lock-code")).toHaveCount(0);
    await page.locator("#lock-pin").fill(edge.staffPin);
    await page.locator("#lock-submit").click();
    await expect(page.locator('[data-outcome="locked"]')).toHaveCount(0);
    expect(new URL(page.url()).pathname).toBe(where);
    await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
    expect((await page.evaluate(sessionRead)).signed_in).toBe(true);
  } finally {
    await edge.stop();
  }
});

test("a touch or a key puts the idle lock off", async ({ page }) => {
  const edge = await startEdge("idle-lock");
  try {
    await page.clock.install();
    await pair(page, edge);
    await signIn(page, edge);

    await page.clock.fastForward(100_000);
    await page.keyboard.press("Shift");
    await page.clock.fastForward(100_000);
    await expect(page.locator('[data-outcome="locked"]')).toHaveCount(0);
    await page.clock.fastForward(21_000);
    await expect(page.locator('[data-outcome="locked"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("the lock covers a sheet left open, takes the PIN over it, and gives the sheet back as it was", async ({
  page,
}) => {
  const edge = await startEdge("idle-lock");
  try {
    await page.clock.install();
    await pair(page, edge);
    await signIn(page, edge);
    await seatTableAnswered(page);
    await page.locator("#menu-search").fill("margherita");
    await page.locator('[data-step="onItem"]').click();
    const chosen = page.locator('[data-step="chooseModifier"]').first();
    await chosen.click();
    await expect(chosen).toHaveAttribute("aria-pressed", "true");

    await page.clock.fastForward(121_000);
    const lock = page.locator('[data-outcome="locked"]');
    await expect(lock).toBeVisible();
    // The lock is the top modal: what is at the middle of the screen is the lock, not the sheet,
    // and the sheet's own buttons are under it, out of reach.
    const top = await page.evaluate(() => {
      const hit = document.elementFromPoint(window.innerWidth / 2, window.innerHeight / 2);
      return hit?.closest('[data-outcome="locked"]') !== null;
    });
    expect(top).toBe(true);
    const confirm = page.locator('[data-step="confirmItem"]');
    await expect(confirm.click({ trial: true, timeout: 1_000 })).rejects.toThrow();
    expect(await confirm.evaluate((button) => (button.focus(), document.activeElement === button))).toBe(false);
    await page.keyboard.press("Escape");
    await expect(lock).toBeVisible();

    await page.locator("#lock-pin").fill(edge.staffPin);
    await page.locator("#lock-submit").click();
    await expect(lock).toHaveCount(0);
    // The sheet is still open with its choice, and finishes the sale it was for.
    await expect(chosen).toHaveAttribute("aria-pressed", "true");
    await confirm.click();
    await expect(page.locator('[data-outcome="line-modifiers"]').first()).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("the kitchen board and the pass never lock, however long they are left", async ({ page }) => {
  const edge = await startEdge("idle-lock");
  try {
    await page.clock.install();
    await pair(page, edge);
    await signIn(page, edge);

    for (const path of ["/kds", "/expo"]) {
      await navigateTo(page, path);
      await page.clock.fastForward(10 * 60_000);
      await expect(page.locator('[data-outcome="locked"]')).toHaveCount(0);
      expect((await page.evaluate(sessionRead)).signed_in, `${path} stays signed in`).toBe(true);
    }

    // It is the screen that never locks, not the device: back on the floor, the lock applies.
    await navigateTo(page, "/");
    await page.clock.fastForward(121_000);
    await expect(page.locator('[data-outcome="locked"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("a store that publishes no idle lock never locks", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.clock.install();
    await pair(page, edge);
    await signIn(page, edge);

    await page.clock.fastForward(10 * 60_000);
    await expect(page.locator('[data-outcome="locked"]')).toHaveCount(0);
    expect((await page.evaluate(sessionRead)).signed_in).toBe(true);
  } finally {
    await edge.stop();
  }
});

/** Ends the sign-in on the store server alone, as its own idle window does while the till sleeps. */
const signInLapses = (page) =>
  page.evaluate(() =>
    fetch("/api/session/sign-out", {
      method: "POST",
      headers: { authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}` },
    }).then((response) => response.ok),
  );

// A till that wakes reads everything again, the session with it, and that read is not refused: it says
// nobody is signed in. It may be the first the till hears of it.
test("a lapsed sign-in the session read tells of first asks for the PIN too", async ({ page }) => {
  const edge = await startEdge();
  try {
    let link = null;
    await page.routeWebSocket(
      (url) => url.pathname === "/ws",
      (socket) => {
        link = socket;
        socket.connectToServer();
      },
    );
    await pair(page, edge);
    await signIn(page, edge);
    await expect(page.getByText("Store connected")).toBeVisible();
    // Every other answer is held back, so none of them can be the one that says it.
    await page.route(/\/api\/(?!session)/, () => undefined);
    expect(await signInLapses(page)).toBe(true);
    link.send(JSON.stringify({ type: "resync" }));
    await expect(page.locator('[data-outcome="locked"]')).toBeVisible();
    await page.unrouteAll({ behavior: "ignoreErrors" });
  } finally {
    await edge.stop();
  }
});

// A sign-in the store server let go (ADR-0091) used to be a dead end: every tap was refused with an
// English sentence and the till stayed where it was.
test("a sign-in that lapsed asks for the PIN over the screen, and says the act was not done", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    const where = new URL(page.url()).pathname;

    // It lapses as the tap's own request sets out, so the tap is the first thing refused.
    await page.route(
      "**/api/tables/*/lines",
      async (route) => {
        await signInLapses(page);
        await route.continue();
      },
      { times: 1 },
    );
    await page.locator('[data-step="onItem"]').first().click();
    const lock = page.locator('[data-outcome="locked"]');
    await expect(lock).toBeVisible();

    // What the till reads again once the PIN is taken, since what it read meanwhile was refused.
    const read = page.waitForRequest((request) => new URL(request.url()).pathname === "/api/orders/live");
    await page.locator("#lock-pin").fill(edge.staffPin);
    await page.locator("#lock-submit").click();
    await expect(lock).toHaveCount(0);
    await read;
    expect(new URL(page.url()).pathname).toBe(where);
    await expect(page.getByText("Your sign-in had ended, so this was not done.")).toBeVisible();
    await expect(page.getByText("sign in to act on this device")).toHaveCount(0);

    await addItem(page);
  } finally {
    await edge.stop();
  }
});

test("a lapsed sign-in never covers the kitchen board, and a bump refused there goes to sign-in", async ({
  context,
}) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    await pair(till, edge);
    await signIn(till, edge);
    await seatTable(till);
    await addByName(till, "iced");
    await sendOrder(till);
    const board = await context.newPage();
    await board.goto(`${edge.baseURL}/kds`);
    const ticket = board.locator('[data-step="onBump"]');
    // The board draws its tickets before it has asked who is signed in, and a page that finds nobody
    // signed in as it starts goes to sign-in: this is about a board already up.
    await untilStoreLoaded(board);
    await expect(ticket).toHaveCount(1);

    // The two pages are one device, so the sign-in lapses for both. A read refused leaves the board up.
    expect(await signInLapses(till)).toBe(true);
    const refused = board.waitForResponse((answer) => answer.url().endsWith("/api/sync") && answer.status() === 403);
    await refused;
    await expect(ticket).toHaveCount(1);
    await expect(board.locator('[data-outcome="locked"]')).toHaveCount(0);

    await ticket.click();
    await expect(board).toHaveURL(/\/signin$/);
  } finally {
    await edge.stop();
  }
});

test("a device that is no longer paired goes to the pairing screen on its next act", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    // Another manager's till retired this device: the store server no longer knows its token.
    await page.route("**/api/tables/*/lines", (route) =>
      route.continue({ headers: { ...route.request().headers(), authorization: `Bearer ${"0".repeat(32)}` } }),
    );
    await page.locator('[data-step="onItem"]').first().click();
    await expect(page).toHaveURL(/\/pair$/);
  } finally {
    await edge.stop();
  }
});

// The store's data loads through one engine (ADR-0173): a required piece that will not load holds
// the till behind a Retry, a failed read is retried on its own, and an optional piece that will
// not load leaves the till working and says what is missing and why a button waits.

/** Types the demo badge and PIN, without waiting for the floor: a gated till does not draw it. */
async function signInWithoutWaiting(page, edge) {
  await page.locator("#signin-code").fill(edge.staffCode);
  await page.locator("#signin-pin").fill(edge.staffPin);
  await page.locator('[data-step="submit"]').click();
}

/** Answers `pattern` with a 503 while `failing()` holds, and counts how often it did. */
async function refuseWhile(page, pattern, failing) {
  const refused = { count: 0 };
  await page.route(pattern, async (route) => {
    if (failing()) {
      refused.count += 1;
      await route.fulfill({ status: 503, body: "busy" });
    } else {
      await route.continue();
    }
  });
  return refused;
}

/**
 * Records, in the page, that someone has tapped a Retry. The engine retries a failed read on its
 * own as well (ADR-0173), so a stub that started answering before the tap would let that backoff
 * succeed first: the Retry would unmount under the click, and the flow would wait on a detached
 * button. Answering only once the tap is recorded leaves the tap the one way through.
 */
async function watchRetryTaps(page) {
  const watch = () => {
    if (window.__retryWatched === true) {
      return;
    }
    window.__retryWatched = true;
    addEventListener(
      "click",
      (event) => {
        if (
          event.target instanceof Element &&
          event.target.closest('[data-step="retryLoad"], [data-step="retryRead"]') !== null
        ) {
          window.__retryTapped = true;
        }
      },
      { capture: true },
    );
  };
  // Every document from now on, and the one already open: a flow that moves on by a link click
  // never loads another.
  await page.addInitScript(watch);
  await page.evaluate(watch).catch(() => undefined);
}

/** Whether a Retry has been tapped in the page as it is now; a page between documents has not. */
async function retryTapped(page) {
  try {
    return await page.evaluate(() => window.__retryTapped === true);
  } catch {
    return false;
  }
}

/** Answers `pattern` with a 503 until a Retry is tapped, and counts how often it did. */
async function refuseUntilRetried(page, pattern) {
  await watchRetryTaps(page);
  const refused = { count: 0 };
  await page.route(pattern, async (route) => {
    if (await retryTapped(page)) {
      await route.continue();
      return;
    }
    refused.count += 1;
    await route.fulfill({ status: 503, body: "busy" });
  });
  return refused;
}

test("a price book that will not load holds the till behind a Retry, and the Retry draws it", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    const refused = await refuseUntilRetried(page, "**/api/menu");
    await pair(page, edge);
    await signInWithoutWaiting(page, edge);

    const gate = page.locator('[data-outcome="store-loading"]');
    await expect(gate).toContainText("Could not load: Price book");
    await expect(page.locator('[data-outcome="floor"]')).toHaveCount(0);
    expect(refused.count).toBeGreaterThan(0);

    await page.locator('[data-step="retryLoad"]').click();
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
    await expect(gate).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// The very first read, of who is signed in, was made once: when it failed the till drew eight tables the
// store does not have and an empty menu, and nothing asked again.
test("a till that cannot read who is signed in waits, and is drawn once it can", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    let busy = true;
    const refused = await refuseWhile(page, "**/api/session", () => busy);
    await page.reload();
    const gate = page.locator('[data-outcome="store-loading"]');
    await expect(gate).toContainText("Could not load");
    await expect(gate.locator('[data-step="retryLoad"]')).toBeVisible();
    await expect(page.locator('[data-outcome="floor"]')).toHaveCount(0);
    // More than once: it asks again by itself.
    await expect.poll(() => refused.count).toBeGreaterThan(1);
    busy = false;
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
    await expect(gate).toHaveCount(0);
    await expect(page.locator('[data-step="onCard"]').first()).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A language that could not be loaded when the device started was never asked for again, so a kiosk
// stayed in English until it was restarted.
test("a till whose language could not be loaded shows it once it can", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await page.evaluate(() => localStorage.setItem("pos.locale", "vi"));
    await page.clock.install();
    let busy = true;
    await page.route(/\/assets\/vi-[^/]*\.js$/, (route) => (busy ? route.abort() : route.continue()));
    await page.reload();
    await expect(page.locator("html")).toHaveAttribute("lang", "en");
    await expect(page.locator('header nav a[href="/"]')).toHaveText("Floor");
    busy = false;
    await page.clock.fastForward(16_000);
    await expect(page.locator("html")).toHaveAttribute("lang", "vi");
    await expect(page.locator('header nav a[href="/"]')).not.toHaveText("Floor");
  } finally {
    await edge.stop();
  }
});

test("a read that fails is tried again on its own, and the till is drawn without a tap", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    let answered = 0;
    const refused = await refuseWhile(page, "**/api/locale", () => {
      answered += 1;
      return answered <= 2;
    });
    await pair(page, edge);
    await signInWithoutWaiting(page, edge);
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
    expect(refused.count, "two refusals, then the read that drew the till").toBe(2);
  } finally {
    await edge.stop();
  }
});

test("reason codes that will not load leave the till selling, say so, and say why a void waits", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await refuseUntilRetried(page, "**/api/reason-codes");
    await pair(page, edge);
    await signIn(page, edge);

    const banner = page.locator('[data-outcome="store-data-missing"]');
    await expect(banner).toContainText("Reason codes");
    await seatTable(page);
    await addItem(page);
    // A line never sent comes off with no reason, so it waits for nothing (ADR-0263).
    await expect(page.locator('[data-step="removeLine"]').first()).toBeEnabled();
    await sendOrder(page);
    const voidLine = page.locator('[data-step="askVoid"]').first();
    await expect(voidLine).toBeDisabled();
    await expect(page.locator("#why-reasons")).toHaveText("Could not load: Reason codes");
    await expect(voidLine).toHaveAttribute("aria-describedby", "why-reasons");

    await banner.locator('[data-step="retryLoad"]').click();
    await expect(banner).toHaveCount(0);
    await expect(voidLine).toBeEnabled();
    await expect(page.locator("#why-reasons")).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

test("open orders that will not load hold the till behind a Retry, and the Retry draws them", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    const table = new URL(page.url()).pathname;

    await refuseUntilRetried(page, "**/api/orders/live");
    await page.goto(`${edge.baseURL}${table}`);
    const gate = page.locator('[data-outcome="store-loading"]');
    await expect(gate).toContainText("Could not load: Open orders");
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(0);

    await page.locator('[data-step="retryLoad"]').click();
    await expect(gate).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-added"]').first()).toBeAttached();
  } finally {
    await edge.stop();
  }
});

test("a signed-in till that reloads reads its session once", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    let reads = 0;
    page.on("request", (request) => {
      if (new URL(request.url()).pathname === "/api/session" && request.method() === "GET") {
        reads += 1;
      }
    });
    await page.reload();
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
    // Every read the store's load makes has answered once the floor is drawn and the open orders
    // are in; a second read of the session would have gone out with them.
    await page.waitForLoadState("networkidle");
    expect(reads, "the boot gate's read, applied, and not read again by the store's load").toBe(1);
  } finally {
    await edge.stop();
  }
});

test("a screen's own read that fails says so in place, and its Retry reads again", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    const refused = await refuseUntilRetried(page, "**/api/bills/settled");
    await navigateTo(page, "/today");

    const failed = page.locator('[data-outcome="read-failed"]');
    await expect(failed).toBeVisible();
    expect(refused.count).toBeGreaterThan(0);

    await failed.locator('[data-step="retryRead"]').click();
    await expect(failed).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

test("a store server that does not answer is not told it has no cloud", async ({ page }) => {
  const edge = await startEdge();
  try {
    // The app's own boot check answers first, "not activated", which keeps the browser on the
    // setup screen; the screen's reads after it are refused until its Retry is tapped.
    await watchRetryTaps(page);
    let asked = 0;
    await page.route("**/api/activation", async (route) => {
      asked += 1;
      if (asked === 1 || (await retryTapped(page))) {
        await route.fulfill({ json: { activated: false } });
      } else {
        await route.fulfill({ status: 503, body: "busy" });
      }
    });
    await page.goto(`${edge.baseURL}/setup`);
    await expect(page.getByText("Checking whether this store is activated…")).toBeVisible();
    await expect(page.locator('[data-outcome="read-failed"]')).toBeVisible();
    await expect(page.getByText(/runs without a cloud/)).toHaveCount(0);

    await page.locator('[data-step="retryRead"]').click();
    await expect(page.locator('[data-outcome="read-failed"]')).toHaveCount(0);
    await expect(page.getByText("Checking whether this store is activated…")).toHaveCount(0);
    await expect(page.locator("input").first()).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// The till keeps a snapshot of the store's configuration, and nothing else (ADR-0173 decision 3).

/** Every record in the till's snapshot, as `{ key, etag, ... }`, or `[]` where there is none. */
async function snapshotRecords(page) {
  return page.evaluate(
    () =>
      new Promise((resolve) => {
        const request = indexedDB.open("pos-till-snapshot", 1);
        request.onupgradeneeded = () => request.result.createObjectStore("entries", { keyPath: "key" });
        request.onerror = () => resolve([]);
        request.onsuccess = () => {
          const read = request.result.transaction("entries", "readonly").objectStore("entries").getAll();
          read.onsuccess = () => {
            request.result.close();
            resolve(read.result);
          };
          read.onerror = () => resolve([]);
        };
      }),
  );
}

/**
 * The configuration entries the snapshot may hold on the demo store, whose walk-ins are takeaway:
 * HQ's wording among them (ADR-0273), so the sign-in screens after a reload are worded too.
 */
const KEPT = ["layout", "locale", "menu", "menu_takeaway", "reason_codes", "wording"];

test("the snapshot holds the store's configuration and nothing about anyone", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await expect
      .poll(async () => (await snapshotRecords(page)).map((record) => record.key).sort())
      .toEqual(KEPT);
    const records = await snapshotRecords(page);
    const held = JSON.stringify(records);
    // Never the session, the person, the token, a drawer, a shift, an order or the floor: none of
    // the fields that carry them appears anywhere in it.
    for (const field of [
      "signed_in",
      "employee_id",
      "permissions",
      "assigned_employee_id",
      "drawer_model",
      "shift_id",
      "order_id",
      "order_line_id",
      "table_states",
      "seated_times",
    ]) {
      expect(held, field).not.toContain(`"${field}"`);
    }
    expect(held).not.toContain(await page.evaluate(() => localStorage.getItem("pos-edge.device-token")));
    for (const record of records) {
      expect(record.schema).toBe(1);
      expect(record.etag).toMatch(/^W\/"/);
    }
  } finally {
    await edge.stop();
  }
});

test("a reload confirms the snapshot's price book before anything is sold against it", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await expect.poll(async () => (await snapshotRecords(page)).length).toBe(KEPT.length);

    // The edge cannot be reached for the price book: the snapshot's copy is never drawn, and the
    // till waits for the edge rather than sell against it.
    await refuseUntilRetried(page, "**/api/menu");
    await page.reload();
    await expect(page.locator('[data-outcome="store-loading"]')).toContainText("Could not load: Price book");
    await expect(page.locator('[data-step="onCard"]')).toHaveCount(0);

    // Once it answers, the snapshot's tag is confirmed with a `304`, and the till sells. The
    // refusals before the tap are not that answer.
    const confirmed = page.waitForResponse(
      (response) =>
        new URL(response.url()).pathname === "/api/menu" &&
        new URL(response.url()).search === "" &&
        response.status() !== 503,
    );
    await page.locator('[data-step="retryLoad"]').click();
    const answer = await confirmed;
    expect(answer.status()).toBe(304);
    expect(answer.request().headers()["if-none-match"]).toMatch(/^W\/"/);
    await seatTable(page);
    await addItem(page);
  } finally {
    await edge.stop();
  }
});

test("signing out clears the snapshot, and a new pairing never reads the old one", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await expect.poll(async () => (await snapshotRecords(page)).length).toBe(KEPT.length);

    // Another pairing: whatever the snapshot holds is not this one's, and no tag of it is sent. A
    // tag the edge gave this page is its own: once the live link subscribes, its resync reads the
    // store again naming the tags of the page's first reads, and that may come before the floor
    // shows. So each tag sent must be one the edge answered this page with, for that read, earlier;
    // a tag taken from the snapshot is sent before any answer and fails here.
    await page.evaluate(() => localStorage.setItem("pos-edge.pairing-id", "a-later-pairing"));
    const given = new Map();
    const firsts = new Map();
    const unearned = [];
    const read = (url) => {
      const { pathname, search } = new URL(url);
      return pathname.startsWith("/api/") ? pathname + search : null;
    };
    page.on("request", (request) => {
      const key = read(request.url());
      const tag = request.headers()["if-none-match"];
      if (key !== null && !firsts.has(key)) {
        firsts.set(key, tag ?? null);
      }
      if (key !== null && tag !== undefined && !(given.get(key) ?? new Set()).has(tag)) {
        unearned.push(`${key} ${tag}`);
      }
    });
    page.on("response", (response) => {
      const key = read(response.url());
      const tag = response.headers()["etag"];
      if (key !== null && tag !== undefined) {
        given.set(key, (given.get(key) ?? new Set()).add(tag));
      }
    });
    await page.reload();
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
    // The first read of each after the reload names no tag: nothing of the old pairing is offered.
    expect([...firsts].filter(([, tag]) => tag !== null)).toEqual([]);
    expect(unearned).toEqual([]);

    await page.getByRole("button", { name: "Sign out" }).click();
    await expect(page).toHaveURL(/\/signin$/);
    await expect.poll(async () => (await snapshotRecords(page)).length).toBe(0);
  } finally {
    await edge.stop();
  }
});

test("a till with no IndexedDB, as in a private window, works and says nothing about it", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await page.addInitScript(() => {
      Object.defineProperty(window, "indexedDB", {
        get() {
          throw new Error("blocked");
        },
      });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await expect(page.locator('[data-outcome="store-data-missing"]')).toHaveCount(0);
    await seatTable(page);
    await addItem(page);
    await page.reload();
    await expect(page.locator('[data-outcome="line-added"], [data-outcome="floor"]').first()).toBeAttached();
    await expect(page.locator('[data-outcome="store-loading"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// Three acts are painted before the edge answers (ADR-0173 decision 4): adding a line, changing a
// quantity and moving a table. Each rolls back on a refusal, with the refusal's own sentence.

/** Answers `pattern`'s POST with a refusal carrying `reason`, as the edge does. */
async function refusePost(page, pattern, reason) {
  await page.route(pattern, async (route) => {
    if (route.request().method() !== "POST") {
      await route.continue();
      return;
    }
    await route.fulfill({ status: 409, headers: { "pos-error-reason": reason }, body: reason });
  });
}

test("an added line shows at once, sending, and payment waits until the edge confirms it", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    // The answer, and the live link's event with it, held back: only the till's own paint is left.
    const held = await holdPost(page, "**/api/tables/*/lines");
    await page.locator('[data-step="onItem"]').first().click();
    await expect(page.locator('[data-outcome="line-sending"]')).toHaveText("Sending…");
    await expect(page.locator('[data-step="takePayment"]')).toBeDisabled();
    await expect(page.locator("#why-pending")).toHaveText(
      "Waiting for the store to confirm the last change.",
    );
    held.release();

    await expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(1);
    await expect(page.locator('[data-step="takePayment"]')).toBeEnabled();
  } finally {
    await edge.stop();
  }
});

// Seating a free table is painted at once too (ADR-0188): the Order screen opens before the edge
// answers, lines added meanwhile wait for the seat, and payment waits until it is confirmed.
test("a free table opens its order at once, and its lines and payment wait for the seat", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    const held = await holdPost(page, "**/api/tables/*/seat");
    await page.locator('[data-step="onCard"]').first().click();
    await answerGuests(page);
    await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
    await page.locator('[data-step="onItem"]').first().click();
    await expect(page.locator('[data-outcome="line-sending"]')).toHaveText("Sending…");
    await expect(page.locator('[data-step="takePayment"]')).toBeDisabled();
    held.release();

    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(1);
    await expect(page.locator('[data-step="takePayment"]')).toBeEnabled();
  } finally {
    await edge.stop();
  }
});

// A line added while its table's seat is still on its way stays on the order, sending, once the seat
// is confirmed and before the edge has the line: the till learns the table's order between the two,
// and the line it painted under no order yet is still this table's.
test("a line added before the seat is confirmed stays sending on the order until the edge has it", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    const seat = await holdPost(page, "**/api/tables/*/seat");
    const line = await holdPost(page, "**/api/tables/*/lines");
    await page.locator('[data-step="onCard"]').first().click();
    await answerGuests(page);
    await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
    await page.locator('[data-step="onItem"]').first().click();
    await expect(page.locator('[data-outcome="line-sending"]')).toHaveText("Sending…");
    await seat.sent;
    seat.release();
    await line.sent;
    // The seat has landed and the line is with the edge, unanswered.
    await expect(page.locator('[data-outcome="line-sending"]')).toHaveText("Sending…");
    await expect(page.locator('[data-step="takePayment"]')).toBeDisabled();
    line.release();

    await expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(1);
    await expect(page.locator('[data-step="takePayment"]')).toBeEnabled();
  } finally {
    await edge.stop();
  }
});

test("a seat the edge refuses goes back to the floor, saying why and keeping what was typed", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    let release = () => {};
    const released = new Promise((resolve) => {
      release = resolve;
    });
    await page.route("**/api/tables/*/seat", async (route) => {
      await released;
      await route.fulfill({
        status: 409,
        headers: { "pos-error-reason": "BILL_ALREADY_OPEN" },
        body: "BILL_ALREADY_OPEN",
      });
    });
    const lines = [];
    page.on("request", (request) => {
      if (request.method() === "POST" && request.url().endsWith("/lines")) {
        lines.push(request.url());
      }
    });
    await page.locator('[data-step="onCard"]').first().click();
    await answerGuests(page);
    await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
    const item = await page.locator('[data-step="onItem"]').first().innerText();
    await page.locator('[data-step="onItem"]').first().click();
    release();

    const refused = page.locator('[data-outcome="seat-refused"]');
    await expect(refused).toContainText("A bill is already open for this order.");
    await expect(refused).toContainText(item.split("\n")[0]);
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
    expect(lines).toEqual([]);
  } finally {
    await edge.stop();
  }
});

/**
 * Double-taps `step` while its POST to `pattern` is held, and checks the button says `pending` and
 * takes no second tap until the answer. A money act paints its pending state instead of wording the
 * button (ADR-0196): `{ painted }` names that state's outcome. Resolves to how many POSTs reached `pattern` once `outcome`
 * shows and every one of them was answered; the route is taken off again, so the next act is not held.
 * The wait for an answer matters: `outcome` can be painted from the tap, and the request leaves after
 * that frame (ADR-0208), so on a slow runner the count could be read before the request arrived.
 */
async function doubleTap(page, step, pattern, pending, outcome) {
  let posts = 0;
  let answered = 0;
  let release = () => {};
  const released = new Promise((resolve) => {
    release = resolve;
  });
  const hold = async (route) => {
    if (route.request().method() !== "POST") {
      await route.fallback();
      return;
    }
    posts += 1;
    await released;
    await route.continue();
    answered += 1;
  };
  await page.route(pattern, hold);
  const button = page.locator(`[data-step="${step}"]`).first();
  await button.dblclick();
  if (typeof pending === "string") {
    await expect(button).toHaveText(pending);
  } else {
    await expect(page.locator(`[data-outcome="${pending.painted}"]`)).toBeVisible();
  }
  await expect(button).toBeDisabled();
  release();
  await expect(page.locator(`[data-outcome="${outcome}"]`)).toBeVisible();
  await expect.poll(() => posts > 0 && answered === posts).toBe(true);
  await page.unroute(pattern, hold);
  return posts;
}

// A tap that writes says so at once and takes no second tap until the edge answers (`docs/ui-ux.md`
// §4). The button used to look untouched while the request was out, so a cashier tapped again and
// a second send or settle went out behind the first.
test("a double tap on Send or on a tender sends one request, and the button says it is working", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    expect(await doubleTap(page, "fireOrder", "**/api/orders/*/fire", "Sending…", "line-fired")).toBe(1);
    await page.locator('[data-step="takePayment"]').click();
    // A settle paints its pending screen at once (ADR-0196), so the second tap finds no tender.
    const settle = await holdPost(page, "**/api/bills/*/settle");
    let settles = 0;
    page.on("request", (request) => {
      if (request.method() === "POST" && /\/api\/bills\/[^/]+\/settle$/.test(request.url())) {
        settles += 1;
      }
    });
    await page.locator('[data-step="payCash"]').dblclick();
    await expect(page.locator('[data-outcome="settle-pending"]')).toContainText("Taking payment…");
    settle.release();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect.poll(() => settles).toBe(1);
  } finally {
    await edge.stop();
  }
});

test("a double tap on any act on the till's own drawer sends one request", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/shift");
    await page.locator("#float").fill("100000");
    expect(await doubleTap(page, "openShift", "**/api/shifts", { painted: "open-pending" }, "shift-open")).toBe(1);

    await page.locator("#movement-amount").fill("20000");
    await page.locator('[data-step="askPaidIn"]').click();
    const paidIn = "**/api/shifts/*/paid-in";
    expect(await doubleTap(page, "movementReason", paidIn, { painted: "paid-in-pending" }, "cash-moved")).toBe(1);

    await page.locator('[data-step="askOpenDrawer"]').click();
    await page.locator("#no-sale-approver-code").fill(edge.staffCode);
    await page.locator("#no-sale-approver-pin").fill(edge.staffPin);
    const noSale = "**/api/drawer/open";
    expect(await doubleTap(page, "drawerReason", noSale, { painted: "no-sale-pending" }, "drawer-opened")).toBe(1);

    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("120000");
    const count = "**/api/shifts/*/count";
    expect(await doubleTap(page, "countShift", count, { painted: "count-pending" }, "shift-counted")).toBe(1);
    const close = "**/api/shifts/*/close";
    expect(await doubleTap(page, "closeShift", close, { painted: "close-pending" }, "shift-closed")).toBe(1);
  } finally {
    await edge.stop();
  }
});

// Take payment moves to the pay screen at once (`docs/ui-ux.md` §3). It used to open the bill
// first and read its figure after that, so the cashier waited on two answers in a row on a screen
// that looked untouched. The bill is now opened on the pay screen, beside a read of the table's
// figure, and the tenders wait until the amount is known.
test("take payment moves at once, and reads the amount while the bill is opened", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
    // The order screen reads the table's figure again after each change, once its frame is drawn:
    // those reads are the order screen's, so the count starts once they are done.
    await expect(page.locator('[data-outcome="writes-pending"]')).toHaveCount(0);
    await page.waitForLoadState("networkidle");

    const held = await holdPost(page, "**/api/tables/*/bill");
    const checks = [];
    page.on("request", (request) => {
      if (/\/api\/tables\/[^/]+\/check$/.test(new URL(request.url()).pathname)) {
        checks.push(request.url());
      }
    });
    await page.locator('[data-step="takePayment"]').click();
    await held.sent;
    await expect(page).toHaveURL(/\/table\/[^/]+\/pay$/);
    await expect(page.locator('[data-outcome="amount-loading"]')).toBeVisible();
    await expect(page.locator('[data-step="payCash"]')).toBeDisabled();
    expect(checks).toHaveLength(1);

    held.release();
    await expect(page.locator('[data-outcome="amount-loading"]')).toHaveCount(0);
    await page.locator('[data-step="payCash"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A bill that could not be opened, and then could not be read, said why once and waited for its figure
// for good: the cashier had to go back and press Take payment again. Both are asked again now, and one
// bill is opened.
test("a pay screen whose bill could not be opened or read offers Retry", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
    const refuse = (route) => route.fulfill({ status: 503, json: { error: "UNAVAILABLE" } });
    const opened = [];
    page.on("response", (response) => {
      if (response.request().method() === "POST" && /\/api\/tables\/[^/]+\/bill$/.test(response.url()) && response.ok()) {
        opened.push(response.url());
      }
    });
    await page.route("**/api/tables/*/bill", refuse);
    await page.route("**/api/bills/*/check", refuse);
    await page.locator('[data-step="takePayment"]').click();
    const failed = page.locator('[data-outcome="read-failed"]');
    await expect(failed).toBeVisible();

    await page.unroute("**/api/tables/*/bill");
    await failed.locator('[data-step="retryRead"]').click();
    await expect.poll(() => opened.length).toBe(1);
    await expect(failed).toBeVisible();

    await page.unroute("**/api/bills/*/check");
    await failed.locator('[data-step="retryRead"]').click();
    await expect(failed).toHaveCount(0);
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    expect(opened).toHaveLength(1);
  } finally {
    await edge.stop();
  }
});

// The answer to a send lands after the lines were painted fired, and must not make the order read
// the table's figure again: the send changed no price. The CI shard met this ordering by chance, as
// two reads of the check behind one Take payment; here it is made certain. The send's answer is
// held until the lines show fired and the read the paint caused has landed, the reads are counted
// from then, and Take payment, which waits for the send, is tapped as soon as the answer lets it.
// A send that marked its lines as sending took them out of the figure's key at the paint and put
// them back at the answer, so the answer read the check a second time.
test("a send's answer, landing after its paint, reads the table's figure no second time", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    const fire = await holdPost(page, "**/api/orders/*/fire", { reachEdge: true });
    const isCheck = (url) => /\/api\/tables\/[^/]+\/check$/.test(new URL(url).pathname);
    const painted = page.waitForResponse((response) => isCheck(response.url()));
    await page.locator('[data-step="fireOrder"]').click();
    await fire.sent;
    await expect(page.locator('[data-outcome="line-fired"]')).toHaveCount(1);
    await painted;
    const checks = [];
    page.on("request", (request) => {
      if (isCheck(request.url())) {
        checks.push(request.url());
      }
    });
    const bill = await holdPost(page, "**/api/tables/*/bill");
    fire.release();
    await page.locator('[data-step="takePayment"]').click();
    await bill.sent;
    await expect(page.locator('[data-outcome="amount-loading"]')).toBeVisible();
    expect(checks, "only the pay screen's own read of the figure").toHaveLength(1);
    bill.release();
  } finally {
    await edge.stop();
  }
});

/** Holds every GET of a check until the test calls the returned function. */
async function holdChecks(page) {
  let release = () => {};
  const released = new Promise((resolve) => {
    release = resolve;
  });
  for (const pattern of ["**/api/tables/*/check", "**/api/bills/*/check"]) {
    await page.route(pattern, async (route) => {
      await released;
      await route.continue();
    });
  }
  return release;
}

// The cash keys wait for the amount, as the tenders do. The pay screen opens before the amount is
// known (`docs/ui-ux.md` §3), and "Exact" until then is nothing: a tap on it chose 0, the tender
// enabled once the figure landed, and the settle went out for 0 and was refused with the guest's
// money on the counter.
test("the cash keys wait for the amount, and a tap before it sends nothing", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
    let settles = 0;
    page.on("request", (request) => {
      if (request.method() === "POST" && /\/api\/bills\/[^/]+\/settle$/.test(request.url())) {
        settles += 1;
      }
    });

    const release = await holdChecks(page);
    await page.locator('[data-step="takePayment"]').click();
    await expect(page.locator('[data-outcome="amount-loading"]')).toBeVisible();
    await expect(page.locator('[data-step="payExact"]')).toBeDisabled();
    await expect(page.locator('[data-step="typeTender"]')).toBeDisabled();
    await page.locator('[data-step="payExact"]').click({ force: true });
    await expect(page.locator('[data-step="payCash"]')).toBeDisabled();

    release();
    await expect(page.locator('[data-outcome="amount-loading"]')).toHaveCount(0);
    await expect(page.locator('[data-step="payExact"]')).toBeEnabled();
    expect(settles).toBe(0);
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect.poll(() => settles).toBe(1);
  } finally {
    await edge.stop();
  }
});

// One failed read of the order's figure does not leave it blank for good. The order screen's check
// read is a resource, and a resource whose read threw stayed in error: every later read answered,
// and the total still read "—" until the screen was left.
test("the order's total recovers after one read of it fails", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    let failures = 1;
    await page.route("**/api/tables/*/check", async (route) => {
      if (failures > 0) {
        failures -= 1;
        await route.fulfill({ status: 500, json: { code: "INTERNAL", message: "a blip" } });
        return;
      }
      await route.continue();
    });
    await seatTable(page);
    await addItem(page);
    // The till reads the check after the line lands, not before addItem returns: wait until the
    // one failing read has been served, so the recovery below follows a read that really failed.
    await expect.poll(() => failures).toBe(0);
    const total = page.locator('[data-outcome="check-total"] .text-2xl');
    await expect(total).toHaveText(/\d/);
  } finally {
    await edge.stop();
  }
});

test("a sold-out refusal takes the painted line back off, with its sentence and no ghost", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await refusePost(page, "**/api/tables/*/lines", "ITEM_NOT_SELLABLE");
    await page.locator('[data-step="onItem"]').first().click();
    await expect(page.getByText("That item cannot be sold right now", { exact: false })).toBeVisible();
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0);
    await expect(page.locator("#why-pending")).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// The till greys the menu once it knows a bill is open, so the edge refuses a line only when
// another device opened one in the instant before the tap. The edge's answer is stubbed with its
// own status and token for that instant.
test("a line refused because a bill is already open is taken back off, with no ghost", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    // The first line waits for the seat's answer before it is sent, and is shown sending until the
    // edge confirms it: only then is the refusal stubbed, or a slow seat sends the first line into
    // the stub too and both are refused.
    await expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0);
    await refusePost(page, "**/api/tables/*/lines", "BILL_ALREADY_OPEN");
    // A different dish, so the tap is a line add rather than raising the first (ADR-0321 decision 6).
    await page.locator("#menu-search").fill("iced");
    await page.locator('[data-step="onItem"]').first().click();
    await expect(page.getByText("A bill is already open for this order.")).toBeVisible();
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(1);
    await expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0);
    await expect(page.locator('[data-step="takePayment"]')).toBeEnabled();
  } finally {
    await edge.stop();
  }
});

test("a refused quantity goes back to what it was, with the refusal's sentence", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await refusePost(page, "**/api/lines/*/quantity", "ALREADY_FIRED");
    await page.locator('[data-step="setQuantity"]').first().click();
    await expect(page.getByText("Already sent to the kitchen", { exact: false })).toBeVisible();
    await expect(page.locator('[data-outcome="line-quantity"]').first()).toHaveText("1");
    await expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

test("a refused move brings the guests back to their table, with the refusal's sentence", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    const from = new URL(page.url()).pathname;
    await refusePost(page, "**/api/tables/*/transfer", "UNKNOWN_ORDER");
    await page.locator('[data-step="openMove"]').click();
    await page.locator('[data-step="moveTo"]').first().click();
    await page.waitForURL((url) => url.pathname === from);
    await expect(page.locator('[data-outcome="order-open"]')).toHaveText("Table 1");
    await expect(page.getByText("That item, order or bill has changed on another device", { exact: false })).toBeVisible();
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(1);
  } finally {
    await edge.stop();
  }
});

test("the edge's event arriving before its answer confirms the line once, never twice", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    // The event can confirm the line only on a link that is open when the table is seated and the
    // line added: the link retries on a back-off after its refusal before pairing, and what the
    // edge announces while it is down is never carried.
    await expect(page.getByText("Store connected")).toBeVisible();
    await seatTable(page);
    // The edge makes the line and the live link carries its event at once; the answer is held
    // until the event has confirmed the line.
    const held = await holdPost(page, "**/api/tables/*/lines", { reachEdge: true });
    await page.locator('[data-step="onItem"]').first().click();
    await held.sent;
    // Confirmed by the event, with the edge's figure, while the answer is still held.
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(1);
    await expect(page.locator('[data-outcome="line-sending"]')).toHaveCount(0);
    held.release();
    // And once the answer lands, still the one line.
    await expect(page.locator('[data-step="takePayment"]')).toBeEnabled();
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(1);
  } finally {
    await edge.stop();
  }
});

// The store server says whether other accounts on its computer can read the store's data
// (ADR-0174), and the setup screen warns where they can. The example store has no cloud, so the
// standing it would answer is stubbed with each value.
test("the setup screen warns when other accounts on the computer can read the store's data", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    let access = "STATE_ACCESS_TOO_OPEN";
    await page.route("**/api/activation", (route) =>
      route.fulfill({ json: { activated: false, state_access: access } }),
    );
    await page.goto(`${edge.baseURL}/setup`);
    const warning = page.locator('[data-outcome="state-too-open"]');
    await expect(warning).toHaveText(
      "Other accounts on this computer can read this store's data. Run the store server's installer again on this computer, as an administrator, to close it.",
    );
    await expect(page.locator("input").first()).toBeVisible();

    access = "STATE_ACCESS_OK";
    await page.reload();
    await expect(page.locator("input").first()).toBeVisible();
    await expect(warning).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

test("every flow is replayed except the ones that say why they cannot be", () => {
  expect(skipped.map((declared) => declared.task).sort()).toEqual(
    [
      "Close another till's drawer over or short, giving a reason",
      "Close the shift over or short, giving a reason",
      "Close two counted drawers together",
      "Count another till's drawer, blind",
      "Enter a record of the store's own kind, such as a reservation",
      "Open the cash drawer without a sale",
      "Settle a dine-in table in cash, typing the amount handed over",
      "Start another till's drawer",
      "Start two tills' drawers at once",
      "Take money off a bill",
      "Void a bill before it settles",
      "Void a line the kitchen has already been given",
      "Void a paid bill from today's bills",
      "Waive a fee on a bill",
    ].sort(),
  );
  for (const declared of skipped) {
    expect(declared.unreplayable, `"${declared.task}" must say why it cannot be replayed`).toMatch(
      /\S/,
    );
  }
  expect(replayed.length + skipped.length).toBe(TASKS.length);
});

// Every route the till declares opens its own screen, and a path it does not declare opens none.
// Each screen is recognised by something only it draws on a fresh store, so a route pointed at the
// wrong screen fails here as surely as a route that went missing.
const SCREEN_TITLES = JSON.parse(
  readFileSync(new URL("../src/i18n/en.json", import.meta.url), "utf8"),
);
const ROUTED_SCREENS = [
  { path: "/", shows: '[data-outcome="floor"]' },
  {
    path: "/table/t1",
    shows: '[data-outcome="order-open"] >> nth=0',
    also: '[data-step="releaseTable"]',
  },
  { path: "/table/t1/pay", shows: '[data-step="splitEvenly"] >> nth=0' },
  { path: "/kds", shows: '[data-outcome="board-clear"]' },
  { path: "/expo", shows: '[data-outcome="pass-clear"]' },
  { path: "/counter", shows: '[data-outcome="counter"]' },
  {
    path: "/order/o1",
    shows: '[data-outcome="order-open"] >> nth=0',
    also: '[data-step="takePayment"]',
  },
  { path: "/guests", title: "confirm.title" },
  { path: "/today", shows: '[data-outcome="today-takings"]' },
  { path: "/records", title: "records.title" },
  { path: "/shift", shows: '[data-step="openShift"]' },
  { path: "/devices", shows: '[data-outcome="till"]' },
  { path: "/setup", title: "setup.title" },
];

test("every route the till declares opens its own screen, and an undeclared one opens none", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await page.goto(`${edge.baseURL}/pair`);
    await expect(page.locator("#pair-submit")).toBeVisible();
    await pair(page, edge);
    await expect(page.locator('[data-step="submit"]')).toBeVisible();
    await signIn(page, edge);
    for (const screen of ROUTED_SCREENS) {
      await page.goto(`${edge.baseURL}${screen.path}`);
      await expect(page, `${screen.path} stays where it is`).toHaveURL(
        (url) => url.pathname === screen.path,
      );
      const main = page.locator("main");
      if (screen.title !== undefined) {
        await expect(main.locator("h1"), screen.path).toHaveText(SCREEN_TITLES[screen.title]);
      } else {
        await expect(main.locator(screen.shows), screen.path).toBeVisible();
      }
      if (screen.also !== undefined) {
        await expect(main.locator(screen.also), screen.path).toBeVisible();
      }
    }
    await page.goto(`${edge.baseURL}/no-such-screen`);
    await expect(page.locator("main")).toBeEmpty();
  } finally {
    await edge.stop();
  }
});

// Paint first for money (ADR-0196, ADR-0204). A settle shows its pending screen at once, with the
// amount the edge confirmed and no change, no receipt and no way to pay again; the edge decides.
test("a settle shows its pending screen at once, with no change until the edge commits", async ({ page }) => {
  const edge = await startEdge();
  try {
    // One note larger than the sale, so the settle owes change.
    await page.route("**/api/locale", async (route) => {
      const response = await fetchWhole(route);
      const body = await response.json();
      await route.fulfill({ response, json: { ...body, cash_denominations: [500_000] } });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    const settle = await holdPost(page, "**/api/bills/*/settle", { reachEdge: true });
    await page.locator('[data-step="setTender"]').first().click();
    await page.locator('[data-step="payCash"]').click();
    const pending = page.locator('[data-outcome="settle-pending"]');
    await expect(pending).toBeVisible();
    await expect(page.locator('[data-outcome="change-due"]')).toHaveCount(0);
    await expect(page.locator('[data-step="printAgain"]')).toHaveCount(0);
    await expect(page.locator('[data-step="payCash"]')).toHaveCount(0);
    await settle.sent;
    settle.release();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.locator('[data-outcome="change-due"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// Safeguard 3: a settle the edge refuses rolls the screen back to the pad, says why in place, and
// takes no tap on a tender until the cashier dismisses it. The tender chosen is still chosen.
test("a refused settle rolls back to the pad with the refusal, which must be dismissed", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    await refusePost(page, "**/api/bills/*/settle", "PAYMENTS_DO_NOT_SUM_TO_TOTAL");
    await page.locator('[data-step="payExact"]').click();
    const refusal = page.locator('[data-outcome="money-refused"]');
    await expect(refusal).toBeVisible();
    await expect(page.getByRole("alertdialog")).toBeVisible();
    await expect(page.locator('[data-step="payCash"]')).toBeDisabled();
    await expect(page.locator('[data-outcome="settled"]')).toHaveCount(0);
    await page.locator('[data-step="dismissRefusal"]').click();
    await expect(refusal).toHaveCount(0);
    await expect(page.locator('[data-step="payCash"]')).toBeEnabled();
  } finally {
    await edge.stop();
  }
});

// ADR-0354: a settle the edge committed but whose answer never reached the till is not rolled
// back. The till sends it again with its key, and the edge gives the first answer: its own receipt number.
test("a settle whose answer is lost is sent again under its key, and settles once", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    const sent = await loseAnswer(page, "**/api/bills/*/settle");
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settle-pending"]')).toContainText("Checking with the store server");
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expect(page.locator('[data-outcome="money-refused"]')).toHaveCount(0);
    await expectSentAgain(sent);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// ADR-0354 for the drawer's own shift: the till shows the count the edge's answer names, never the one
// it typed. The edge here records 90,000₫ for a count typed as 100,000₫. The close's answer is lost
// too, and the closed card shows the edge's figures.
test("a count and a close whose answers are lost show the edge's count, not the till's", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    const change = (body) => ({ ...body, counted_minor: 90000 });
    await loseAnswer(page, "**/api/shifts/*/count", { change });
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("100000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="count-pending"]')).toContainText("Checking with the store server");
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();

    await loseAnswer(page, "**/api/shifts/*/close");
    await page.locator('[data-step="closeShift"]').click();
    const closed = page.locator('[data-outcome="shift-closed"]');
    await expect(closed).toContainText("Counted VND 90,000");
    await expect(closed).toContainText("-VND 10,000");
    await expect(closed).not.toContainText("Counted VND 100,000");
    await expect(page.locator('[data-outcome="money-refused"]')).toHaveCount(0);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// ADR-0354: a close that never reached the edge is sent again, and only then closes the shift.
test("a close that never reached the store server is sent again, and closes", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("100000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();
    const sent = await loseAnswer(page, "**/api/shifts/*/close", { reaches: false });
    await page.locator('[data-step="closeShift"]').click();
    await expect(page.locator('[data-outcome="close-pending"]')).toBeVisible();
    await expect(page.locator('[data-outcome="shift-closed"]')).toBeVisible();
    await expectSentAgain(sent);
  } finally {
    await edge.stop();
  }
});

// ADR-0204 for an opening: committed with its answer lost, the till finds the shift open.
test("an opening whose answer is lost is checked, and the shift shows open", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/shift");
    await page.route("**/api/shifts", async (route) => {
      if (route.request().method() !== "POST") {
        await route.continue();
        return;
      }
      await route.fetch();
      await route.abort("connectionreset");
    });
    await page.locator("#float").fill("100000");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="open-pending"]')).toBeVisible();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
    await expect(page.locator('[data-outcome="money-refused"]')).toHaveCount(0);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// SHIFT_ALREADY_OPEN at the edge (ADR-0196 safeguard 3), from the real edge: another screen opens
// the drawer's shift while this till's link is held, so this till still offers **Open shift**, and
// the edge refuses it with its own sentence. The till's own check, which refuses an open while it
// holds a shift, is `unit/shift-acts.test.ts`'s: the screen hides **Open shift** once it does.
test("a shift opened elsewhere first is refused by the store server, saying why", async ({ context }) => {
  const edge = await startEdge();
  try {
    const till = await context.newPage();
    let release = () => {};
    const held = new Promise((resolve) => {
      release = resolve;
    });
    await pair(till, edge);
    await signIn(till, edge);
    await navigateTo(till, "/shift");
    await expect(till.locator('[data-step="openShift"]')).toBeVisible();
    await till.routeWebSocket(
      (url) => url.pathname === "/ws",
      async (socket) => {
        await held;
        socket.connectToServer();
      },
    );
    await till.reload();
    await expect(till.locator('[data-step="openShift"]')).toBeVisible();

    const other = await context.newPage();
    await other.goto(`${edge.baseURL}/`);
    await openShift(other);

    await till.locator("#float").fill("100000");
    await till.locator('[data-step="openShift"]').click();
    await expect(till.locator('[data-outcome="money-refused"]')).toContainText(
      "A shift is already open. Count and close it first.",
    );
    release();
  } finally {
    await edge.stop();
  }
});

// COUNT_DOES_NOT_ADD_UP at the edge. The real edge cannot be made to refuse it from this screen:
// the count field always sends notes that come to the total. So the edge's refusal is substituted
// here, to replay how the till shows it; the till's own check is `unit/shift-acts.test.ts`'s.
test("a count the store server refuses as not adding up says why and stays open", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    await refusePost(page, "**/api/shifts/*/count", "COUNT_DOES_NOT_ADD_UP");
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("100000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="money-refused"]')).toContainText(
      "The notes counted do not add up to the amount.",
    );
    await page.locator('[data-step="dismissRefusal"]').click();
    await expect(page.locator('[data-outcome="shift-open"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// ADR-0354: a paid out whose answer is lost is sent again, and the shift counts it once.
test("a paid out whose answer is lost is sent again under its key, and recorded once", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    const sent = await loseAnswer(page, "**/api/shifts/*/paid-out");
    await page.locator("#movement-amount").fill("20000");
    await page.locator('[data-step="askPaidOut"]').click();
    await page.locator('[data-step="movementReason"]').first().click();
    await expect(page.locator('[data-outcome="paid-out-pending"]')).toContainText("Checking with the store server");
    await expect(page.locator('[data-outcome="cash-moved"]')).toHaveText("Paid out VND 20,000.");
    await expect(page.locator('[data-outcome="cash-totals"]')).toContainText("VND 20,000");
    await expect(page.locator('[data-outcome="money-refused"]')).toHaveCount(0);
    await expectSentAgain(sent);
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// ADR-0354: a drop to the safe that never reached the edge is sent again.
test("a drop that never reached the store server is sent again, and recorded once", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    const sent = await loseAnswer(page, "**/api/shifts/*/safe-drop", { reaches: false });
    await page.getByRole("button", { name: "Drop to safe" }).click();
    await page.locator("#drop-amount").fill("50000");
    await page.locator('[data-step="dropToSafe"]').click();
    await expect(page.locator('[data-outcome="safe-drop-pending"]')).toBeVisible();
    await expect(page.locator('[data-outcome="cash-dropped"]')).toHaveText("Dropped to safe VND 50,000");
    await expectSentAgain(sent);
  } finally {
    await edge.stop();
  }
});

// ADR-0354: the drawer opened without a sale changes nothing a read can show, so with no answer the till
// sends it again under its key, and the edge opens it once.
test("a drawer opening whose answer is lost is sent again under its key, and opens once", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    const sent = await loseAnswer(page, "**/api/drawer/open");
    await page.locator('[data-step="askOpenDrawer"]').click();
    await page.locator("#no-sale-approver-code").fill(edge.staffCode);
    await page.locator("#no-sale-approver-pin").fill(edge.staffPin);
    await page.locator('[data-step="drawerReason"]').first().click();
    await expect(page.locator('[data-outcome="drawer-opened"]')).toBeVisible();
    await expect(page.locator('[data-outcome="money-refused"]')).toHaveCount(0);
    await expectSentAgain(sent);
  } finally {
    await edge.stop();
  }
});

// DRAWER_COUNTED for a paid bill's void, at the edge only: the cash would go back out of a drawer
// already counted, whose count is a snapshot. The till has no check of its own for it yet, because
// the action catalogue does not list this refusal for `billing.bill.void_settled` (a pos-proto
// change, waiting for the ADR-0191 follow-up).
test("a paid bill's void out of a counted drawer is refused by the store server, saying why", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    await navigateTo(page, "/");
    await aSettledTable(page);
    await navigateTo(page, "/shift");
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("100000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();

    await navigateTo(page, "/today");
    await page.locator('[data-step="chooseBill"]').click();
    await page.locator('[data-step="askVoidPaidBill"]').click();
    await page.locator("#void-paid-bill-approver-code").fill(edge.staffCode);
    await page.locator("#void-paid-bill-approver-pin").fill(edge.staffPin);
    const answered = page.waitForResponse(
      (response) => response.url().endsWith("/void_settled") && response.request().method() === "POST",
    );
    await page.locator('[data-step="voidPaidBillReason"]').first().click();
    const answer = await answered;
    expect(answer.status()).toBe(409);
    expect(answer.headers()["pos-error-reason"]).toBe("DRAWER_COUNTED");
    await expect(page.locator('[data-outcome="money-refused"]')).toContainText("This drawer is being closed.");
    await expect(page.locator('[data-outcome="paid-bill-voided"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// ADR-0250: a paid bill whose e-invoice was issued is refused at the till; where the store's route
// sends it to HQ, the manager asks HQ from the same panel, with the reason and PIN the void was tried
// with, and nothing is voided. The store server's answers are stubbed: this store issues no invoice.
test("a manager asks HQ to correct a paid bill whose invoice was issued, and nothing is voided", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    // The store lets a manager ask, which its menu says.
    await page.route(/\/api\/menu(\?|$)/, async (route) => {
      const response = await fetchWhole(route);
      await route.fulfill({ response, json: { ...(await response.json()), may_ask_hq_correction: true } });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    await navigateTo(page, "/");
    await aSettledTable(page);
    await page.route("**/api/bills/*/void_settled", (route) =>
      route.fulfill({
        status: 409,
        headers: { "pos-error-reason": "E_INVOICE_ISSUED", "content-type": "text/plain" },
        body: "the bill's e-invoice was issued",
      }),
    );
    let asked = null;
    await page.route("**/api/bills/*/correction_request", (route) => {
      asked = route.request().postDataJSON();
      return route.fulfill({
        status: 200,
        contentType: "application/json",
        body: JSON.stringify({
          bill_id: route.request().url().split("/").at(-2),
          amount: { currency_code: "VND", amount_minor: 165000 },
          kind: "EINVOICE_KIND_ADJUSTMENT",
          requested_time: 1795564800000,
        }),
      });
    });

    await navigateTo(page, "/today");
    await page.locator('[data-step="chooseBill"]').click();
    await page.locator('[data-step="askVoidPaidBill"]').click();
    await page.locator("#void-paid-bill-approver-code").fill(edge.staffCode);
    await page.locator("#void-paid-bill-approver-pin").fill(edge.staffPin);
    await page.locator('[data-step="voidPaidBillReason"]').first().click();
    await expect(page.locator('[data-outcome="money-refused"]')).toContainText("HQ corrects it");
    await page.locator('[data-step="askHqToCorrect"]').click();
    await expect(page.locator('[data-outcome="asked-hq"]')).toContainText("Asked HQ to correct");
    expect(asked?.reason_code_id).toBeTruthy();
    expect(asked?.approver_code).toBe(edge.staffCode);
    await expect(page.locator('[data-outcome="paid-bill-voided"]')).toHaveCount(0);
    await page.unroute("**/api/bills/*/void_settled");
    await page.unroute("**/api/bills/*/correction_request");
  } finally {
    await edge.stop();
  }
});

// ADR-0390 decision 3: while no country's rules act, every screen says so, with what to do. The edge's own
// standing is tested in `crates/pos-edge/tests/store_country.rs`; the till's reading of it is substituted.
test("a store whose country's rules do not act says so on every screen", async ({ page }) => {
  const edge = await startEdge();
  try {
    let standing = "COUNTRY_NONE";
    await page.route(/\/api\/menu(\?|$)/, async (route) => {
      const response = await fetchWhole(route);
      await route.fulfill({ response, json: { ...(await response.json()), country_standing: standing } });
    });
    await pair(page, edge);
    await signIn(page, edge);
    const notice = page.locator('[data-outcome="country-notice"]');
    for (const path of ["/", "/counter", "/shift"]) {
      await navigateTo(page, path);
      await expect(notice).toContainText("opens no bill until HQ chooses the country");
    }
    standing = "COUNTRY_NOT_CARRIED";
    await page.reload();
    await expect(notice).toContainText("Selling goes on");
    standing = "COUNTRY_ACTING";
    await page.reload();
    await expect(page.getByRole("link", { name: "Shift" })).toBeVisible();
    await expect(notice).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// The default, HQ only: the till says where HQ corrects the bill and offers no request it would refuse.
test("a paid bill whose invoice was issued offers no request where only HQ corrects it", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    await navigateTo(page, "/");
    await aSettledTable(page);
    await page.route("**/api/bills/*/void_settled", (route) =>
      route.fulfill({ status: 409, headers: { "pos-error-reason": "E_INVOICE_ISSUED" }, body: "the bill's e-invoice was issued" }),
    );
    await navigateTo(page, "/today");
    await page.locator('[data-step="chooseBill"]').click();
    await page.locator('[data-step="askVoidPaidBill"]').click();
    await page.locator("#void-paid-bill-approver-code").fill(edge.staffCode);
    await page.locator("#void-paid-bill-approver-pin").fill(edge.staffPin);
    await page.locator('[data-step="voidPaidBillReason"]').first().click();
    await expect(page.locator('[data-outcome="money-refused"]')).toContainText("E-invoices screen");
    await expect(page.locator('[data-step="askHqToCorrect"]')).toHaveCount(0);
    await page.unroute("**/api/bills/*/void_settled");
  } finally {
    await edge.stop();
  }
});

/** Has the edge refuse the first POST on `pattern` as it does a bill whose tax rates have changed. */
async function changeRatesOnce(page, pattern) {
  let refused = false;
  await page.route(pattern, async (route) => {
    if (refused || route.request().method() !== "POST") {
      await route.fallback();
      return;
    }
    refused = true;
    await route.fulfill({ status: 409, headers: { "pos-error-reason": "BILL_RATES_CHANGED" }, body: "the tax rates have changed" });
  });
}

// ADR-0355 decision 6: a rate that changed since the bill opened is taken with one tap, and only then is
// the bill paid. The refusal is substituted; taking the rates and paying are the real edge's.
test("a bill whose tax rates changed takes the new ones, then its payment", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    await changeRatesOnce(page, "**/api/bills/*/settle");
    await page.locator('[data-step="payExact"]').click();
    const prompt = page.locator('[data-outcome="rates-changed"]');
    await expect(prompt).toContainText("show the guest the new total");
    const retaxed = page.waitForResponse((response) => response.url().endsWith("/retax"));
    await page.locator('[data-step="retaxBill"]').click();
    expect((await retaxed).status()).toBe(200);
    await expect(prompt).toHaveCount(0);
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// ADR-0354: a settle that never reached the edge is sent again: the payment is taken once.
test("a settle that never reached the store server is sent again, and settles once", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    const sent = await loseAnswer(page, "**/api/bills/*/settle", { reaches: false });
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settle-pending"]')).toBeVisible();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();
    await expectSentAgain(sent);
  } finally {
    await edge.stop();
  }
});

// Safeguard 2, replayed both ways (ADR-0196): cash into a drawer already counted is refused by the
// till before anything is sent, and the edge refuses the same settle with the same token.
test("cash into a counted drawer is refused before sending, and the edge refuses it the same way", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    await navigateTo(page, "/");
    await seatTable(page);
    await addItem(page);
    await sendOrder(page);
    await navigateTo(page, "/shift");
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("100000");
    await page.locator('[data-step="countShift"]').click();
    await expect(page.locator('[data-outcome="shift-counted"]')).toBeVisible();
    await page.goBack();
    let billId = null;
    page.on("request", (request) => {
      const read = /\/api\/bills\/([^/]+)\/check$/.exec(new URL(request.url()).pathname);
      if (read !== null) {
        billId = read[1];
      }
    });
    await page.locator('[data-step="takePayment"]').click();
    let settles = 0;
    page.on("request", (request) => {
      if (request.method() === "POST" && /\/api\/bills\/[^/]+\/settle$/.test(request.url())) {
        settles += 1;
      }
    });
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="money-refused"]')).toContainText("This drawer is being closed");
    await expect(page.locator('[data-outcome="settle-pending"]')).toHaveCount(0);
    expect(settles).toBe(0);

    // The same settle, straight at the edge: refused with the token the till predicted.
    await expect.poll(() => billId).not.toBeNull();
    const answer = await page.evaluate(async (id) => {
      const headers = {
        authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}`,
        "content-type": "application/json",
      };
      const check = await fetch(`/api/bills/${id}/check`, { headers }).then((response) => response.json());
      const due = check.total_due;
      const response = await fetch(`/api/bills/${id}/settle`, {
        method: "POST",
        headers: { ...headers, "idempotency-key": crypto.randomUUID() },
        body: JSON.stringify({
          payments: [{ method: "PAYMENT_METHOD_CASH", tendered: due, applied_to_bill: due }],
        }),
      });
      return { status: response.status, reason: response.headers.get("pos-error-reason") };
    }, billId);
    expect(answer).toEqual({ status: 409, reason: "DRAWER_COUNTED" });
    // The answer lost on purpose is fetched from the edge first: wait for it before the edge stops.
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

/**
 * Loses the first answer to a POST on `pattern`: after the edge did it, or with `reaches: false` before the
 * edge heard of it. `change` rewrites the body that goes. Answers the key of each send.
 */
async function loseAnswer(page, pattern, { reaches = true, change = (body) => body } = {}) {
  const keys = [];
  await page.route(pattern, async (route) => {
    if (route.request().method() !== "POST") {
      await route.fallback();
      return;
    }
    keys.push(route.request().headers()["idempotency-key"]);
    const body = route.request().postDataJSON();
    const sent = body === null ? {} : { postData: JSON.stringify(change(body)) };
    if (keys.length > 1) {
      await route.continue(sent);
      return;
    }
    if (reaches) {
      await route.fetch(sent);
    }
    await route.abort("connectionreset");
  });
  return keys;
}

/** The act went out once more, under the key it first had (ADR-0354). */
async function expectSentAgain(keys) {
  await expect.poll(() => keys.length).toBe(2);
  expect(keys[0]).toMatch(/^[0-9a-f]{32}/);
  expect(keys[1]).toBe(keys[0]);
}

/**
 * Every answer to `pattern`'s POSTs is lost until `answer()`: each request reaches the edge, or with
 * `reaches: false` none does until then. `keys` are the keys sent.
 */
async function loseEveryAnswer(page, pattern, { reaches = true } = {}) {
  const keys = [];
  let answering = false;
  await page.route(pattern, async (route) => {
    if (route.request().method() !== "POST") return route.fallback();
    keys.push(route.request().headers()["idempotency-key"]);
    if (answering) return route.continue();
    if (reaches) await route.fetch().catch(() => undefined);
    return route.abort("connectionreset");
  });
  return { keys, answer: () => (answering = true) };
}

/** Leaves for Today by the bar and comes back, in the same page: the screen left is closed and opened again. */
async function leaveAndComeBack(page) {
  const where = new URL(page.url()).pathname;
  await navigateTo(page, "/today");
  await page.goBack();
  await expect.poll(() => new URL(page.url()).pathname).toBe(where);
}

/** A table with one dish sent, on its pay screen. */
async function onThePayScreen(page, edge) {
  await pair(page, edge);
  await signIn(page, edge);
  await seatTable(page);
  await addItem(page);
  await sendThenTakePayment(page);
  await expect(page.locator('[data-step="payExact"]')).toBeEnabled();
}

// A store server that fails is not a wrong PIN, and a sign-out it did not make leaves the till signed in:
// each is said, and the next try goes through.
test("a failure at sign-in is not a wrong PIN, and a sign-out that failed says so", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    let failing = true;
    const fail = (route) => (failing ? route.fulfill({ status: 503, body: "could not record the sign-in" }) : route.continue());
    await page.route("**/api/session/sign-in", fail);
    await page.route("**/api/session/sign-out", fail);
    await page.locator("#signin-code").fill(edge.staffCode);
    await page.locator("#signin-pin").fill(edge.staffPin);
    await page.locator('[data-step="submit"]').click();
    await expect(page.getByRole("alert")).toContainText("Something went wrong on the POS Store Server");
    failing = false;
    await signIn(page, edge);

    failing = true;
    await page.getByRole("button", { name: "Sign out" }).click();
    await expect(page.locator('[data-outcome="sign-out-failed"]')).toContainText("may still be signed in");
    await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
    failing = false;
    await page.getByRole("button", { name: "Sign out" }).click();
    await expect(page).toHaveURL(/\/signin$/);
  } finally {
    await edge.stop();
  }
});

// ADR-0204: a screen left with a settle unanswered and opened again settles it, and the change is what
// the cashier's own tender is owed, though the screen that took it is gone.
test("a settle picked up after leaving the screen says the change the guest is owed", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.route("**/api/locale", async (route) => {
      const response = await fetchWhole(route);
      const body = await response.json();
      await route.fulfill({ response, json: { ...body, cash_denominations: [500_000] } });
    });
    await onThePayScreen(page, edge);
    const lost = await loseEveryAnswer(page, "**/api/bills/*/settle", { reaches: false });
    await page.locator('[data-step="setTender"]').first().click();
    await page.locator('[data-step="payCash"]').click();
    await expect(page.locator('[data-outcome="settle-pending"]')).toContainText("Checking with the store server");
    await leaveAndComeBack(page);
    await expect(page.locator('[data-outcome="settle-pending"]')).toBeVisible();
    lost.answer();
    await expect(page.locator('[data-outcome="change-due"]')).toBeVisible();
    await expect(page.locator('[data-outcome="change-due"]')).toContainText(/[1-9]/);
    expect(new Set(lost.keys).size).toBe(1);
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// ADR-0204: a discount or a comp with no answer holds the bill's payment, so payment says what it waits
// for, and the pay screen opened again picks the act up and settles it.
for (const act of [
  {
    name: "discount",
    route: "**/api/bills/*/discount",
    ask: async (page, edge) => {
      await page.locator('[data-step="askDiscount"]').click();
      await page.locator("#discount-amount").fill("10000");
      await approveIn(page, edge, "discount");
      await page.locator('[data-step="discountReason"]').first().click();
    },
    said: "the discount",
  },
  {
    name: "comp",
    route: "**/api/bills/*/comp",
    ask: async (page, edge) => {
      await page.locator('[data-step="askComp"]').click();
      await page.locator('[data-step="compLine"]').first().click();
      await approveIn(page, edge, "comp");
      await page.locator('[data-step="compReason"]').first().click();
    },
    said: "the item given away",
  },
]) {
  test(`a ${act.name} with no answer says it holds payment, and is picked up when the screen opens again`, async ({ page }) => {
    const edge = await startEdge();
    try {
      await onThePayScreen(page, edge);
      const settles = [];
      page.on("request", (request) => request.url().endsWith("/settle") && settles.push(request.url()));
      const lost = await loseEveryAnswer(page, act.route);
      await act.ask(page, edge);
      const pending = page.locator(`[data-outcome="${act.name}-pending"]`);
      await expect(pending).toContainText("Checking with the store server");
      await page.keyboard.press("Escape");
      await expect(pending).toHaveCount(0);

      await page.locator('[data-step="payExact"]').click();
      const refusal = page.locator('[data-outcome="money-refused"]');
      await expect(refusal).toContainText(`has not answered yet about ${act.said}`);
      expect(settles).toEqual([]);

      await leaveAndComeBack(page);
      await expect(pending).toBeVisible();
      lost.answer();
      await expect(pending).toHaveCount(0);
      await expect(page.locator(`[data-outcome="${act.name}-panel"]`)).toHaveCount(0);
      await expect(refusal).toHaveCount(0);
      if (act.name === "comp") await expect(page.locator('[data-outcome="line-comped"]')).toBeVisible();
      expect(new Set(lost.keys).size).toBe(1);
      await page.unrouteAll({ behavior: "wait" });
    } finally {
      await edge.stop();
    }
  });
}

// ADR-0204 for a price: the order screen left and opened again picks up a price with no answer.
test("a new price with no answer is picked up when the order opens again", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    const lost = await loseEveryAnswer(page, "**/api/lines/*/price", { reaches: false });
    await page.getByRole("button", { name: /^More for / }).first().click();
    await page.locator('[data-step="askReprice"]').first().click();
    const keypad = page.locator('[data-step="repriceKeypad"]');
    for (const digit of "50000") await keypad.getByRole("button", { name: digit, exact: true }).click();
    await approveIn(page, edge, "reprice");
    await page.locator('[data-step="repriceReason"]').first().click();
    const pending = page.locator('[data-outcome="reprice-pending"]');
    await expect(pending).toContainText("Checking with the store server");
    await leaveAndComeBack(page);
    await expect(pending).toBeVisible();
    lost.answer();
    await expect(page.locator('[data-outcome="reprice-panel"]')).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-added"]').first()).toContainText("VND 50,000");
    expect(new Set(lost.keys).size).toBe(1);
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// ADR-0204 for a paid bill's void: Today left and opened again finds it, and says the edge's figures.
test("a paid bill's void with no answer is picked up when the bill is chosen again", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aSettledTable(page);
    await navigateTo(page, "/today");
    const lost = await loseEveryAnswer(page, "**/api/bills/*/void_settled", { reaches: false });
    await page.locator('[data-step="chooseBill"]').click();
    await page.locator('[data-step="askVoidPaidBill"]').click();
    await approveIn(page, edge, "void-paid-bill");
    await page.locator('[data-step="voidPaidBillReason"]').first().click();
    const pending = page.locator('[data-outcome="void-pending"]');
    await expect(pending).toContainText("Checking with the store server");
    await navigateTo(page, "/");
    await navigateTo(page, "/today");
    await page.locator('[data-step="chooseBill"]').click();
    await expect(pending).toBeVisible();
    lost.answer();
    await expect(page.locator('[data-outcome="paid-bill-voided"]')).toBeVisible();
    expect(new Set(lost.keys).size).toBe(1);
    await page.unrouteAll({ behavior: "wait" });
  } finally {
    await edge.stop();
  }
});

// The sign-in lapses while the drawer's opening is unanswered: the edge turns the request away at its
// door, which says nothing of the drawer. The till waits for the PIN and then asks again under the key.
test("an act sent again after the sign-in lapsed waits for the PIN, and then has its answer", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await openShift(page);
    const keys = [];
    let lapsed = false;
    await page.route("**/api/drawer/open", async (route) => {
      keys.push(route.request().headers()["idempotency-key"]);
      if (keys.length > 1) return route.continue();
      await route.fetch();
      // Signed out on the store server, as its idle window does (ADR-0091).
      const { authorization } = route.request().headers();
      await page.request.post(`${edge.baseURL}/api/session/sign-out`, { headers: { authorization } });
      lapsed = true;
      return route.abort("connectionreset");
    });
    await page.locator('[data-step="askOpenDrawer"]').click();
    await approveIn(page, edge, "no-sale");
    await page.locator('[data-step="drawerReason"]').first().click();
    await expect(page.locator('[data-outcome="locked"]')).toBeVisible();
    expect(lapsed).toBe(true);
    await expect(page.locator('[data-outcome="money-refused"]')).toHaveCount(0);
    await page.locator("#lock-pin").fill(edge.staffPin);
    await page.locator("#lock-submit").click();
    await expect(page.locator('[data-outcome="drawer-opened"]')).toBeVisible();
    await expect(page.locator('[data-outcome="money-refused"]')).toHaveCount(0);
    expect(new Set(keys).size).toBe(1);
  } finally {
    await edge.stop();
  }
});

/** Opens the pay screen's void panel with the manager's badge and PIN typed. */
async function openVoidPanel(page, edge) {
  await page.locator('[data-step="askVoidBill"]').click();
  await page.locator("#void-bill-approver-code").fill(edge.staffCode);
  await page.locator("#void-bill-approver-pin").fill(edge.staffPin);
}

// ADR-0196 safeguard 3 for a bill's void: the edge's refusal keeps the panel and the manager's
// fields, says why in place, and takes no reason until it is dismissed.
test("a refused void keeps the panel and its refusal must be dismissed", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    await refusePost(page, "**/api/bills/*/void", "VOID_REASON_NOT_VALID");
    await openVoidPanel(page, edge);
    await page.locator('[data-step="voidBillReason"]').first().click();
    await expect(page.locator('[data-outcome="money-refused"]')).toBeVisible();
    // Said in the void's sheet, at its reasons, not under it where a modal leaves it unreadable.
    await expect(page.locator('[data-outcome="void-bill-sheet"] [data-outcome="money-refused"]')).toBeVisible();
    await expect(page.locator('[data-outcome="bill-voided"]')).toHaveCount(0);
    await expect(page.locator("#void-bill-approver-code")).toHaveValue(edge.staffCode);
    await page.locator('[data-step="dismissRefusal"]').click();
    await expect(page.locator('[data-outcome="money-refused"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// ADR-0354: a bill's void committed at the edge with its answer lost is never rolled back to an open bill.
test("a void whose answer is lost is sent again under its key, and voids once", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await sendThenTakePayment(page);
    const sent = await loseAnswer(page, "**/api/bills/*/void");
    await openVoidPanel(page, edge);
    await page.locator('[data-step="voidBillReason"]').first().click();
    await expect(page.locator('[data-outcome="void-pending"]')).toBeVisible();
    await expect(page.locator('[data-outcome="bill-voided"]')).toBeVisible();
    await expect(page.locator('[data-outcome="money-refused"]')).toHaveCount(0);
    await expectSentAgain(sent);
  } finally {
    await edge.stop();
  }
});

// ADR-0354: a paid bill's void whose answer is lost is sent again, and says what to hand back.
test("a paid bill's void whose answer is lost shows the edge's own figures", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await aSettledTable(page);
    await navigateTo(page, "/today");
    await page.locator('[data-step="chooseBill"]').click();
    const sent = await loseAnswer(page, "**/api/bills/*/void_settled");
    await page.locator('[data-step="askVoidPaidBill"]').click();
    await page.locator("#void-paid-bill-approver-code").fill(edge.staffCode);
    await page.locator("#void-paid-bill-approver-pin").fill(edge.staffPin);
    await page.locator('[data-step="voidPaidBillReason"]').first().click();
    const outcome = page.locator('[data-outcome="paid-bill-voided"]');
    await expect(outcome).toContainText("in cash");
    await expectSentAgain(sent);
  } finally {
    await edge.stop();
  }
});

/** Opens the pay screen's discount panel with `amount` typed and a manager where one is asked. */
async function openDiscount(page, edge, amount) {
  await page.locator('[data-step="askDiscount"]').click();
  await page.locator("#discount-amount").fill(String(amount));
  const code = page.locator("#discount-approver-code");
  if ((await code.count()) > 0) {
    await code.fill(edge.staffCode);
    await page.locator("#discount-approver-pin").fill(edge.staffPin);
  }
}

/** Sends `body` to the edge as this device, and answers with the status and the refusal token. */
async function postAsTill(page, path, body) {
  return page.evaluate(
    async ([to, payload]) => {
      const response = await fetch(to, {
        method: "POST",
        headers: {
          authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}`,
          "content-type": "application/json",
          "idempotency-key": crypto.randomUUID(),
        },
        body: JSON.stringify(payload),
      });
      return { status: response.status, reason: response.headers.get("pos-error-reason") };
    },
    [path, body],
  );
}

/** Records the id of the bill the pay screen reads. */
function watchBillId(page) {
  const seen = { id: null };
  page.on("request", (request) => {
    const read = /\/api\/bills\/([^/]+)\/check$/.exec(new URL(request.url()).pathname);
    if (read !== null) seen.id = read[1];
  });
  return seen;
}

// Safeguard 2 both ways (ADR-0196): a discount larger than the bill is refused by the till before
// anything is sent, and the edge refuses the same discount with the same token.
test("a discount larger than the bill is refused before sending, and the edge refuses it the same way", async ({
  page,
}) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    const bill = watchBillId(page);
    await sendThenTakePayment(page);
    let discounts = 0;
    page.on("request", (request) => {
      if (request.method() === "POST" && request.url().endsWith("/discount")) discounts += 1;
    });
    await openDiscount(page, edge, 99_000_000);
    await page.locator('[data-step="discountReason"]').first().click();
    await expect(page.locator('[data-outcome="money-refused"]')).toBeVisible();
    expect(discounts).toBe(0);

    await expect.poll(() => bill.id).not.toBeNull();
    const reasons = await page.evaluate(() =>
      fetch("/api/reason-codes", {
        headers: { authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}` },
      }).then((response) => response.json()),
    );
    const reason = reasons.reasons.find((entry) =>
      entry.applies_to.includes("REASON_ACTION_DISCOUNT"),
    );
    const answer = await postAsTill(page, `/api/bills/${bill.id}/discount`, {
      amount: { currency_code: "VND", amount_minor: 99_000_000 },
      reason_code_id: reason.reason_code_id,
      approver_code: edge.staffCode,
      approver_pin: edge.staffPin,
    });
    expect(answer).toEqual({ status: 409, reason: "REDUCTION_EXCEEDS_BILL" });
  } finally {
    await edge.stop();
  }
});

/** What the store server answers a read of `path` with, asked as the till asks. */
function readAsTill(page, path) {
  return page.evaluate(async (from) => {
    const headers = { authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}` };
    return (await fetch(from, { headers })).json();
  }, path);
}

// Every other store here sells in đồng, whose amounts are the figures typed. In dollars the same three
// amounts are a hundred times the figure, and one mistake is a drawer or a bill out by a hundred.
test("in a store of two decimals, a float, a cash movement and a discount reach the store server as typed", async ({
  page,
}) => {
  const edge = await startEdge("dollars");
  try {
    const usd = (amount_minor) => ({ currency_code: "USD", amount_minor });
    const shift = () => readAsTill(page, "/api/shifts/current");
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/shift");
    // The store's own $200.00 is filled in as it would be typed.
    await expect(page.locator("#float")).toHaveValue("200");
    await page.locator("#float").fill("150");
    await page.locator('[data-step="openShift"]').click();
    await expect(page.locator('[data-outcome="shift-expected"]')).toHaveText("The drawer should hold $150.00.");
    expect((await shift()).opening_float).toEqual(usd(15_000));

    // A decimal is refused where it is typed, never read as another figure.
    await page.locator("#movement-amount").fill("20.50");
    await expect(page.locator('[data-step="askPaidIn"]')).toBeDisabled();
    await page.locator("#movement-amount").fill("20");
    await page.locator('[data-step="askPaidIn"]').click();
    await page.locator('[data-step="movementReason"]').first().click();
    await expect(page.locator('[data-outcome="cash-moved"]')).toBeVisible();
    await expect(page.locator('[data-outcome="cash-totals"]')).toContainText("$20.00");
    await page.locator("#movement-amount").fill("5");
    await page.locator('[data-step="askPaidOut"]').click();
    await page.locator('[data-step="movementReason"]').first().click();
    await expect(page.locator('[data-outcome="cash-totals"]')).toContainText("$5.00");
    await expect(page.locator('[data-outcome="shift-expected"]')).toHaveText("The drawer should hold $165.00.");
    const held = await shift();
    expect([held.paid_in_amount, held.paid_out_amount, held.expected_amount]).toEqual([usd(2_000), usd(500), usd(16_500)]);

    await navigateTo(page, "/");
    await seatTable(page);
    await addByName(page, "salad");
    const bill = watchBillId(page);
    await sendThenTakePayment(page);
    await expect.poll(() => bill.id).not.toBeNull();
    const before = await readAsTill(page, `/api/bills/${bill.id}/check`);
    expect(before.subtotal).toEqual(usd(89_000));
    await openDiscount(page, edge, 100);
    await page.locator('[data-step="discountReason"]').first().click();
    await expect(page.locator("#discount-amount")).toHaveCount(0);
    const after = await readAsTill(page, `/api/bills/${bill.id}/check`);
    expect(after.discount_total).toEqual(usd(10_000));
    // The salad at $890.00 less $100.00, and its 10% tax on what is left.
    expect(after.total_due).toEqual(usd(86_900));
    await expect(page.getByText("$869.00").first()).toBeVisible();
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();

    await navigateTo(page, "/shift");
    await expect(page.locator('[data-outcome="shift-expected"]')).toHaveText("The drawer should hold $1,034.00.");
    await pickShiftCard(page, "showCount");
    await page.locator("#count").fill("1034");
    await page.locator('[data-step="countShift"]').click();
    await page.locator('[data-step="closeShift"]').click();
    await expect(page.locator('[data-outcome="shift-closed"] .text-ok')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// ADR-0354: a discount committed at the edge with its answer lost is shown, never rolled back.
test("a discount whose answer is lost is sent again under its key, and given once", async ({ page }) => {
  const edge = await startEdge();
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    await addItem(page);
    await sendThenTakePayment(page);
    const sent = await loseAnswer(page, "**/api/bills/*/discount");
    await openDiscount(page, edge, 10_000);
    await page.locator('[data-step="discountReason"]').first().click();
    await expect(page.locator('[data-outcome="discount-pending"]')).toBeVisible();
    await expect(page.locator('[data-outcome="bill-discounted"]')).toBeVisible();
    await expect(page.locator('[data-outcome="money-refused"]')).toHaveCount(0);
    await expectSentAgain(sent);
  } finally {
    await edge.stop();
  }
});

// APPROVAL_REQUIRED both ways (ADR-0196 safeguard 2, ADR-0158 decision 4), on a store that asks a
// manager for voids: the till takes no reason until a manager's badge and PIN are typed, the edge
// refuses the same void without them, and with the manager's it goes through.
test("a void the store asks a manager for waits for one at the till, and the edge refuses it without", async ({
  page,
}) => {
  const edge = await startEdge("approvals");
  try {
    expect(edge.managerCode).toBeTruthy();
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addItem(page);
    const bill = watchBillId(page);
    await sendThenTakePayment(page);
    await page.locator('[data-step="askVoidBill"]').click();
    const reason = page.locator('[data-step="voidBillReason"]').first();
    await expect(page.locator("#void-bill-approver-code")).toBeVisible();
    await expect(reason).toBeDisabled();

    await expect.poll(() => bill.id).not.toBeNull();
    const reasons = await page.evaluate(() =>
      fetch("/api/reason-codes", {
        headers: { authorization: `Bearer ${localStorage.getItem("pos-edge.device-token")}` },
      }).then((response) => response.json()),
    );
    const voidReason = reasons.reasons.find((entry) =>
      entry.applies_to.includes("REASON_ACTION_VOID_BILL"),
    );
    const answer = await postAsTill(page, `/api/bills/${bill.id}/void`, {
      reason_code_id: voidReason.reason_code_id,
    });
    expect(answer).toEqual({ status: 403, reason: "APPROVAL_REQUIRED" });

    await page.locator("#void-bill-approver-code").fill(edge.managerCode);
    await page.locator("#void-bill-approver-pin").fill(edge.managerPin);
    await reason.click();
    await expect(page.locator('[data-outcome="bill-voided"]')).toBeVisible();
  } finally {
    await edge.stop();
  }
});

// A discount ceiling (ADR-0158), on the `approvals` store, whose employee may take up to 20,000₫ off
// alone: a discount within it goes through with no manager typed, and one above it waits for the
// manager's badge and PIN, which the till offers rather than demands.
test("a discount within the employee's ceiling needs nobody, and one above it waits for a manager", async ({
  page,
}) => {
  const edge = await startEdge("approvals");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addByName(page, "salad");
    await sendThenTakePayment(page);

    await page.locator('[data-step="askDiscount"]').click();
    await page.locator("#discount-amount").fill("20000");
    // The limit is said once, and says the manager approves more (step 0.7 of the UI plan): the
    // second sentence that repeated it is gone.
    await expect(page.locator('[data-outcome="discount-limit"]')).toHaveText("Your limit VND 20,000 · Left on this bill VND 20,000");
    await expect(page.getByText("A discount above your limit needs a manager's code and PIN.")).toHaveCount(0);
    await page.locator('[data-step="discountReason"]').first().click();
    await expect(page.locator("#discount-amount")).toHaveCount(0);

    // One above the ceiling waits for the manager before it is sent (ADR-0313): the reasons stay
    // shut until the manager's code and PIN are typed, so nothing reaches the store server.
    await page.locator('[data-step="askDiscount"]').click();
    await page.locator("#discount-amount").fill("20001");
    await expect(page.locator('[data-outcome="discount-limit"]')).toHaveCount(1);
    await expect(page.locator('[data-step="discountReason"]').first()).toBeDisabled();
  } finally {
    await edge.stop();
  }
});

// The ceiling bounds the sum of a bill's discounts (ADR-0325), on the `approvals` store, whose
// employee may take 20,000₫ off a bill alone, on every device class. A first discount of 15,000₫ goes
// through alone and leaves 5,000₫; a second of 10,000₫ would cross the ceiling, so the panel says what
// is left, asks for the manager before sending, and offers what is left instead. Taking it sends
// exactly 5,000₫, with no manager, and the bill's discounts come to the ceiling.
for (const device of [
  { name: "a phone", width: 390, height: 844 },
  { name: "a tablet upright", width: 820, height: 1180 },
  { name: "a terminal", width: 1366, height: 768 },
]) {
  test(`on ${device.name}, a second discount past the bill's ceiling offers what is left, and takes exactly that`, async ({
    page,
  }) => {
    const edge = await startEdge("approvals");
    try {
      await page.setViewportSize({ width: device.width, height: device.height });
      await pair(page, edge);
      await signIn(page, edge);
      await seatTable(page);
      await addByName(page, "salad");
      await sendThenTakePayment(page);
      const sent = [];
      page.on("request", (request) => {
        if (request.method() === "POST" && request.url().endsWith("/discount")) sent.push(request.postDataJSON());
      });
      const limit = page.locator('[data-outcome="discount-limit"]');
      const offer = page.locator('[data-outcome="discount-headroom"]');

      await page.locator('[data-step="askDiscount"]').click();
      await page.locator("#discount-amount").fill("15000");
      await expect(offer).toHaveCount(0);
      await page.locator('[data-step="discountReason"]').first().click();
      await expect(page.locator("#discount-amount")).toHaveCount(0);

      await page.locator('[data-step="askDiscount"]').click();
      await expect(limit).toHaveText("Your limit VND 20,000 · Left on this bill VND 5,000");
      await page.locator("#discount-amount").fill("10000");
      await expect(page.locator('[data-step="discountReason"]').first()).toBeDisabled();
      await expect(offer).toHaveText("Apply VND 5,000 instead");
      await offer.click();
      await expect(page.locator("#discount-amount")).toHaveValue("5000");
      await expect(offer).toHaveCount(0);
      await page.locator('[data-step="discountReason"]').first().click();
      await expect(page.locator("#discount-amount")).toHaveCount(0);

      expect(sent.map((body) => body.amount?.amount_minor)).toEqual([15000, 5000]);
      expect(sent.every((body) => body.approver_code === undefined)).toBe(true);
      await expect(page.locator('[data-outcome="bill-discounted"] span.tabular-nums').last()).toHaveText(/^\D*20,000\D*$/);

      // Nothing is left: every discount on this bill needs a manager, and nothing is offered.
      await page.locator('[data-step="askDiscount"]').click();
      await expect(limit).toHaveText("Every discount on this bill needs a manager.");
      await page.locator("#discount-amount").fill("1000");
      await expect(offer).toHaveCount(0);
      await expect(page.locator('[data-step="discountReason"]').first()).toBeDisabled();
    } finally {
      await edge.stop();
    }
  });
}

// A percentage cannot be judged before sending, because the edge works out its amount (ADR-0325
// decision 5): 30% of the salad crosses the employee's 20,000₫ ceiling, so the edge refuses it for want
// of a manager. The panel then offers what is left, and taking it sends exactly 20,000₫ at once, as an
// amount, with the refused discount's reason and no manager.
test("a percentage the edge refuses past the ceiling offers what is left, and sends exactly that at once", async ({ page }) => {
  const edge = await startEdge("approvals");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await seatTable(page);
    await addByName(page, "salad");
    await sendThenTakePayment(page);
    const sent = [];
    page.on("request", (request) => {
      if (request.method() === "POST" && request.url().endsWith("/discount")) sent.push(request.postDataJSON());
    });
    await page.locator('[data-step="askDiscount"]').click();
    const panel = page.locator('[data-outcome="discount-panel"]');
    await panel.getByRole("radio", { name: "Percentage", exact: true }).click();
    await page.locator("#discount-amount").fill("30");
    const offer = page.locator('[data-outcome="discount-headroom"]');
    await expect(offer).toHaveCount(0);
    await page.locator('[data-step="discountReason"]').first().click();
    await expect(page.getByText("This needs a manager's PIN.")).toBeVisible();
    await expect(offer).toHaveText("Apply VND 20,000 instead");
    await offer.click();
    await expect(page.locator("#discount-amount")).toHaveCount(0);
    expect(sent).toHaveLength(2);
    expect(sent[0].rate).toBeDefined();
    expect(sent[1].amount?.amount_minor).toBe(20000);
    expect(sent[1].reason_code_id).toBe(sent[0].reason_code_id);
    expect(sent[1].approver_code).toBeUndefined();
    await expect(page.locator('[data-outcome="bill-discounted"] span.tabular-nums').last()).toHaveText(/^\D*20,000\D*$/);
  } finally {
    await edge.stop();
  }
});

// A bar's tabs (ADR-0221), on the demo store that keeps them with a guest's label
// (`POS_DEMO_PROFILE=bar`): a tab opens with the day's number and takes a round, the Tabs screen
// lists it by that number, it is paid at the counter as any counter order and leaves the list; a
// second tab is labelled, and closed empty with the store's reason. The label is fake.
// The list is read again every fifteen seconds, and each read rebuilt every card: a name being typed
// lost its focus, and the on-screen keyboard with it.
test("a tab's name being typed keeps its focus when the list is read again", async ({ page }) => {
  const edge = await startEdge("bar");
  try {
    await page.clock.install();
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/tabs");
    await page.locator('[data-outcome="tab-open"]').click();
    await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
    await navigateTo(page, "/tabs");
    const tab = page.locator('[data-outcome="tab"]').first();
    await tab.getByRole("button", { name: "Label" }).click();
    const name = tab.getByRole("textbox");
    await name.fill("Fake");
    await expect(name).toBeFocused();

    let changed = false;
    await page.route("**/api/tabs", async (route) => {
      const response = await fetchWhole(route);
      const tabs = await response.json();
      changed = true;
      await route.fulfill({ response, json: tabs.map((each) => ({ ...each, label: "By the door" })) });
    });
    await page.clock.fastForward(16_000);
    await expect.poll(() => changed).toBe(true);
    // The card shows what the read brought, and the field is where it was.
    await expect(tab).toContainText("By the door");
    await expect(name).toBeFocused();
    await expect(name).toHaveValue("Fake");
  } finally {
    await edge.stop();
  }
});

test("a bar opens a tab, lists it by its number, pays it, labels another and closes it empty", async ({ page }) => {
  const edge = await startEdge("bar");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/tabs");
    await page.locator('[data-outcome="tab-open"]').click();
    await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
    await addItem(page);
    await sendOrder(page);

    await navigateTo(page, "/tabs");
    const tab = page.locator('[data-outcome="tab"]');
    await expect(tab).toHaveCount(1);
    await expect(tab.first()).toContainText("Tab 1");
    await expect(tab.locator('[data-outcome="tab-close"]')).toHaveCount(0);

    await navigateTo(page, "/counter");
    await page.locator('[data-step="charge"]').first().click();
    await page.locator('[data-step="payExact"]').click();
    await expect(page.locator('[data-outcome="settled"]')).toBeVisible();

    await navigateTo(page, "/tabs");
    await expect(page.locator('[data-outcome="tab"]')).toHaveCount(0);
    await page.locator('[data-outcome="tab-open"]').click();
    await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
    await navigateTo(page, "/tabs");
    await expect(tab).toHaveCount(1);
    await expect(tab.first()).toContainText("Tab 2");

    await tab.first().getByRole("button", { name: "Label" }).click();
    await tab.first().getByRole("textbox").fill("Fake Guest");
    const labelled = page.waitForResponse((response) => /\/api\/tabs\/[^/]+\/label$/.test(new URL(response.url()).pathname));
    await tab.first().getByRole("button", { name: "Save" }).click();
    expect((await labelled).status()).toBe(200);
    await expect(tab.first()).toContainText("Fake Guest");

    await tab.locator('[data-outcome="tab-close"]').click();
    const closed = page.waitForResponse((response) => /\/api\/orders\/[^/]+\/close$/.test(new URL(response.url()).pathname));
    await tab.first().getByRole("button", { name: "Customer changed their mind" }).click();
    expect((await closed).status()).toBe(200);
    await expect(page.locator('[data-outcome="tab"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// Quick sale (ADR-0222 decisions 4 and 5). The edge here sells by no barcode, so its menu read is
// given a PLU and an open price, as a bakery's would carry: on a walk-in, the PLU pad keys the first
// item's PLU and Add sells it; the second item, open-priced, asks its price within its bounds first,
// and Add at this price sells it.
test("the PLU pad sells an item by its PLU, and an open-price item asks its price first", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.route("**/api/menu*", async (route) => {
      const response = await fetchWhole(route);
      const book = await response.json();
      book.barcode_enabled = true;
      book.items[0].plu = "42";
      book.items[1].open_price = {
        minimum: { ...book.items[1].unit_price, amount_minor: 10_000 },
        maximum: { ...book.items[1].unit_price, amount_minor: 90_000 },
      };
      await route.fulfill({ response, json: book });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await startWalkIn(page);
    const pad = page.locator('[data-outcome="plu-keypad"]');
    await pad.getByRole("button", { name: "4", exact: true }).click();
    await pad.getByRole("button", { name: "2", exact: true }).click();
    await pad.getByRole("button", { name: "Add", exact: true }).click();
    await expectLineAdded(page);

    await page.locator('[data-step="onItem"]').nth(1).click();
    const prompt = page.locator('[data-outcome="open-price"]');
    await expect(prompt).toBeVisible();
    const add = prompt.getByRole("button", { name: "Add at this price" });
    await prompt.getByRole("button", { name: "5", exact: true }).click();
    await expect(add).toBeDisabled();
    for (const digit of ["0", "0", "0", "0"]) {
      await prompt.getByRole("button", { name: digit, exact: true }).click();
    }
    await add.click();
    await expect(prompt).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(2);
  } finally {
    await edge.stop();
  }
});

// A weighed item (ADR-0223) asks for its weight: the weight display shows the scale's settled
// reading, here the example's fake scale at 375 g, and Add sells the item by that weight through
// `sales.line.weigh`, priced by the edge per kilogram. The `weighed` profile sells a rye loaf by
// weight; this store takes no typed weight, so no keypad is offered.
test("a weighed item may be the first item of a walk-in, and its line has no stepper", async ({ page }) => {
  const edge = await startEdge("weighed");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await startWalkIn(page);
    await page.locator('[data-step="onItem"]').filter({ hasText: "Rye by weight" }).click();
    const display = page.locator('[data-outcome="weight-display"]');
    await expect(display.locator('[data-outcome="scale-reading"]')).toHaveText("0.375 kg");
    await expect(display.getByRole("button", { name: "Add at this weight" })).toBeEnabled();
    await display.getByRole("button", { name: "Add at this weight" }).click();
    await expect(display).toHaveCount(0);
    // The draft opened as an order on the weigh, and its one line is the weighed one.
    await expect(page).toHaveURL(/\/order\/[0-9A-HJKMNP-TV-Z]{26}$/);
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(1);
    // Its quantity is the scale's weight, shown and not stepped.
    await expect(page.locator('[data-outcome="line-quantity"]')).toHaveCount(0);
    await expect(page.locator('[data-step="setQuantity"]')).toHaveCount(0);
    await expect(page.getByText("0.375", { exact: true })).toBeVisible();
  } finally {
    await edge.stop();
  }
});

test("a weighed item is weighed on the scale and sold by its weight", async ({ page }) => {
  const edge = await startEdge("weighed");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await startWalkIn(page);
    await addItem(page);
    await expectLineAdded(page);
    await page.locator('[data-step="onItem"]').filter({ hasText: "Rye by weight" }).click();
    const display = page.locator('[data-outcome="weight-display"]');
    await expect(display).toBeVisible();
    await expect(display.locator('[data-outcome="scale-reading"]')).toHaveText("0.375 kg");
    await expect(display.getByRole("button", { name: "5", exact: true })).toHaveCount(0);
    await display.getByRole("button", { name: "Add at this weight" }).click();
    await expect(display).toHaveCount(0);
    await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(2);
  } finally {
    await edge.stop();
  }
});

// New order is one choice (ux-store #8, ADR-0260): the store's active order types as large buttons,
// and the source folded to one line under them, "At the counter" until staff change it. A store's
// lists are substituted in the price book; nothing is opened, since the real edge lists none.
test("new order offers the store's order types at once, with the source folded under them", async ({ page }) => {
  const edge = await startEdge();
  try {
    await page.route("**/api/menu*", async (route) => {
      const response = await fetchWhole(route);
      const book = await response.json();
      book.order_types = [
        { order_type: "ORDER_TYPE_TAKEAWAY", base_order_type: "ORDER_TYPE_TAKEAWAY", default: true, names: {} },
        { order_type: "ORDER_TYPE_DELIVERY", base_order_type: "ORDER_TYPE_DELIVERY", default: false, names: {} },
        { order_type: "PICKUP_DEMO", base_order_type: "ORDER_TYPE_TAKEAWAY", default: false, names: { en: "Pickup (demo)" } },
      ];
      book.sale_sources = [{ source: "PHONE_DEMO", names: { en: "Phone (demo)" } }];
      await route.fulfill({ response, json: book });
    });
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/counter");
    await page.locator('[data-step="newOrder"]').click();
    await expect(page.locator('[data-step="pickType"]')).toHaveText(["Take away", "Delivery", "Pickup (demo)"]);
    await expect(page.getByRole("radiogroup")).toHaveCount(0);
    const change = page.locator('[data-step="changeSource"]');
    await expect(change).toHaveText("Source: At the counter · Change");
    await change.click();
    await expect(page.locator('[data-step="pickSource"]')).toHaveText(["At the counter", "Phone (demo)"]);
  } finally {
    await edge.stop();
  }
});

// A delivery order the counter takes keeps its recipient on the store (ADR-0265, ux-store #9), where
// the store has turned it on, as the `delivery-recipient` demo profile has. Fake data only. The
// fields appear once the order exists, are saved to the edge, and read back after a reload.
test("a delivery order keeps its recipient on the store, and reads it back", async ({ page }) => {
  const edge = await startEdge("delivery-recipient");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/counter");
    await page.locator('[data-step="newOrder"]').click();
    await page.locator('[data-order-type="ORDER_TYPE_DELIVERY"]').click();
    await expect(page.locator('[data-outcome="recipient"]')).toHaveCount(0);
    await addByName(page, "salad");
    await page.waitForURL((url) => /^\/order\/[0-9A-Z]{26}$/.test(url.pathname));
    await page.locator("#recipient-name").fill("Fake Recipient 9");
    await page.locator("#recipient-phone").fill("0900 000 000");
    await page.locator("#recipient-address").fill("1 Fake Street, Demo Ward");
    const posted = page.waitForRequest((request) => request.method() === "POST" && request.url().endsWith("/recipient"));
    await page.locator('[data-step="saveRecipient"]').click();
    expect((await posted).postDataJSON()).toEqual({
      name: "Fake Recipient 9",
      phone: "0900 000 000",
      address: "1 Fake Street, Demo Ward",
    });
    await expect(page.locator('[data-outcome="recipient-saved"]')).toBeVisible();
    await page.reload();
    await expect(page.locator("#recipient-name")).toHaveValue("Fake Recipient 9");
    await expect(page.locator("#recipient-address")).toHaveValue("1 Fake Street, Demo Ward");
  } finally {
    await edge.stop();
  }
});

// A recipient typed while the store's read of it is still on its way stays as typed: the read that
// answers afterwards used to empty the fields, so a cashier quick on the keys saved blanks.
test("a recipient typed before the store's read answers is kept", async ({ page }) => {
  const edge = await startEdge("delivery-recipient");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    let release = () => {};
    const held = new Promise((resolve) => {
      release = resolve;
    });
    await page.route("**/api/orders/*/recipient", async (route) => {
      if (route.request().method() === "GET") await held;
      await route.continue();
    });
    await navigateTo(page, "/counter");
    await page.locator('[data-step="newOrder"]').click();
    await page.locator('[data-order-type="ORDER_TYPE_DELIVERY"]').click();
    await addByName(page, "salad");
    await page.waitForURL((url) => /^\/order\/[0-9A-Z]{26}$/.test(url.pathname));
    await page.locator("#recipient-name").fill("Fake Recipient 9");
    await page.locator("#recipient-phone").fill("0900 000 000");
    const answered = page.waitForResponse(
      (response) => response.request().method() === "GET" && response.url().endsWith("/recipient"),
    );
    release();
    await answered;
    await expect(page.locator("#recipient-name")).toHaveValue("Fake Recipient 9");
    const posted = page.waitForRequest((request) => request.method() === "POST" && request.url().endsWith("/recipient"));
    await page.locator('[data-step="saveRecipient"]').click();
    expect((await posted).postDataJSON()).toEqual({ name: "Fake Recipient 9", phone: "0900 000 000", address: "" });
  } finally {
    await edge.stop();
  }
});

// A delivery order on the counter list and its pay screen says what it is, "Delivery · No. 1", and
// the pay screen's way back names the screen it returns to (UX Phase 4): it read "← Counter orders"
// above a bare "No. 1", which called a delivery order a counter order.
test("a delivery order at the counter is named as one on its pay screen", async ({ page }) => {
  const edge = await startEdge("delivery-recipient");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/counter");
    await page.locator('[data-step="newOrder"]').click();
    await page.locator('[data-order-type="ORDER_TYPE_DELIVERY"]').click();
    await addByName(page, "salad");
    await page.waitForURL((url) => /^\/order\/[0-9A-Z]{26}$/.test(url.pathname));
    await sendOrder(page);
    await page.locator('a[href="/counter"]').first().click();
    await page.waitForURL((url) => url.pathname === "/counter");
    const heading = page.locator('[data-outcome="counter-order-heading"]');
    await expect(heading.first()).toHaveText("Delivery · No. 1");
    await page.locator('[data-step="charge"]').first().click();
    await expect(page.getByRole("button", { name: "← Counter" })).toBeVisible();
    await expect(heading).toHaveText("Delivery · No. 1");
  } finally {
    await edge.stop();
  }
});

// Only a delivery order asks for its recipient: a takeaway at the same store asks for none.
test("a takeaway order asks for no recipient", async ({ page }) => {
  const edge = await startEdge("delivery-recipient");
  try {
    await pair(page, edge);
    await signIn(page, edge);
    await navigateTo(page, "/counter");
    await page.locator('[data-step="newOrder"]').click();
    await page.locator('[data-order-type="ORDER_TYPE_TAKEAWAY"]').click();
    await addByName(page, "salad");
    await page.waitForURL((url) => /^\/order\/[0-9A-Z]{26}$/.test(url.pathname));
    await expect(page.locator('[data-outcome="recipient"]')).toHaveCount(0);
  } finally {
    await edge.stop();
  }
});

// What waits to be sent is counted in bills, not events (ADR-0264, ux-store #19). The edge's answer
// is substituted for an offline store with three bills among its waiting events, then for one with
// events and no bill, which says only that it is sending.
test("the status bar counts the bills waiting to be sent, never events", async ({ page }) => {
  const edge = await startEdge();
  try {
    let bills = 3;
    await page.route("**/api/sync", async (route) => {
      const response = await fetchWhole(route);
      const body = await response.json();
      await route.fulfill({
        response,
        json: { ...body, cloud_link: "CLOUD_LINK_OFFLINE", outbox_depth: 37, outbox_bills: bills },
      });
    });
    await pair(page, edge);
    await signIn(page, edge);
    // The bar reads the cloud link as it is drawn, and a read before sign-in is refused.
    await page.reload();
    const waiting = page.locator('[data-outcome="cloud-waiting"]');
    await expect(waiting).toHaveText("· 3 bills waiting to send");
    bills = 0;
    await page.reload();
    await expect(waiting).toHaveText("· Sending…");
  } finally {
    await edge.stop();
  }
});
