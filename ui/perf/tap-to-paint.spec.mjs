// Tap-to-paint and the edge round trip, as a browser sees them (ADR-0173 decision 6).
//
// # What one sample is
//
// The time from the tap's `pointerdown` to the first animation frame after the change that answers
// it is in the DOM. The page records the `pointerdown` timestamp itself, in the capture phase, so
// the figure is the page's own clock from start to end. Playwright's own overhead never enters it.
// A `MutationObserver` watches for the answering change, and the first `requestAnimationFrame`
// callback after it ends the sample. That frame is the one the change is painted in.
//
// A reload is measured from the navigation's start (`performance.timeOrigin`) to the first frame in
// which the order screen shows both the menu and the order's line.
//
// The edge round trip is the browser's resource timing for every `/api/*` request made meanwhile,
// from the request's start to the response's end. Ids in a path are folded to `:id`.
//
// # Frame ready, and the frame rule (ADR-0208)
//
// Beside it, each sample records `frameReady`: the time to the change plus the main thread's work in
// the frame that paints it, from that frame's first `requestAnimationFrame` callback to the first
// task after it, leaving out the wait for the display. The harness's own callback is the first in
// every frame and posts that task, so work the till queues for after the frame, such as a write's
// request, is not counted in it. And whether a frame boundary in the sample came
// more than 1.5 frame intervals after the one before it (`longFrames`). `perf/gate.mjs` holds the
// first to ADR-0208's budget on every pull request and records the second. The tap is a plain mouse press at the element's
// centre: `locator.click()` checks its hit target from a `pointerdown` listener inside the sample.
//
// # The pay screen (ADR-0337 decision 4)
//
// The pay screen's two hot taps are measured on a bill of `PAY_LINES` lines, long enough that its
// panes scroll on their own (ADR-0337): a cash note key, which picks the pile the guest handed over
// and shows the change, and a tip key, which moves the Exact key's figure. Both are answered by the
// till alone. Each is measured on a terminal (1366x768) and on a phone (390x844), the two layouts
// `pay_layout` draws (`side` and `stack`), against the large-menu demo store, whose dishes are all
// different so the bill really has that many lines, every one of them open for a split by item so
// the start pane is long and scrolls. Exact itself settles the bill, an act that ends
// the screen, so the note key stands for the cash keys; Exact's figure is what the tip key's sample
// waits for. A bill is set up once per round per device, untimed, and tapped `PAY_TAPS_PER_ROUND`
// times per act, alternating between two keys so every tap changes something.
//
// # Budgets
//
// ADR-0173 decision 6 gives each act a 95th-percentile budget: 50 ms for an act the till answers
// on its own (switching screens, and the three acts it paints before the edge answers), 150 ms for
// an act that waits for the edge, and 300 ms from a reload to a drawn order screen. The figures and
// each budget's headroom are written as JSON to `POS_PERF_OUT`, or to
// `test-results/tap-to-paint.json` by default.
//
// Only with `POS_PERF_ENFORCE=1`, which the nightly job sets, does a p95 over its budget fail the
// run. Every commit's checks assert no timing (ADR-0109): a number from a shared runner on a debug
// build is a number about the runner.
//
// # Emulating a slower machine, and seeing where the time goes
//
// `POS_PERF_CPU_THROTTLE=<rate>` slows the page's CPU by that factor through the Chrome DevTools
// Protocol (`Emulation.setCPUThrottlingRate`), for every page the run opens. It is an emulation:
// it stretches the page's main thread, not the edge, the GPU or the frame clock, so it stands in
// for a slower till and is not a measurement of one. The rate goes into the JSON as `cpuThrottle`.
//
// `POS_PERF_TRACE=<file>` writes a Chromium performance trace of the first round to that file, and
// marks each sample in it as a user-timing measure named `ttp <act>`, so `perf/trace-breakdown.mjs`
// can say where each act's time went. Tracing costs time of its own, so a traced run's figures are
// for the breakdown and not for the record.

