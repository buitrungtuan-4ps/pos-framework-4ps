// The guest page's first load on a slow phone network (ADR-0324 decision 7): the time from the
// navigation's start to the first dish on screen, and what the page weighs. A **record**, not a
// gate, as `tap-to-paint.spec.mjs` is: a number from a shared runner is a number about the runner
// (ADR-0109). It is run by hand before and after a change to the guest page, and its result is
// written under `docs/metrics/` (`guest-2026-12-baseline.md` before the region work,
// `guest-2026-12-regions.md` after it, `guest-2026-12-ssr.md` once the cloud draws the menu).
//
// # What it does
//
// It serves the page from a local HTTP server exactly as `pos_cloud` serves it: the paths, files and
// content types are read from `crates/pos-cloud/src/qr_http/page.rs` (its routes and its
// `include_str!`s, `money.js` from `packages/shared/format/` included), and the run stops if that
// file says something the reader does not understand or a file in `guest/` is served by no route.
// It sends the same security headers and no compression, since the cloud compresses nothing itself,
// and answers `GET /v1/qr/menu` with a fixture of 96 dishes in six categories,
// `perf/guest-menu-96.json`, tagged `"perf-fixture-96"`. The fixture is made up: dish names are
// "Demo dish 01" to "Demo dish 96", and no person appears anywhere in it.
//
// At the store address (`POS_GUEST_ADDRESS=store`, ADR-0330) it serves `perf/guest-store-page.html`
// at `/qr/s/<store_ref>/`: the document the cloud draws for that fixture, with the same tag, which
// `the_perf_store_page_is_what_the_cloud_draws` in `pos-cloud` holds equal to the code.
//
// Each round opens a fresh browser context (an empty cache, as a first scan of a table's code is),
// throttles it to Chrome DevTools' "Slow 4G" preset through the DevTools Protocol, and loads
// `/qr/#t=<token>` (or the store address and `#t=<token>`). The first dish is the first animation frame after the first `.item` row is in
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
// (the local server compresses with gzip, as a front door would), `POS_GUEST_ADDRESS` (`table`, the
// default, for `/qr/`, or `store` for the store address), `POS_GUEST_OUT` (a JSON report's path),
// `POS_UI_CHROMIUM` (a browser already on the machine).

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
const ADDRESS = process.env["POS_GUEST_ADDRESS"] ?? "table";
if (!["table", "store"].includes(ADDRESS)) throw new Error(`POS_GUEST_ADDRESS is table or store, not ${ADDRESS}`);
/** DevTools' "Slow 4G" preset (`front_end/core/sdk/NetworkManager.ts`). */
const SLOW_4G = { offline: false, latency: 562.5, downloadThroughput: 180_000, uploadThroughput: 84_375 };
const DISHES = 96;

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
const PAGE_RS = join(ROOT, "crates", "pos-cloud", "src", "qr_http", "page.rs");
const TOKEN = "01J00000000000000000000T01.01J00000000000000000000S01.01J00000000000000000000B01.abcdef";
/** A store address of the right shape; the local server does not verify its tag. */
const STORE_PATH = "/qr/s/01J00000000000000000000T01.01J00000000000000000000S01.0123456789abcdef0123456789abcdef/";
const PERF = dirname(fileURLToPath(import.meta.url));
/** The page the cloud draws for the fixture at a store address, and the tag it carries. */
const STORE_PAGE = join(PERF, "guest-store-page.html");
const MENU_TAG = '"perf-fixture-96"';
const POLICY =
  "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; img-src 'self'; " +
  "base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/** Stops the run: `page.rs` says something this reader does not understand. */
function unread(what) {
  throw new Error(`perf/guest-first-load.mjs cannot read ${what} in ${PAGE_RS}; update its reader`);
}

/** `page.rs`'s tables: the scripts, the shell and stylesheet by the static that holds each, and the languages. */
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
    // The shell is served through `index()`, which writes the languages into `INDEX`.
    page: new Map([...source.matchAll(/static (\w+_FILE):[^;]*?PageFile::new\("([^"]+)",\s*(\w+(?:\(\))?)\)/g)].map(([, held, type, name]) => [held, [consts.get(name === "index()" ? "INDEX" : name) ?? unread(name), type]])),
    languages: (/languages!\[([^\]$]+)\]/.exec(source)?.[1] ?? unread("the languages")).split(",").map((tag) => tag.trim().replaceAll('"', "")),
    stringsType: /PageFile::new\(\s*"([^"]+)",\s*include_str!\(concat!\("\.\.\/\.\.\/\.\.\/\.\.\/guest\/i18n\/"/.exec(source)?.[1] ?? unread("the strings' content type"),
  };
}

/** `list[index]`, or a stop naming `what`. */
const entry = (list, index, what) => (list instanceof Map ? list.get(index) : list[Number(index)]) ?? unread(what);

