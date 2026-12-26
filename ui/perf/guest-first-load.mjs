// The guest page's first load on a slow phone network (ADR-0324 decision 7): the time from the
// navigation's start to the first dish on screen, and what the page weighs. A **record**, not a
// gate, as `tap-to-paint.spec.mjs` is: a number from a shared runner is a number about the runner
// (ADR-0109). It is run by hand before and after a change to the guest page, and its result is
// written under `docs/metrics/` (the first was `guest-2026-12-baseline.md`).
//
// # What it does
//
// It serves `guest/` from a local HTTP server exactly as `pos_cloud` serves it (`qr_http/page.rs`:
// the same paths, the same content security policy, no compression, since the cloud compresses
// nothing itself), and answers `GET /v1/qr/menu` with a fixture of 96 dishes. The fixture is made
// up: dish names are "Demo dish 01" to "Demo dish 96", and no person appears anywhere in it.
//
// Each round opens a fresh browser context (an empty cache, as a first scan of a table's code is),
// throttles it to Chrome DevTools' "Slow 4G" preset through the DevTools Protocol, and loads
// `/qr/#t=<token>`. The first dish is the first animation frame after the first `.item` row is in
// the document, read with a `MutationObserver` and a `requestAnimationFrame` on the page's own
// clock (`performance.now()`, whose zero is the navigation's start). Weight is every response's
// transferred bytes, as the browser's network log counts them, plus each file's raw and gzip size
// (gzip at zlib's default level, as a front door that compresses would send it).
//
// # Profile
//
// Slow 4G as DevTools names it: 562.5 ms added latency per request, 1.44 Mbit/s down, 0.675 Mbit/s
// up. The CPU is slowed by `POS_GUEST_CPU_THROTTLE` (default 4, a mid-range phone in Lighthouse's
// terms). Both go into the output, so a later run states the same profile.
//
// # Usage
//
//   cd ui && node perf/guest-first-load.mjs
//
// Knobs: `POS_GUEST_ROUNDS` (default 20), `POS_GUEST_CPU_THROTTLE` (default 4), `POS_GUEST_GZIP=1`
// (the local server compresses with gzip, as a front door would), `POS_GUEST_OUT` (a JSON report's
// path), `POS_UI_CHROMIUM` (a browser already on the machine).

import { readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

import { chromium } from "@playwright/test";

const ROUNDS = Number(process.env["POS_GUEST_ROUNDS"] ?? 20);
const CPU_THROTTLE = Number(process.env["POS_GUEST_CPU_THROTTLE"] ?? 4);
const GZIP = process.env["POS_GUEST_GZIP"] === "1";
const OUT = process.env["POS_GUEST_OUT"];
/** DevTools' "Slow 4G" preset (`front_end/core/sdk/NetworkManager.ts`). */
const SLOW_4G = { offline: false, latency: 562.5, downloadThroughput: 180_000, uploadThroughput: 84_375 };
const DISHES = 96;

const GUEST = join(dirname(fileURLToPath(import.meta.url)), "..", "..", "guest");
const TOKEN = "01J00000000000000000000T01.01J00000000000000000000S01.01J00000000000000000000B01.abcdef";
const POLICY =
  "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; " +
  "base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
const FILES = {
  "/qr/": ["index.html", "text/html; charset=utf-8"],
  "/qr/app.js": ["app.js", "text/javascript; charset=utf-8"],
  "/qr/style.css": ["style.css", "text/css; charset=utf-8"],
  "/qr/i18n/en.json": ["i18n/en.json", "application/json"],
  "/qr/i18n/vi.json": ["i18n/vi.json", "application/json"],
  "/qr/i18n/ja.json": ["i18n/ja.json", "application/json"],
};

/** A made-up id of the right shape: 26 characters, the last ones counting. */
const id = (kind, n) => `01J0000000000000000000${kind}${String(n).padStart(3, "0")}`.slice(0, 26);

/** 96 dishes; every fourth has a group of three toppings, as a pizza menu does. */
function fixture() {
  const vnd = (amount_minor) => ({ currency_code: "VND", amount_minor });
  const toppings = [1, 2, 3].map((n) => ({
    menu_item_id: id("C", n), name: `Demo topping ${n}`, unit_price: vnd(10000 * n), available: true, standalone: false,
    combo: false, modifier_group_ids: [], modifier_rules: [],
  }));
  const group = id("G", 1);
  const dishes = Array.from({ length: DISHES }, (_, index) => {
    const n = index + 1;
    const withToppings = n % 4 === 0;
    return {
      menu_item_id: id("D", n), name: `Demo dish ${String(n).padStart(2, "0")}`, unit_price: vnd(45000 + 5000 * (n % 30)),
      available: n % 17 !== 0, standalone: true, combo: false,
      modifier_group_ids: withToppings ? [group] : [],
      modifier_rules: withToppings ? [{
        modifier_group_id: group, min_select: 0, max_select: 3, pricing_mode: "GROUP_PRICING_MODE_SUM",
        options: toppings.map((topping) => ({ menu_item_id: topping.menu_item_id, price: topping.unit_price, preselected: false, max_quantity: 1, available: true })),
      }] : [],
    };
  });
  return {
    language: "en", languages: ["en", "vi", "ja"], refresh_secs: 10,
    limits: { max_lines: 30, max_line_quantity: 20 },
    number_format: { decimal_separator: ",", group_separator: ".", digits_per_group: 3, currency_symbol: "₫", symbol_position: "SYMBOL_POSITION_AFTER" },
    currency_exponent: 0,
    items: [...dishes, ...toppings],
    modifier_groups: [{ modifier_group_id: group, name: "Demo toppings", min_select: 0, max_select: 3, member_menu_item_ids: toppings.map((t) => t.menu_item_id) }],
  };
}

const MENU = Buffer.from(JSON.stringify(fixture()));

function serve() {
  const server = createServer((request, response) => {
    const url = new URL(request.url ?? "/", "http://guest.local");
    const file = FILES[url.pathname];
    let body = null;
    let type = "";
    if (file) [body, type] = [readFileSync(join(GUEST, file[0])), file[1]];
    else if (url.pathname === "/v1/qr/menu" && request.headers["pos-table-token"] === TOKEN) [body, type] = [MENU, "application/json"];
    if (!body) {
      response.writeHead(404).end();
      return;
    }
    const headers = { "content-type": type, "content-security-policy": POLICY, "cache-control": "no-cache" };
    if (GZIP && /gzip/.test(String(request.headers["accept-encoding"]))) {
      body = gzipSync(body);
      headers["content-encoding"] = "gzip";
    }
    response.writeHead(200, { ...headers, "content-length": body.length }).end(body);
  });
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server)));
}

