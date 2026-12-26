// The guest page's first load on a slow phone network (ADR-0324 decision 7): the time from the
// navigation's start to the first dish on screen, and what the page weighs. A **record**, not a
// gate, as `tap-to-paint.spec.mjs` is: a number from a shared runner is a number about the runner
// (ADR-0109). It is run by hand before and after a change to the guest page, and its result is
// written under `docs/metrics/` (`guest-2026-12-baseline.md` before the region work,
// `guest-2026-12-regions.md` after it).
//
// # What it does
//
// It serves the page from a local HTTP server exactly as `pos_cloud` serves it: the paths, files and
// content types are read from `crates/pos-cloud/src/qr_http/page.rs` (its routes and its
// `include_str!`s, `money.js` from `packages/shared/format/` included), and the run stops if that
// file says something the reader does not understand or a file in `guest/` is served by no route.
// It sends the same security headers and no compression, since the cloud compresses nothing itself,
// and answers `GET /v1/qr/menu` with a fixture of 96 dishes in six categories. The fixture is made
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

import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { dirname, join, relative } from "node:path";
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

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const PAGE_RS = join(ROOT, "crates", "pos-cloud", "src", "qr_http", "page.rs");
const TOKEN = "01J00000000000000000000T01.01J00000000000000000000S01.01J00000000000000000000B01.abcdef";
const POLICY =
  "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; " +
  "base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/** Stops the run: `page.rs` says something this reader does not understand. */
function unread(what) {
  throw new Error(`perf/guest-first-load.mjs cannot read ${what} in ${PAGE_RS}; update its reader`);
}

/** `page.rs`'s tables: the scripts, the other files by `PAGE` index, and the strings' names. */
function pageTables(source) {
  const block = (head) => {
    const start = source.indexOf(head);
    if (start < 0) unread(head);
    return source.slice(start, source.indexOf("];", start));
  };
  const fromPageRs = (path) => join(dirname(PAGE_RS), path);
  const consts = new Map([...source.matchAll(/const (\w+): &str = include_str!\("([^"]+)"\);/g)].map(([, name, path]) => [name, fromPageRs(path)]));
  const scriptType = /PageFile::new\("([^"]+)",\s*SCRIPTS\[index\]\.1\)/.exec(source)?.[1] ?? unread("the scripts' content type");
  return {
    scripts: [...block("const SCRIPTS:").matchAll(/\(\s*"([^"]+)",\s*include_str!\("([^"]+)"\),?\s*\)/g)].map(([, name, path]) => ({ name, file: [fromPageRs(path), scriptType] })),
    page: [...block("static PAGE:").matchAll(/PageFile::new\("([^"]+)",\s*(\w+)\)/g)].map(([, type, name]) => [consts.get(name) ?? unread(name), type]),
    strings: [...source.matchAll(/"([\w.]+)" => file\(&headers, &PAGE\[(\d+)\]\)/g)].map(([, name, index]) => [name, Number(index)]),
  };
}

/** `list[index]`, or a stop naming `what`. */
const entry = (list, index, what) => list[Number(index)] ?? unread(what);

/** One `.route(...)` of `routes()`: the paths it answers and the file behind each. */
function routeFiles(route, { scripts, page, strings }) {
  const path = /^\s*"([^"]+)"/.exec(route)?.[1] ?? unread("a route's path");
  const pageIndex = /&PAGE\[(\d+)\]/.exec(route)?.[1];
  if (pageIndex !== undefined) return [[path, entry(page, pageIndex, `${path}'s file`)]];
  const scriptIndex = /script\(&\w+, (\d+)\)/.exec(route)?.[1];
  if (scriptIndex !== undefined) {
    const script = entry(scripts, scriptIndex, `${path}'s script`);
    if (path !== `/qr/${script.name}`) throw new Error(`${path} serves ${script.name} in ${PAGE_RS}`);
    return [[path, script.file]];
  }
  if (!/get\(strings\)/.test(route) || !path.endsWith("{file}")) unread(`the route ${path}`);
  return strings.map(([name, index]) => [path.replace("{file}", name), entry(page, index, `${name}'s file`)]);
}

/**
 * What `pos_cloud` serves under `/qr/`, read from `qr_http/page.rs` itself, so this script and the
 * cloud cannot drift: each route's path, the file compiled in behind it (its `include_str!`) and
 * its content type. Anything the reader does not recognise stops the run, and so does a file in
 * `guest/` that no route serves.
 */