import { writeFileSync, mkdirSync } from "node:fs";
import { dirname } from "node:path";

import { expect, test } from "@playwright/test";

import { startEdge } from "../tests/edge.mjs";

/** How many rounds, each against a fresh edge, and what each round does. */
const ROUNDS = Number(process.env["POS_PERF_ROUNDS"] ?? 10);
const LINES_PER_ROUND = 10;
const QUANTITY_TAPS_PER_ROUND = 10;
const SWITCHES_PER_ROUND = 10;
const RELOADS_PER_ROUND = 5;
/** The pay screen's bill: long enough that its panes scroll on their own (ADR-0337). */
const PAY_LINES = 30;
const PAY_TAPS_PER_ROUND = 6;
/** The notes the pay rounds' store publishes, in minor units: fake, any currency's would do. */
const PAY_NOTES = [10_000, 20_000, 50_000, 100_000, 200_000, 500_000];
/** The two layouts `pay_layout` draws: `side` on a terminal, `stack` on a phone (ADR-0337 decision 1). */
const PAY_DEVICES = [
  { name: "terminal", width: 1366, height: 768 },
  { name: "phone", width: 390, height: 844 },
];
/** Seats per round: the table is given back between two, so a round never runs out of free ones. */
const SEATS_PER_ROUND = Number(process.env["POS_PERF_SEATS"] ?? 1);

const OUT = process.env["POS_PERF_OUT"] ?? "test-results/tap-to-paint.json";
const ENFORCE = process.env["POS_PERF_ENFORCE"] === "1";
const CPU_THROTTLE = Number(process.env["POS_PERF_CPU_THROTTLE"] ?? 1);
const TRACE = process.env["POS_PERF_TRACE"];

/** Each act's p95 budget in milliseconds (ADR-0173 decision 6). */
const ALONE_MS = 50;
const EDGE_MS = 150;
const RELOAD_MS = 300;
const BUDGETS = {
  "ask the guest count": ALONE_MS,
  "seat a table": EDGE_MS,
  "add a line": ALONE_MS,
  "change a quantity": ALONE_MS,
  "order screen to floor": ALONE_MS,
  "floor to order screen": ALONE_MS,
  "reload to a drawn order screen": RELOAD_MS,
  "open the move list": ALONE_MS,
  "move a table": ALONE_MS,
  "pay note key, terminal": ALONE_MS,
  "pay tip key, terminal": ALONE_MS,
  "pay note key, phone": ALONE_MS,
  "pay tip key, phone": ALONE_MS,
};

/** Waits, outside any sample, until the edge has confirmed whatever the till painted. */
async function confirmed(page) {
  await expect(page.locator('[data-outcome="line-sending"], [data-outcome="writes-pending"]')).toHaveCount(0);
}

/** Runs in the page before any of its own scripts: remembers each tap's `pointerdown` time. */
function installProbe() {
  const probe = { tap: null, done: null, reload: null };
  window.__ttp = probe;
  addEventListener(
    "pointerdown",
    (event) => {
      probe.tap = event.timeStamp;
    },
    { capture: true },
  );
  // A reload is measured from the navigation's start, so the probe watches for the drawn order
  // screen from the very first script.
  let wanted = null;
  try {
    wanted = sessionStorage.getItem("ttp-reload");
  } catch {
    wanted = null;
  }
  if (wanted === "order") {
    const drawn = () =>
      document.querySelector('[data-step="onItem"]') !== null &&
      document.querySelector('[data-outcome="line-added"]') !== null;
    probe.reload = new Promise((resolve) => {
      const observer = new MutationObserver(() => {
        if (drawn()) {
          observer.disconnect();
          requestAnimationFrame(() => resolve(performance.now()));
        }
      });
      observer.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
    });
  }
}