/** Records, on the page's own clock, the first frame after the first dish row is in the document. */
function watchFirstDish() {
  const done = (at) => { window.__firstDish = at; };
  const seen = () => {
    if (!document.querySelector(".item")) return false;
    requestAnimationFrame(() => done(performance.now()));
    return true;
  };
  const observer = new MutationObserver(() => { if (seen()) observer.disconnect(); });
  observer.observe(document, { childList: true, subtree: true });
}

async function round(browser, origin) {
  const context = await browser.newContext({ locale: "en-US", viewport: { width: 390, height: 844 }, deviceScaleFactor: 3, isMobile: true, hasTouch: true });
  const page = await context.newPage();
  const cdp = await context.newCDPSession(page);
  await cdp.send("Network.enable");
  await cdp.send("Network.setCacheDisabled", { cacheDisabled: true });
  await cdp.send("Network.emulateNetworkConditions", SLOW_4G);
  await cdp.send("Emulation.setCPUThrottlingRate", { rate: CPU_THROTTLE });
  const transfers = new Map();
  const urls = new Map();
  cdp.on("Network.responseReceived", (event) => urls.set(event.requestId, new URL(event.response.url).pathname));
  cdp.on("Network.loadingFinished", (event) => transfers.set(event.requestId, event.encodedDataLength));
  await page.addInitScript(watchFirstDish);
  await page.goto(`${origin}/qr/#t=${TOKEN}`);
  await page.waitForFunction(() => typeof window.__firstDish === "number", null, { timeout: 60_000 });
  const firstDish = await page.evaluate(() => window.__firstDish);
  const requests = await page.evaluate(() => performance.getEntriesByType("resource").length + 1);
  const bytes = {};
  for (const [request, size] of transfers) bytes[urls.get(request) ?? request] = size;
  await context.close();
  return { firstDish, requests, bytes };
}

function quantile(sorted, q) {
  const at = (sorted.length - 1) * q;
  const low = Math.floor(at);
  return sorted[low] + (sorted[Math.ceil(at)] - sorted[low]) * (at - low);
}

const server = await serve();
const origin = `http://127.0.0.1:${server.address().port}`;
const executablePath = process.env["POS_UI_CHROMIUM"];
const browser = await chromium.launch(executablePath ? { executablePath } : {});
const rounds = [];
try {
  await round(browser, origin); // a warm-up for the browser process, not recorded
  for (let n = 0; n < ROUNDS; n += 1) rounds.push(await round(browser, origin));
} finally {
  await browser.close();
  server.close();
}

const times = rounds.map((r) => r.firstDish).sort((a, b) => a - b);
const files = Object.fromEntries(Object.entries(FILES).map(([path, [file]]) => {
  const raw = readFileSync(join(GUEST, file));
  return [path, { raw: raw.length, gzip: gzipSync(raw).length }];
}));
const own = ["/qr/", "/qr/app.js", "/qr/style.css"];
const report = {
  profile: { network: "DevTools Slow 4G", ...SLOW_4G, cpuThrottle: CPU_THROTTLE, gzip: GZIP, viewport: "390x844", dishes: DISHES },
  rounds: ROUNDS,
  firstDishMs: Object.fromEntries(Object.entries({ min: 0, p50: 0.5, p75: 0.75, p95: 0.95, max: 1 }).map(([name, q]) => [name, Math.round(quantile(times, q))])),
  requests: rounds[0]?.requests,
  transferredBytes: rounds[0]?.bytes,
  transferredTotal: Object.values(rounds[0]?.bytes ?? {}).reduce((sum, size) => sum + size, 0),
  files,
  ownFiles: { raw: own.reduce((s, p) => s + files[p].raw, 0), gzip: own.reduce((s, p) => s + files[p].gzip, 0) },
  menuAnswer: { raw: MENU.length, gzip: gzipSync(MENU).length },
};
const text = JSON.stringify(report, null, 2);
if (OUT) writeFileSync(OUT, text);
console.log(text);
