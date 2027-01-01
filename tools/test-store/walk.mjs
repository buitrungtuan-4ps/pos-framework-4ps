// The walk itself: every step of docs/guides/set-up-a-test-store.md that a machine can take, in real
// browsers. `walk.sh` prepares the servers and calls this. The order is the guide's but for one thing: the
// country comes late here, so that the walk sees the refusal without it before it sells. Each step says
// how long it took; the first that fails stops the walk, with a picture beside the message.

import { spawnSync } from "node:child_process";
import { createHmac, randomUUID } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { createServer } from "node:net";
import { join } from "node:path";
import { setTimeout as wait } from "node:timers/promises";

const require = createRequire(new URL("../../ui/package.json", import.meta.url));
const { chromium } = require("@playwright/test");

const need = (name) => {
  const value = process.env[name];
  if (!value) throw new Error(`${name} is not set: run walk.sh`);
  return value;
};
const DIR = need("WALK_DIR");
const DOMAIN = need("WALK_DOMAIN");
const ADDRESS = need("WALK_ADDRESS");
const STORE_PC = need("WALK_STORE_PC");
const CLOUD = `https://${DOMAIN}`;

// Made-up people and a made-up company. The passphrase and the PINs open nothing but this walk.
const PASSPHRASE = "walk-only-passphrase";
const STORE = "Cửa hàng thử (giả)";
const PEOPLE = [
  { code: "A01", name: "Quản lý Giả", role: "Store manager", pin: "246801" },
  { code: "A02", name: "Thu ngân Giả", role: "Cashier", pin: "135702" },
  { code: "A03", name: "Bếp Giả", role: "Cook", pin: "864203" },
];
const MANAGER = PEOPLE[0];
const DISHES = [["Pizza Margherita", 180000], ["Mì Ý sốt bò băm", 120000], ["Nước chanh", 39000]];

const docker = (...args) => {
  const run = spawnSync("docker", args, { encoding: "utf8" });
  if (run.status !== 0) throw new Error(`docker ${args.slice(0, 3).join(" ")}: ${run.stderr || run.stdout}`);
  return run.stdout;
};
const onStorePc = (script) => docker("exec", STORE_PC, "sh", "-c", script);
const assert = (ok, message) => {
  if (!ok) throw new Error(message);
};
async function until(what, probe, seconds = 60) {
  const end = Date.now() + seconds * 1000;
  for (;;) {
    const found = await probe();
    if (found) return found;
    if (Date.now() > end) throw new Error(`${what}: not within ${seconds} s`);
    await wait(500);
  }
}

/** The six digits an authenticator app would show for `secret` now. */
function code(secret) {
  const bits = [...secret].map((c) => "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".indexOf(c).toString(2).padStart(5, "0")).join("");
  const key = Buffer.from((bits.match(/.{8}/gu) ?? []).map((byte) => Number.parseInt(byte, 2)));
  const counter = Buffer.alloc(8);
  counter.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30_000)));
  const mac = createHmac("sha1", key).update(counter).digest();
  return String((mac.readUInt32BE(mac[19] & 15) & 0x7fffffff) % 1_000_000).padStart(6, "0");
}

// The printer: a socket that keeps what it is sent. A receipt is mostly pictures of text (GS v 0).
const printed = [];
const printer = createServer((socket) => socket.on("data", (bytes) => printed.push(bytes)));
await new Promise((ready) => printer.listen(0, "0.0.0.0", ready));
const printedBytes = () => printed.reduce((sum, bytes) => sum + bytes.length, 0);

const browser = await chromium.launch({
  ...(process.env.POS_UI_CHROMIUM ? { executablePath: process.env.POS_UI_CHROMIUM } : {}),
  args: ["--no-sandbox", "--proxy-server=direct://", `--host-resolver-rules=MAP ${DOMAIN} ${ADDRESS}`],
});
/** One person's own device: a browser with nothing in it. */
async function device(locale, viewport = { width: 1366, height: 900 }) {
  // The certificate is this walk's own; the store server is what checks it, against the CA it is given.
  const context = await browser.newContext({ ignoreHTTPSErrors: true, locale, viewport });
  context.setDefaultTimeout(20_000);
  return context.newPage();
}