/**
 * Arms the page to end a sample at the first frame after `until` holds.
 *
 * - `{ count: selector }`: more elements match than now.
 * - `{ text: selector }`: the first match's text differs from now.
 * - `{ present: selector }`: an element matches, where none does now.
 *
 * Only elements on screen count: one inside a `hidden` screen the till keeps mounted does not.
 */
async function arm(page, until) {
  await page.evaluate((spec) => {
    const probe = window.__ttp;
    // What a screen kept mounted but hidden holds is not on screen, so it never answers a tap.
    const select = (selector) =>
      [...document.querySelectorAll(selector)].filter((element) => element.closest("[hidden]") === null);
    let holds;
    if (spec.count !== undefined) {
      const before = select(spec.count).length;
      holds = () => select(spec.count).length > before;
    } else if (spec.text !== undefined) {
      const before = select(spec.text)[0]?.textContent ?? null;
      holds = () => (select(spec.text)[0]?.textContent ?? null) !== before;
    } else {
      holds = () => select(spec.present).length > 0;
    }
    probe.tap = null;
    // Every frame boundary from now to the sample's end, for the frame rule (ADR-0208 decision 2).
    //
    // The frame loop is the page's first animation-frame callback in every frame, because it asks
    // for the next frame from inside the last one, before the till asks for anything in answer to
    // the tap. So the frame that paints the change starts here, and the message it posts is the first
    // task after that frame: what the till itself does after the frame, such as sending a write's
    // request, comes later and is not counted in the frame (ADR-0208 decision 1).
    const frames = [];
    let sampling = true;
    let changed = null;
    let finish = null;
    const tick = (at) => {
      frames.push(at);
      if (changed !== null && finish !== null && probe.end === undefined) {
        probe.end = performance.now();
        // The first task after this frame runs once its style, layout and paint are done: the
        // frame is ready to paint (ADR-0208 decision 1).
        const channel = new MessageChannel();
        channel.port1.onmessage = finish;
        channel.port2.postMessage(null);
      }
      if (sampling) requestAnimationFrame(tick);
    };
    probe.end = undefined;
    requestAnimationFrame(tick);
    probe.done = new Promise((resolve) => {
      finish = () => {
        sampling = false;
        const work = performance.now() - probe.end;
        const before = frames.filter((at) => at < probe.tap).pop() ?? probe.tap;
        const spanned = [before, ...frames.filter((at) => at >= probe.tap), probe.end];
        const longest = Math.max(...spanned.slice(1).map((at, i) => at - spanned[i]));
        resolve({
          paint: probe.end - probe.tap,
          change: changed - probe.tap,
          ready: changed - probe.tap + work,
          longFrame: longest > 1.5 * (1000 / 60),
        });
      };
      const observer = new MutationObserver(() => {
        if (holds()) {
          observer.disconnect();
          changed = performance.now();
        }
      });
      observer.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
    });
  }, until);
}

/**
 * Each act's time from the tap to the change in the DOM, before the frame that paints it: the part
 * of a sample the till's own code decides, where the rest is the wait for the display's next frame
 * and that frame's rendering. Recorded beside `tapToPaint`, and never enforced.
 */
const tapToChange = {};

/**
 * Each act's time from the tap to its frame ready to paint (ADR-0208 decision 1): the change, plus
 * the main thread's work in the frame that paints it, leaving out the wait for the display. And how
 * many of its samples broke the frame rule (decision 2).
 */
const frameReady = {};
const longFrames = {};

/** How long one sample may take before the run says which act never answered. */
const SAMPLE_DEADLINE_MS = 10_000;

/**
 * Where `locator` is on screen, scrolled into view. A row the edge's late answer draws again can be
 * replaced while it is being found, before any sample starts, so it is found again, up to 3 times.
 */
async function whereToTap(locator) {
  for (let attempt = 1; ; attempt += 1) {
    try {
      await locator.scrollIntoViewIfNeeded();
      return await locator.boundingBox();
    } catch (caught) {
      if (attempt === 3 || !String(caught).includes("not attached")) {
        throw caught;
      }
    }
  }
}