/** One `.route(...)` of `routes()`: the paths it answers and the file behind each. */
function routeFiles(route, { scripts, page, languages, stringsType }) {
  const path = /^\s*"([^"]+)"/.exec(route)?.[1] ?? unread("a route's path");
  const held = /&(\w+_FILE)\b/.exec(route)?.[1];
  if (held !== undefined) return [[path, entry(page, held, `${path}'s file`)]];
  const scriptIndex = /script\(&\w+, (\d+)\)/.exec(route)?.[1];
  if (scriptIndex !== undefined) {
    const script = entry(scripts, scriptIndex, `${path}'s script`);
    if (path !== `/qr/${script.name}`) throw new Error(`${path} serves ${script.name} in ${PAGE_RS}`);
    return [[path, script.file]];
  }
  if (!/get\(strings\)/.test(route) || !path.endsWith("{file}")) unread(`the route ${path}`);
  return languages.map((tag) => [path.replace("{file}", `${tag}.json`), [join(ROOT, "guest/i18n", `${tag}.json`), stringsType]]);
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
/** 96 dishes in six display categories of sixteen (ADR-0328); every fourth has three toppings. */
const MENU = Buffer.from(JSON.stringify(JSON.parse(readFileSync(join(PERF, "guest-menu-96.json"), "utf8"))));

function serve() {
  const server = createServer((request, response) => {
    const url = new URL(request.url ?? "/", "http://guest.local");
    const file = FILES[url.pathname];
    let body = null;
    let type = "";
    if (file) [body, type] = [readFileSync(file[0]), file[1]];
    else if (url.pathname === STORE_PATH) [body, type] = [readFileSync(STORE_PAGE), "text/html; charset=utf-8"];
    else if (url.pathname === "/v1/qr/menu" && request.headers["pos-table-token"] === TOKEN) [body, type] = [MENU, "application/json"];
    if (!body) {
      response.writeHead(404).end();
      return;
    }
    const headers = {
      "content-type": type, "content-security-policy": POLICY, "referrer-policy": "no-referrer",
      "x-content-type-options": "nosniff", "x-frame-options": "DENY", "cache-control": "no-cache",
    };
    if (body === MENU) headers["etag"] = MENU_TAG;
    if (GZIP && /gzip/.test(String(request.headers["accept-encoding"]))) {
      body = gzipSync(body);
      headers["content-encoding"] = "gzip";
    }
    response.writeHead(200, { ...headers, "content-length": body.length }).end(body);
  });
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server)));
}

/**
 * Records, on the page's own clock, the first frame after the first dish row is in the document,
 * and the first frame after a dish's Add button can be pressed (the table's read has answered).
 */
function watchFirstDish() {
  const marks = [["__firstDish", ".item"], ["__firstAdd", ".item button:not([disabled])"]];
  const seen = () => {
    for (const [name, selector] of marks) {
      if (window[name] === undefined && document.querySelector(selector)) {
        window[name] = null;
        requestAnimationFrame(() => { window[name] = performance.now(); });
      }
    }
    return marks.every(([name]) => window[name] !== undefined);
  };
  const observer = new MutationObserver(() => { if (seen()) observer.disconnect(); });
  observer.observe(document, { childList: true, subtree: true, attributes: true, attributeFilter: ["disabled"] });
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
  await page.goto(`${origin}${ADDRESS === "store" ? STORE_PATH : "/qr/"}#t=${TOKEN}`);
  await page.waitForFunction(() => typeof window.__firstDish === "number" && typeof window.__firstAdd === "number", null, { timeout: 60_000 });
  const [firstDish, firstAdd] = await page.evaluate(() => [window.__firstDish, window.__firstAdd]);
  const requests = await page.evaluate(() => performance.getEntriesByType("resource").length + 1);
  const bytes = {};
  for (const [request, size] of transfers) bytes[urls.get(request) ?? request] = size;
  await context.close();
  return { firstDish, firstAdd, requests, bytes };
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
const addTimes = rounds.map((r) => r.firstAdd).sort((a, b) => a - b);
const quantiles = (sorted) =>
  Object.fromEntries(Object.entries({ min: 0, p50: 0.5, p75: 0.75, p95: 0.95, max: 1 }).map(([name, q]) => [name, Math.round(quantile(sorted, q))]));
const files = Object.fromEntries(Object.entries(FILES).map(([path, [file]]) => {
  const raw = readFileSync(file);
  return [path, { raw: raw.length, gzip: gzipSync(raw).length, gzipBest: gzipSync(raw, { level: 9 }).length }];
}));
// The page's own files, as ADR-0324 decision 2 and page.rs's ceiling test count them: everything
// but the strings. `gzipBest` is the test's level (9), `gzip` zlib's default (6), as the baseline.
const own = Object.keys(FILES).filter((path) => !path.startsWith("/qr/i18n/"));
const report = {
  profile: { network: "DevTools Slow 4G", ...SLOW_4G, cpuThrottle: CPU_THROTTLE, gzip: GZIP, address: ADDRESS, viewport: "390x844", dishes: DISHES },
  rounds: ROUNDS,
  firstDishMs: quantiles(times),
  firstAddMs: quantiles(addTimes),
  requests: rounds[0]?.requests,
  transferredBytes: rounds[0]?.bytes,
  transferredTotal: Object.values(rounds[0]?.bytes ?? {}).reduce((sum, size) => sum + size, 0),
  files,
  ownFiles: Object.fromEntries(["raw", "gzip", "gzipBest"].map((key) => [key, own.reduce((sum, path) => sum + files[path][key], 0)])),
  menuAnswer: { raw: MENU.length, gzip: gzipSync(MENU).length },
  storePage: { raw: readFileSync(STORE_PAGE).length, gzip: gzipSync(readFileSync(STORE_PAGE)).length },
};
const text = JSON.stringify(report, null, 2);
if (OUT) writeFileSync(OUT, text);
console.log(text);