const started = Date.now();
let current = null;
async function step(name, page, act) {
  current = { name, page };
  const from = Date.now();
  await act();
  console.log(`ok  ${name} (${((Date.now() - from) / 1000).toFixed(0)} s)`);
}

const hq = await device("en-US");
const main = hq.locator("main");
const dialog = hq.getByRole("dialog");
const press = (name, exact = true) => main.getByRole("button", { name, exact }).first().click();
let base = "";
let query = "";
const open = (path) => hq.goto(`${base}/${path}${path.includes("?") ? "&" : "?"}${query}`);
const said = (text) => hq.getByText(text).first().waitFor();
/** Applies every change that waits. The bar counts a save a moment late, so it is asked until it says none does. */
async function applyAll() {
  await until("every change is applied", async () => {
    await hq.getByText("Review & apply", { exact: true }).first().click();
    await dialog.getByRole("button", { name: "Apply", exact: true }).last().click();
    await dialog.waitFor({ state: "hidden" });
    return hq.getByText("Nothing waiting to be applied").first().waitFor({ timeout: 4000 }).then(() => true, () => false);
  });
}

let activation = "";
let guestLink = "";
let edge = "";
let expected = 0;
let till;
let kitchen;
let credentials = {};

/** Asks the store server for a bill as the till does, for an order that is not there. */
const openBill = () =>
  till.evaluate(async (headers) => {
    const answer = await fetch("/api/orders/01J00000000000000000000000/bill", { method: "POST", headers: { "content-type": "application/json", ...headers }, body: "{}" });
    return { status: answer.status, text: await answer.text() };
  }, { ...credentials, "idempotency-key": randomUUID() });

async function pairAndSignIn(page, person) {
  const digits = onStorePc("journalctl -u pos-edge | grep -o 'pair?code=[0-9]*' | tail -1").trim().slice(-6);
  await page.goto(`${edge}/pair?code=${digits}`);
  await page.locator("main button").last().click();
  await signIn(page, person);
}
async function signIn(page, { code: badge, pin }) {
  await page.locator("#signin-code").fill(badge);
  await page.locator("input[type=password]").fill(pin);
  // In English until the store's language is published.
  await page.getByRole("button", { name: /^(?:Đăng nhập|Sign in)$/u }).click();
  await page.getByRole("button", { name: /Đăng xuất|Sign out/u }).waitFor();
}
const go = (page, name) => page.getByRole("link", { name }).first().click();
const tap = (page, name) => page.getByRole("button", { name }).last().click();
const pageSays = (page, text) => page.getByText(text).first().waitFor();