/** Taps `locator` and adds the sample, in milliseconds, to `acts[act]`; a trace marks it `ttp <act>`. */
async function measure(page, acts, act, locator, until) {
  // The tap is a plain mouse press at the element's centre, found before the sample starts.
  // `locator.click()` would check its hit target inside the tap, from a listener on `pointerdown`,
  // and that check's layout read is Playwright's time, not the till's.
  const box = await whereToTap(locator);
  if (box === null) {
    throw new Error(`${act}: nothing to tap`);
  }
  await arm(page, until);
  await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  const sample = await page.evaluate(
    (deadline) =>
      Promise.race([window.__ttp.done, new Promise((resolve) => setTimeout(() => resolve(null), deadline))]),
    SAMPLE_DEADLINE_MS,
  );
  if (sample === null) {
    throw new Error(`no change matching ${JSON.stringify(until)} within ${SAMPLE_DEADLINE_MS} ms`);
  }
  if (TRACE !== undefined) {
    await page.evaluate((name) => {
      performance.measure(`ttp ${name}`, { start: window.__ttp.tap, end: window.__ttp.end });
    }, act);
  }
  acts[act].push(sample.paint);
  (tapToChange[act] ??= []).push(sample.change);
  (frameReady[act] ??= []).push(sample.ready);
  longFrames[act] = (longFrames[act] ?? 0) + (sample.longFrame ? 1 : 0);
}

/** Every `/api/*` request since the last call, as `{ "<path>": [ms, …] }`, and clears the buffer. */
async function drainRequests(page, into) {
  const entries = await page.evaluate(() => {
    const seen = performance
      .getEntriesByType("resource")
      .filter((entry) => new URL(entry.name).pathname.startsWith("/api/"))
      .map((entry) => {
        const url = new URL(entry.name);
        return { path: url.pathname + url.search, ms: entry.responseEnd - entry.startTime };
      });
    performance.clearResourceTimings();
    return seen;
  });
  for (const { path, ms } of entries) {
    const key = path.replace(/[0-9A-HJKMNP-TV-Z]{26}/g, ":id");
    (into[key] ??= []).push(ms);
  }
}

/** The nearest-rank percentile of `samples` at `q` (0 to 1). */
function percentile(sorted, q) {
  return sorted[Math.max(0, Math.ceil(q * sorted.length) - 1)];
}

function summarise(samples) {
  const sorted = [...samples].sort((a, b) => a - b);
  const round = (ms) => Math.round(ms * 10) / 10;
  return {
    n: sorted.length,
    p50: round(percentile(sorted, 0.5)),
    p95: round(percentile(sorted, 0.95)),
    max: round(sorted[sorted.length - 1]),
  };
}

async function pairAndSignIn(page, edge) {
  await page.goto(`${edge.baseURL}/pair?code=${edge.pairingCode}`);
  await page.locator("#pair-submit").click();
  await expect(page).toHaveURL(/\/signin$/);
  await page.locator("#signin-code").fill(edge.staffCode);
  await page.locator("#signin-pin").fill(edge.staffPin);
  await page.locator('[data-step="submit"]').click();
  await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
}

/**
 * Opens the list of tables to move to, which the till answers alone, then moves, which it paints
 * before the edge answers (ADR-0173 decision 4), until no table is free.
 */
async function moveUntilNoTableIsFree(page, acts) {
  for (;;) {
    const open = page.locator('[data-step="openMove"]');
    await measure(page, acts, "open the move list", open, { present: '[data-step="moveTo"]' });
    const offered = page.locator('[data-step="moveTo"]');
    if ((await offered.count()) <= 1) {
      return;
    }
    await measure(page, acts, "move a table", offered.first(), { text: '[data-outcome="order-open"]' });
    await confirmed(page);
  }
}