function servedFiles() {
  const source = readFileSync(PAGE_RS, "utf8");
  const tables = pageTables(source);
  const router = source.indexOf("Router::new()");
  if (router < 0) unread("the routes");
  const routes = source.slice(router, source.indexOf("\n}\n", router)).split(".route(").slice(1);
  const files = Object.fromEntries(routes.flatMap((route) => routeFiles(route, tables)));
  if (!files["/qr/"] || !files["/qr/money.js"]) unread("the shell or money.js");
  const served = new Set(Object.values(files).map(([path]) => path));
  const guest = join(ROOT, "guest");
  for (const found of readdirSync(guest, { recursive: true, withFileTypes: true })) {
    const path = join(found.parentPath, found.name);
    if (found.isFile() && !served.has(path)) throw new Error(`guest/${relative(guest, path)} is served by no route in ${PAGE_RS}`);
  }
  return files;
}

const FILES = servedFiles();
const CATEGORIES = 6;

/** A made-up id of the right shape: 26 characters, the last ones counting. */
const id = (kind, n) => `01J0000000000000000000${kind}${String(n).padStart(3, "0")}`.slice(0, 26);

/**
 * 96 dishes in six display categories of sixteen (ADR-0328); every fourth has a group of three
 * toppings, as a pizza menu does.
 */
function fixture() {
  const vnd = (amount_minor) => ({ currency_code: "VND", amount_minor });
  const toppings = [1, 2, 3].map((n) => ({
    menu_item_id: id("C", n), name: `Demo topping ${n}`, unit_price: vnd(10000 * n), available: true, standalone: false,
    combo: false, modifier_group_ids: [], modifier_rules: [],
  }));
  const group = id("G", 1);
  const categories = Array.from({ length: CATEGORIES }, (_, index) => ({ display_category_id: id("K", index + 1), name: `Demo category ${index + 1}` }));
  const dishes = Array.from({ length: DISHES }, (_, index) => {
    const n = index + 1;
    const withToppings = n % 4 === 0;
    return {
      menu_item_id: id("D", n), name: `Demo dish ${String(n).padStart(2, "0")}`, unit_price: vnd(45000 + 5000 * (n % 30)),
      available: n % 17 !== 0, standalone: true, combo: false,
      display_category_id: categories[Math.floor(index / (DISHES / CATEGORIES))].display_category_id,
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
    categories,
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
    if (file) [body, type] = [readFileSync(file[0]), file[1]];
    else if (url.pathname === "/v1/qr/menu" && request.headers["pos-table-token"] === TOKEN) [body, type] = [MENU, "application/json"];
    if (!body) {
      response.writeHead(404).end();
      return;
    }
    const headers = {
      "content-type": type, "content-security-policy": POLICY, "referrer-policy": "no-referrer",
      "x-content-type-options": "nosniff", "x-frame-options": "DENY", "cache-control": "no-cache",
    };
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
  const raw = readFileSync(file);
  return [path, { raw: raw.length, gzip: gzipSync(raw).length, gzipBest: gzipSync(raw, { level: 9 }).length }];
}));
// The page's own files, as ADR-0324 decision 2 and page.rs's ceiling test count them: everything
// but the strings. `gzipBest` is the test's level (9), `gzip` zlib's default (6), as the baseline.
const own = Object.keys(FILES).filter((path) => !path.startsWith("/qr/i18n/"));
const report = {
  profile: { network: "DevTools Slow 4G", ...SLOW_4G, cpuThrottle: CPU_THROTTLE, gzip: GZIP, viewport: "390x844", dishes: DISHES },
  rounds: ROUNDS,
  firstDishMs: Object.fromEntries(Object.entries({ min: 0, p50: 0.5, p75: 0.75, p95: 0.95, max: 1 }).map(([name, q]) => [name, Math.round(quantile(times, q))])),
  requests: rounds[0]?.requests,
  transferredBytes: rounds[0]?.bytes,
  transferredTotal: Object.values(rounds[0]?.bytes ?? {}).reduce((sum, size) => sum + size, 0),
  files,
  ownFiles: Object.fromEntries(["raw", "gzip", "gzipBest"].map((key) => [key, own.reduce((sum, path) => sum + files[path][key], 0)])),
  menuAnswer: { raw: MENU.length, gzip: gzipSync(MENU).length },
};
const text = JSON.stringify(report, null, 2);
if (OUT) writeFileSync(OUT, text);
console.log(text);