try {
  await step("enrol the first administrator and sign in", hq, async () => {
    const toml = readFileSync(join(DIR, "deploy/secrets/cloud.toml"), "utf8");
    await until("the console answers", () => hq.goto(`${CLOUD}/setup`).then((r) => r.ok(), () => false));
    await hq.getByLabel("Setup token").fill(/^admin_setup_token = "(.*)"$/mu.exec(toml)[1]);
    await hq.getByLabel("Password").fill(PASSPHRASE);
    await hq.getByRole("button", { name: "Enrol" }).click();
    await said("Add this to your authenticator");
    const secret = /secret=([A-Z2-7]+)/u.exec(await hq.locator("body").innerText())[1];
    await hq.goto(`${CLOUD}/login`);
    await hq.getByLabel("Password").fill(PASSPHRASE);
    await hq.getByLabel("Authenticator code").fill(code(secret));
    await hq.getByRole("button", { name: "Sign in" }).click();
    await said("Set up this POS Cloud");
  });

  await step("create the chain and a Vietnamese store with its starter", hq, async () => {
    await hq.getByRole("button", { name: /Working in/u }).click();
    await hq.getByLabel("New chain name").fill("Chuỗi thử (giả)");
    await hq.getByRole("button", { name: "Create", exact: true }).click();
    await hq.waitForURL(/\/t\//u, { timeout: 5000 }).catch(() => undefined);
    await until("the chain is chosen", async () => /Chuỗi thử/u.test(await hq.getByRole("button", { name: /Working in/u }).innerText()));
    await hq.goto(`${CLOUD}/stores/new`);
    base = await until("the chain is in the address", () => /^(https:\/\/[^/]+\/t\/[^/?]+)/u.exec(hq.url())?.[1]);
    await main.getByLabel("Country").selectOption("VN");
    await main.getByLabel("Name", { exact: true }).fill(STORE);
    await main.getByRole("button", { name: /^Start from/u }).click();
    await hq.getByRole("option", { name: /Vietnam starter/u }).click();
    await press("Create the store");
    await said("Store created.");
    // Leaving before this leaves the starter half written.
    await said(/^Filled in: 1 tax class, 5 rates, 5 reason codes, 2 stations/u);
    await said(/^Gave this store the new-store settings/u);
    // The links here open at the new store, as its owner follows them.
    await main.getByRole("link", { name: "Activate this store's devices" }).click();
    query = await until("the store is in the address", () => /store=[0-9A-Z]{26}/u.exec(hq.url())?.[0]);
  });

  await step("three people, each with a PIN and a role", hq, async () => {
    await open("people");
    for (const person of PEOPLE) {
      await press("Add an employee");
      await dialog.getByLabel("Staff code").fill(person.code);
      await dialog.getByLabel("Name").fill(person.name);
      await dialog.getByRole("button", { name: "Create" }).click();
      await dialog.waitFor({ state: "hidden" });
      await main.locator("tr", { hasText: person.name }).getByRole("button", { name: "Set PIN" }).click();
      await dialog.locator("input").fill(person.pin);
      await dialog.getByRole("button", { name: "Set PIN" }).click();
      await dialog.waitFor({ state: "hidden" });
    }
    for (const person of PEOPLE) {
      const change = main.getByRole("button", { name: "Change", exact: true });
      if (await change.count()) await change.last().click();
      const search = hq.getByLabel("Employee", { exact: true }).last();
      if (await search.count()) {
        await search.fill(person.code);
        await hq.getByText(`(${person.code})`).last().click();
      }
      await hq.locator('[data-step="setAssignRole"]').selectOption({ label: person.role });
      await press("Assign");
      await main.locator("tr", { hasText: `(${person.code})` }).waitFor();
    }
    await press("Publish to store");
    await said("Published to the store.");
  });

  await step("a till and the store server's code", hq, async () => {
    await open("devices");
    await press("New till");
    await dialog.getByLabel(/^Name/u).fill("Quầy 1");
    await dialog.getByRole("button", { name: "Create" }).click();
    await dialog.waitFor({ state: "hidden" });
    await press("Add a device");
    await dialog.getByLabel("Name").fill("Máy chủ cửa hàng");
    await dialog.getByRole("button", { name: "Save" }).click();
    await dialog.waitFor({ state: "hidden" });
    await press("Issue");
    await dialog.getByRole("button", { name: "Issue" }).click();
    activation = await until("the code", async () => /(?:[A-Z0-9]+-)?[A-Z0-9]{4}-[A-Z0-9]{4}-[A-Z0-9]{4}/u.exec(await dialog.innerText())?.[0]);
    await dialog.getByRole("button", { name: "Close" }).last().click();
  });

  await step("install the store server with the console's installer", hq, async () => {
    await open("stores/technician");
    await main.getByText(/^Skip the key/u).click();
    const [file] = await Promise.all([hq.waitForEvent("download"), press("Download installer")]);
    const script = join(DIR, "install-pos-edge.sh");
    await file.saveAs(script);
    docker("exec", STORE_PC, "mkdir", "-p", "/root/setup");
    docker("cp", "-q", script, `${STORE_PC}:/root/setup/`);
    docker("cp", "-q", need("WALK_POS_EDGE"), `${STORE_PC}:/root/setup/pos-edge`);
    const out = onStorePc("cd /root/setup && sh install-pos-edge.sh ./pos-edge 2>&1");
    edge = /http:\/\/[0-9.]+:8787/u.exec(out)?.[0] ?? "";
    assert(edge !== "" && out.includes("/setup"), `the installer named no address to activate at:\n${out}`);
    // Only this walk's cloud has a certificate of its own, so only its store is told of the CA.
    docker("cp", "-q", join(DIR, "ca.pem"), `${STORE_PC}:/etc/pos-edge/cloud-ca.pem`);
    onStorePc(`chmod 644 /etc/pos-edge/cloud-ca.pem
      sed -i '/^cloud_url/a cloud_ca_file = "/etc/pos-edge/cloud-ca.pem"' /var/lib/pos-edge/config.toml
      systemctl restart pos-edge`);
  });

  till = await device("vi-VN");
  await step("activate it, pair a till and sign in", till, async () => {
    await until("the store server answers", () => till.goto(`${edge}/setup`).then((r) => r.ok(), () => false));
    await till.locator("input").first().fill(activation);
    await till.locator("button").last().click();
    await till.waitForURL(/\/pair/u, { timeout: 60_000 });
    await until("the configuration arrives", () => onStorePc("journalctl -u pos-edge").includes("applied a new store config"));
    till.on("request", (request) => {
      const headers = request.headers();
      if (headers.authorization !== undefined) credentials = { authorization: headers.authorization };
    });
    await pairAndSignIn(till, MANAGER);
  });

  await step("without a country the store opens no bill, and the till says why", till, async () => {
    await till.locator('[data-outcome="country-notice"]').waitFor();
    const answer = await openBill();
    assert(answer.status === 409 && answer.text.includes("no country is published"), `a bill at a store without a country: ${answer.status} ${answer.text}`);
  });

  await step("the store's profile and language, applied", hq, async () => {
    await open("settings?node=store");
    await main.locator("select", { has: hq.locator('option[value="VN"]') }).first().selectOption("VN");
    await until("the country fills the form", async () => (await main.getByLabel(/^Currency/u).inputValue()) === "VND");
    await press("Save draft");
    await said("Language, currency and time: saved by");
    await main.getByLabel("Registered name", { exact: true }).fill("Công ty Thử Nghiệm (giả)");
    await main.getByLabel(/^Registered address/u).fill("1 Đường Thử\nThành phố Giả");
    await main.getByLabel(/^Tax registration number/u).fill("0100000000");
    await main.getByLabel("Receipt footer").fill("Hóa đơn thử, không có giá trị");
    await main.getByRole("button", { name: "Save draft" }).last().click();
    await said("Store profile: saved by");
    await applyAll();
  });

  await step("with its country the till stops saying so", till, async () => {
    await till.locator('[data-outcome="country-notice"]').waitFor({ state: "hidden", timeout: 60_000 });
    await until("the till is in the store's language", () => till.getByRole("button", { name: "Đăng xuất" }).isVisible());
    const answer = await openBill();
    assert(!answer.text.includes("no country is published"), `still refused for its country: ${answer.text}`);
  });

  await step("three dishes with prices for eating in, taking away and QR", hq, async () => {
    await open("catalog");
    for (const [name] of DISHES) {
      await press("Create an item");
      await dialog.getByLabel("Name").fill(name);
      await dialog.getByLabel("Tax class").selectOption({ index: 1 });
      await dialog.getByRole("button", { name: "Create", exact: true }).click();
      await dialog.waitFor({ state: "hidden" });
    }
    await main.getByText("Menus", { exact: true }).first().click();
    await press("Create a menu");
    await dialog.getByLabel("Name").fill("Thực đơn thử");
    await dialog.getByRole("button", { name: "Create", exact: true }).click();
    await press("Open items");
    for (const [name, price] of DISHES) {
      await press("Add an item to this menu");
      await dialog.getByRole("button", { name: /Choose an item$/u }).click();
      await hq.getByRole("option", { name }).click();
      for (const channel of ["Dine-in", "Takeaway", "QR"]) await dialog.getByLabel(channel).fill(String(price));
      await dialog.getByRole("button", { name: "Save placement" }).click();
      await dialog.waitFor({ state: "hidden" });
    }
    await main.getByLabel("Menu to publish").selectOption({ label: "Thực đơn thử" });
    await press("Publish");
    await main.getByText(/On this store since/u).waitFor();
  });

  await step("an area with four tables, and their QR codes", hq, async () => {
    await open("floor");
    await press("Add an area");
    await dialog.getByLabel("Area name").fill("Tầng 1");
    await dialog.getByRole("button", { name: "Create" }).click();
    await dialog.waitFor({ state: "hidden" });
    for (const label of ["1", "2", "3", "4"]) {
      await press("Add a table");
      await dialog.getByLabel("Label").fill(label);
      await dialog.getByLabel("Seats").fill("4");
      await dialog.getByRole("button", { name: "Save" }).click();
      await dialog.waitFor({ state: "hidden" });
    }
    await press("Publish to store");
    await said("Published to the store.");
    await press("Load QR tokens");
    guestLink = await until("table 2's link", async () => /Table 2\s+(https:\S+)/u.exec(await main.innerText())?.[1]);
  });

  await step("channels, payments and QR ordering", hq, async () => {
    await open("settings?node=channels");
    await main.getByLabel("Dine-in").waitFor();
    assert(!(await main.getByLabel("QR", { exact: true }).first().isChecked()), "QR shows as on before it is turned on");
    await press("Save draft");
    await said("Sales channels: saved by");
    await main.getByRole("button", { name: "Save draft" }).last().click();
    await said("Payment methods: saved by");
    await open("settings?node=qr");
    await main.getByRole("switch").first().click();
    await press("Save draft");
    await said("Features: saved by");
    await applyAll();
  });

  await step("the invoice symbol and the store's printer", hq, async () => {
    await open("einvoices");
    await press("Allocate the next symbol");
    await said(/^Symbol [1-9]C\d\d[A-Z]{3} published to the store\./u);
    await open("settings?group=einvoice");
    await main.locator("select", { has: hq.locator('option:text-is("Manager asks HQ")') }).selectOption({ label: "Manager asks HQ" });
    await press("Save");
    await applyAll();
    await open("devices");
    await press("Add a printer");
    await dialog.getByLabel("Name").fill("Máy in quầy");
    await dialog.getByLabel("Address").fill(`${ADDRESS}:${printer.address().port}`);
    await dialog.getByRole("button", { name: "Create" }).click();
    await dialog.getByRole("button", { name: "Approve" }).click();
    await said("Proposal approved.");
    await press("Publish to this store");
    await said(/Published 2 devices/u);
    await open("open-store");
    await said(/8 of 8 steps/u);
  });

  await step("bind the till and print a test page", till, async () => {
    // The page reads the tills as it opens, and the configuration may be a moment behind.
    await until("the till and its printer reach the store", async () => {
      await go(till, "Sơ đồ bàn");
      await go(till, "Thiết bị");
      return till.getByRole("button", { name: "In thử" }).first().waitFor({ timeout: 2000 }).then(() => true, () => false);
    });
    await tap(till, "Quầy 1");
    await tap(till, /^Gắn máy này/u);
    await pageSays(till, "Máy này là quầy thu ngân Quầy 1.");
    await tap(till, "In thử");
    await until("the test page is printed", () => printedBytes() > 1000);
    await till.getByRole("button", { name: "Đăng xuất" }).click();
  });

  await step("open a shift and send a table's order to the kitchen", till, async () => {
    await signIn(till, PEOPLE[1]);
    await go(till, "Ca");
    await till.getByRole("textbox", { name: "Số tờ 100.000₫" }).fill("5");
    await tap(till, "Mở ca");
    await pageSays(till, "Đang mở ca");
    await go(till, "Sơ đồ bàn");
    await till.getByRole("button", { name: /^Bàn 1/u }).click();
    await till.getByRole("button", { name: "2", exact: true }).click();
    for (const [name] of [...DISHES, DISHES[2]]) await tap(till, new RegExp(`^${name}`, "u"));
    await tap(till, /^Gửi bếp/u);
    await pageSays(till, "Đã gửi bếp");
    onStorePc("systemctl restart pos-edge");
    await wait(3000);
    kitchen = await device("vi-VN");
    await pairAndSignIn(kitchen, PEOPLE[2]);
    await go(kitchen, "Bếp");
    await tap(kitchen, /Pizza Margherita/u);
    await pageSays(kitchen, "Không có món đang chờ.");
  });

  await step("10% off, two people paying, the network pulled and the store server killed between them", till, async () => {
    await tap(till, "Thanh toán");
    await tap(till, "Giảm giá");
    const sheet = till.locator("dialog[open]");
    await sheet.getByRole("radio", { name: /Phần trăm/u }).click();
    const fields = sheet.locator("input");
    await fields.nth(0).fill("10");
    await fields.nth(1).fill(MANAGER.code);
    await fields.nth(2).fill(MANAGER.pin);
    await sheet.getByRole("button", { name: "Guest complaint" }).click();
    await pageSays(till, "374.000₫");
    onStorePc(`ip route add blackhole ${ADDRESS}/32`);
    await tap(till, "Chia cho 2 người");
    await tap(till, "Nhận tiền mặt");
    await pageSays(till, /Còn phải thu: 187\.000₫/u);
    onStorePc("systemctl kill --signal=KILL pos-edge");
    await until("the store server is back", async () => {
      const state = onStorePc("systemctl is-active pos-edge || true").trim();
      return state === "active" && (await till.request.get(`${edge}/healthz`).then((r) => r.ok(), () => false));
    });
    await pageSays(till, "Mất kết nối máy chủ trung tâm");
    await tap(till, "Nhận tiền mặt");
    await pageSays(till, "Đã thanh toán");
    expected += 374000;
    onStorePc(`ip route del blackhole ${ADDRESS}/32`);
  });

  await step("a guest orders by QR, and the table is occupied on the till without a reload", till, async () => {
    await go(till, "Sơ đồ bàn");
    const guest = await device("vi-VN", { width: 390, height: 844 });
    await guest.goto(guestLink);
    await guest.getByRole("button", { name: "Tiếng Việt" }).click();
    await guest.getByRole("button", { name: /Pizza Margherita/u }).click();
    await guest.getByRole("button", { name: /Nước chanh/u }).click();
    await guest.getByRole("button", { name: "Gửi đơn" }).click();
    await pageSays(guest, "Nhà hàng đã nhận đơn của bạn");
    await till.getByRole("button", { name: /^Bàn 2.*Có khách/su }).waitFor();
    await go(till, /^Khách/u);
    await tap(till, "Nhận đơn");
    await pageSays(guest, "Đơn của bạn đã được xác nhận.");
    await go(till, "Sơ đồ bàn");
    await till.getByRole("button", { name: /^Bàn 2/u }).click();
    await tap(till, "Thanh toán");
    await tap(till, "Gửi bếp và thanh toán");
    await tap(till, "Nhận tiền mặt");
    await pageSays(till, "Đã thanh toán");
    expected += 241000;
  });

  await step("a take-away sale is paid, then voided once HQ approves", till, async () => {
    const before = printedBytes();
    await go(till, "Quầy");
    await tap(till, "Đơn mới");
    await tap(till, "Mang về");
    await tap(till, /^Pizza Margherita/u);
    await tap(till, "Thanh toán");
    await tap(till, "Gửi bếp và thanh toán");
    await tap(till, "Nhận tiền mặt");
    await pageSays(till, "Hóa đơn #3");
    await until("its receipt is printed", () => printedBytes() > before + 1000);
    const tryVoid = async () => {
      await go(till, "Quầy");
      await go(till, "Hôm nay");
      await till.getByRole("button", { name: /Hóa đơn #3/u }).click();
      await tap(till, "Hủy hóa đơn");
      const fields = till.locator("main input:visible");
      await fields.nth(0).fill(MANAGER.code);
      await fields.nth(1).fill(MANAGER.pin);
      await till.locator('[data-step="voidPaidBillReason"]').first().click();
    };
    await tryVoid();
    await till.locator('[data-step="askHqToCorrect"]').click();
    await pageSays(till, /Đã gửi HQ điều chỉnh/u);
    await until("the request reaches HQ", async () => {
      await open("einvoices");
      return main.getByRole("button", { name: "Approve" }).first().waitFor({ timeout: 4000 }).then(() => true, () => false);
    });
    await press("Approve");
    await until("the store hears the decision", () => onStorePc("journalctl -u pos-edge").includes("recorded HQ's correction decisions"));
    await tryVoid();
    await pageSays(till, /Trả lại 198\.000₫/u);
  });

  await step("count and close the shift with no difference", till, async () => {
    await go(till, "Ca");
    await till.getByRole("radio", { name: /Đếm/u }).click();
    // 500,000 to start, 374,000 and 241,000 taken in cash; the voided sale's cash went back.
    for (const [note, count] of [["500.000₫", 2], ["100.000₫", 1], ["10.000₫", 1], ["5.000₫", 1]]) {
      await till.getByRole("textbox", { name: `Số tờ ${note}`, exact: true }).fill(String(count));
    }
    await tap(till, "Nhập số đếm");
    await tap(till, "Đóng & xem chênh lệch");
    await pageSays(till, "Chênh lệch 0₫");
  });

  await step("the console's reports and drawer agree with the till", hq, async () => {
    const total = `${expected.toLocaleString("en-US")} VND`;
    await until(`revenue of ${total}`, async () => {
      await open("reports");
      return main.getByText(total).first().waitFor({ timeout: 5000 }).then(() => true, () => false);
    }, 120);
    await main.getByText("Drawer & shift (X/Z)").first().click();
    await until("the drawer's figures", async () => {
      const text = await main.innerText();
      return text.includes(`Expected drawer\n1,115,000 VND`) && text.includes("Variance\n0 VND");
    });
  });

  console.log(`\nThe walk passed in ${((Date.now() - started) / 60_000).toFixed(1)} minutes.`);
} catch (error) {
  const picture = join(process.env.WALK_PICTURE_DIR ?? "/tmp", "pos-walk-failed.png");
  await current?.page.screenshot({ path: picture, fullPage: true }).catch(() => undefined);
  console.error(`\nFAILED at: ${current?.name}\n${error.message}\n${current?.page.url()}\n${picture}`);
  writeFileSync(join(DIR, "store.log"), spawnSync("docker", ["exec", STORE_PC, "journalctl", "-u", "pos-edge", "-n", "200"], { encoding: "utf8" }).stdout ?? "");
  process.exitCode = 1;
} finally {
  await browser.close();
  printer.close();
}
// The store server may hold its line to the printer open, which would keep this process waiting for it.
process.exit();