/** One round against a fresh edge: every act, `per`-many times, into `acts` and `requests`. */
async function round(page, acts, requests) {
  const edge = await startEdge();
  try {
    await pairAndSignIn(page, edge);
    await drainRequests(page, {});

    // Seat the first free table: a tap on it asks the guest count (the default package's flow,
    // ADR-0192), and a tap on the count seats it, an act that waits for the edge.
    const seat = page.locator('[data-step="onCard"]').first();
    const count = page.locator('[data-outcome="guest-pad"] [data-step="seatWithGuests"]').nth(1);
    const seatOnce = async () => {
      await measure(page, acts, "ask the guest count", seat, { present: '[data-outcome="guest-pad"]' });
      await measure(page, acts, "seat a table", count, { present: '[data-outcome="order-open"]' });
    };
    await seatOnce();
    // Given back once the edge has seated it, which frees it for the next seat.
    for (let i = 1; i < SEATS_PER_ROUND; i += 1) {
      const giveBack = page.locator('[data-step="releaseTable"]');
      await expect(giveBack).toBeEnabled();
      await giveBack.click();
      await expect(page.locator('[data-outcome="floor"]')).toBeVisible();
      await expect(seat).toContainText("Free");
      await seatOnce();
    }
    const tableUrl = page.url();

    // Adding a line, which waits for the edge. A repeat tap raises an identical unsent line instead
    // of adding one (ADR-0321 decision 6), so what is unsent is sent first, untimed: a sent line is
    // never raised, and each timed tap is a line of its own.
    const send = page.locator('[data-step="fireOrder"]').first();
    for (let i = 0; i < LINES_PER_ROUND; i += 1) {
      if (await send.isEnabled()) {
        await send.click();
        await expect(send).toBeDisabled();
        await confirmed(page);
      }
      const item = page.locator('[data-step="onItem"]').first();
      await measure(page, acts, "add a line", item, { count: '[data-outcome="line-added"]' });
      await confirmed(page);
    }

    // One more on the first line, which waits for the edge.
    for (let i = 0; i < QUANTITY_TAPS_PER_ROUND; i += 1) {
      const plus = page.locator('[data-step="setQuantity"]').first();
      await measure(page, acts, "change a quantity", plus, { text: '[data-outcome="line-quantity"]' });
      await confirmed(page);
    }
    await drainRequests(page, requests);

    // Switching screens over data already loaded: to the floor and back to the table.
    for (let i = 0; i < SWITCHES_PER_ROUND; i += 1) {
      const home = page.locator('header a[href="/"]').first();
      await measure(page, acts, "order screen to floor", home, { present: '[data-outcome="floor"]' });
      const card = page.locator('[data-step="onCard"]').first();
      await measure(page, acts, "floor to order screen", card, { present: '[data-outcome="order-open"]' });
    }
    await drainRequests(page, requests);
    expect(page.url()).toBe(tableUrl);

    // A reload of the order screen, to the frame that shows the menu and the order's line.
    for (let i = 0; i < RELOADS_PER_ROUND; i += 1) {
      await page.evaluate(() => sessionStorage.setItem("ttp-reload", "order"));
      await page.reload();
      const reloaded = await page.evaluate(() => window.__ttp.reload);
      if (TRACE !== undefined) {
        await page.evaluate((end) => {
          performance.measure("ttp reload to a drawn order screen", { start: 0, end });
        }, reloaded);
      }
      acts["reload to a drawn order screen"].push(reloaded);
      await page.evaluate(() => sessionStorage.removeItem("ttp-reload"));
      await drainRequests(page, requests);
    }

    await moveUntilNoTableIsFree(page, acts);
    await drainRequests(page, requests);
  } finally {
    await edge.stop();
  }
}

/**
 * The `index`th dish of the large menu (`POS_DEMO_PROFILE=large-menu`), each one different, as the
 * visibility invariant names them (`../tests/visibility.spec.mjs`): a repeat tap would raise a line.
 */
const DISH_CATEGORIES = ["Pizza", "Pasta", "Salad", "Starters", "Mains", "Desserts", "Drinks", "Wine"];
const dish = (index) => `${DISH_CATEGORIES[index % DISH_CATEGORIES.length]} ${Math.floor(index / DISH_CATEGORIES.length) + 1}`;

/**
 * Untimed: a table on `edge` with `PAY_LINES` lines, sent to the kitchen and opened on the pay
 * screen with every line open for a split by item.
 */
async function openLongBill(page, edge, device) {
  // The large-menu store publishes no notes of its own, so the cash pad would offer Exact and
  // Other amount only. This store publishes six, as a store that sets its notes does (ADR-0105).
  // Its locale answer is the only one touched, at boot, outside every sample.
  await page.route("**/api/locale", async (route) => {
    const headers = { ...route.request().headers() };
    delete headers["if-none-match"];
    const response = await route.fetch({ headers });
    const body = await response.json();
    await route.fulfill({ response, json: { ...body, cash_denominations: PAY_NOTES } });
  });
  await pairAndSignIn(page, edge);
  await expect(page.locator("html")).toHaveAttribute("data-device-class", device.name);
  await page.locator('[data-step="onCard"]').first().click();
  await page.locator('[data-outcome="guest-pad"] [data-step="seatWithGuests"]').nth(1).click();
  await expect(page.locator('[data-outcome="order-open"]')).toBeVisible();
  // Found by name, which is typing, not a tap; no dish on the large menu asks a question.
  for (let line = 0; line < PAY_LINES; line += 1) {
    await page.locator("#menu-search").fill(dish(line));
    // "Pizza 1" also finds Pizza 10 to 12, after it: the first is the dish named.
    await page.locator('[data-step="onItem"]').first().click();
    await confirmed(page);
  }
  await page.locator("#menu-search").fill("");
  await expect(page.locator('[data-outcome="line-added"]')).toHaveCount(PAY_LINES);
  // Where the bill is a bar (a phone), Send and Take payment are in its sheet.
  const bar = page.locator('[data-outcome="bill-bar"]');
  if (await bar.isVisible()) {
    await bar.click();
  }
  await page.locator('[data-step="fireOrder"]').click();
  await confirmed(page);
  await page.locator('[data-step="takePayment"]').click();
  // Every key waits for the edge's figure.
  await expect(page.locator('[data-outcome="amount-due"]')).toBeVisible();
  await expect(page.locator('[data-step="payExact"]')).toBeEnabled();
  // Every line open for a split by item, as the visibility invariant leaves it: the start pane
  // then holds all of them and scrolls on its own, the long pane ADR-0337 bounds.
  await page.locator('[data-step="splitByItem"]').click();
  await expect(page.locator('[data-step="pickLine"]')).toHaveCount(PAY_LINES);
}

/**
 * One pay round on `device`, against a fresh large-menu edge: the long bill opened on the pay
 * screen, then the note key and the tip key, each tapped `PAY_TAPS_PER_ROUND` times between two of
 * its keys.
 */
async function payRound(page, acts, device) {
  const edge = await startEdge("large-menu");
  try {
    await openLongBill(page, edge, device);
    const where = `, ${device.name}`;
    // A note key: the pile chosen, and with it the change to hand back. Before any tip, so the
    // piles stay the same between taps.
    const notes = page.locator('[data-step="setTender"]');
    if ((await notes.count()) < 2) {
      throw new Error(`pay note key${where}: fewer than two note keys to alternate between`);
    }
    for (let i = 0; i < PAY_TAPS_PER_ROUND; i += 1) {
      await measure(page, acts, `pay note key${where}`, notes.nth(i % 2), {
        text: '[data-step="setTender"][aria-pressed="true"] [data-tender-label]',
      });
    }
    // A tip key: the tip chosen, and with it Exact's figure, the sale plus the tip.
    const tips = page.locator('[data-step="setTip"]');
    if ((await tips.count()) < 2) {
      throw new Error(`pay tip key${where}: fewer than two tip keys to alternate between`);
    }
    for (let i = 0; i < PAY_TAPS_PER_ROUND; i += 1) {
      await measure(page, acts, `pay tip key${where}`, tips.nth(i % 2), {
        text: '[data-step="payExact"] [data-tender-amount]',
      });
    }
  } finally {
    await edge.stop();
  }
}

/** A pay round on each layout `pay_layout` draws, each in a page of that device's size. */
async function payRounds(browser, acts) {
  for (const device of PAY_DEVICES) {
    const context = await browser.newContext({ viewport: { width: device.width, height: device.height } });
    await context.addInitScript(installProbe);
    const page = await context.newPage();
    await instrument(browser, context, page, false);
    await payRound(page, acts, device);
    await context.close();
  }
}

/** Slows the page's CPU and starts the trace, where the run asks for them; resolves to what ends the trace. */
async function instrument(browser, context, page, first) {
  if (CPU_THROTTLE !== 1) {
    const cdp = await context.newCDPSession(page);
    await cdp.send("Emulation.setCPUThrottlingRate", { rate: CPU_THROTTLE });
  }
  if (TRACE === undefined || !first) {
    return async () => {};
  }
  mkdirSync(dirname(TRACE), { recursive: true });
  await browser.startTracing(page, { path: TRACE, screenshots: false });
  return () => browser.stopTracing();
}

test("tap-to-paint and the edge round trip, recorded", async ({ browser }) => {
  const acts = {
    "ask the guest count": [],
    "seat a table": [],
    "add a line": [],
    "change a quantity": [],
    "order screen to floor": [],
    "floor to order screen": [],
    "reload to a drawn order screen": [],
    "open the move list": [],
    "move a table": [],
    "pay note key, terminal": [],
    "pay tip key, terminal": [],
    "pay note key, phone": [],
    "pay tip key, phone": [],
  };
  const requests = {};
  for (let i = 0; i < ROUNDS; i += 1) {
    const context = await browser.newContext();
    await context.addInitScript(installProbe);
    const page = await context.newPage();
    const stopTracing = await instrument(browser, context, page, i === 0);
    await round(page, acts, requests);
    await stopTracing();
    await context.close();
    await payRounds(browser, acts);
  }

  const tapToPaint = Object.fromEntries(
    Object.entries(acts).map(([act, samples]) => {
      const summary = summarise(samples);
      const budget = BUDGETS[act];
      return [act, { ...summary, budget, headroom: Math.round((budget - summary.p95) * 10) / 10 }];
    }),
  );
  const result = {
    rounds: ROUNDS,
    cpuThrottle: CPU_THROTTLE,
    tapToPaint,
    tapToChange: Object.fromEntries(Object.entries(tapToChange).map(([act, samples]) => [act, summarise(samples)])),
    frameReady: Object.fromEntries(
      Object.entries(frameReady).map(([act, samples]) => [act, { ...summarise(samples), longFrames: longFrames[act] ?? 0 }]),
    ),
    edgeRoundTrip: Object.fromEntries(
      Object.entries(requests)
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([path, s]) => [path, summarise(s)]),
    ),
  };
  mkdirSync(dirname(OUT), { recursive: true });
  writeFileSync(OUT, JSON.stringify(result, null, 2) + "\n");
  console.log(JSON.stringify(result, null, 2));
  if (ENFORCE) {
    const over = Object.entries(tapToPaint)
      .filter(([, figures]) => figures.p95 > figures.budget)
      .map(([act, figures]) => `${act}: p95 ${figures.p95} ms over its ${figures.budget} ms budget`);
    expect(over, "every act within its tap-to-paint budget (ADR-0173)").toEqual([]);
  }
});
