// A package version published through the console is running on a store within about a second
// (roadmap-v4 phase 1; ADR-0189, ADR-0195 decision 6, ADR-0376).
//
// Every piece is the real one: the `pos_cloud` binary over its own PostgreSQL database, and
// the `pos-edge` binary dialling the cloud over https with its own device credential, exactly as an
// activated box does. There is no broker. The console's calls are the `/admin` routes its screens
// make, signed in with a password and a second factor.
//
// What is timed is the whole chain: from the moment the console sends the settings write that pins
// a version, through the publish, the answer to the order request the store holds open, the random
// wait of up to 300 ms before its pull, the pull itself, to
// the edge saying it applied the configuration that wake announced. The edge says so only once the
// document, package included, has been applied as a whole (ADR-0189 decision 6), so that line is
// "running", not "received".
//
// Run from `dashboard/` after building both binaries (`cargo build -p pos-cloud -p pos-edge`, the
// edge stamped with a release that runs packages):
//
//   POS_E2E_POSTGRES=postgres://pos:pos@127.0.0.1:5432 node tests/publish-to-edge.mjs
//
// It exits non-zero, saying why, if any publish took longer than the budget or reached the store
// by any path but the wake.

import { spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

import { configToml } from "../src/installers.mjs";
import { startCloud, totp } from "./cloud.mjs";

/** The store binary. `POS_EDGE_BIN` overrides it. */
const EDGE_BINARY =
  process.env["POS_EDGE_BIN"] ??
  fileURLToPath(new URL("../../target/debug/pos-edge", import.meta.url));

/**
 * The budget: ADR-0195 decision 6's one second, from the console's write to the store running it.
 * The network round trip it adds is the loopback's here, so nothing is added for it.
 */
const BUDGET_MS = 1_000;

/** How many times a version is published and timed: switches between two versions, so half are rollbacks. */
const ROUNDS = 6;

/**
 * The gap between two publishes. A store pulls at most once a second for wakes (ADR-0195 decision
 * 2), so publishes closer than that would time the spacing, not the delivery.
 */
const GAP_MS = 1_500;

/** How long to wait for something the store does once, such as its first pull, before giving up. */
const SETTLE_MS = 60_000;

/** Terminal colour codes, which are not part of what the edge said. */
const ANSI = /\u001B\[[0-9;]*m/g;

async function freePort() {
  return new Promise((resolve, reject) => {
    const probe = createServer();
    probe.on("error", reject);
    probe.listen(0, "127.0.0.1", () => {
      const { port } = probe.address();
      probe.close(() => resolve(port));
    });
  });
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Polls `check` until it returns something other than `undefined`, or throws after `within`. */
async function until(what, check, within = SETTLE_MS) {
  const started = Date.now();
  for (;;) {
    const found = await check();
    if (found !== undefined) {
      return found;
    }
    if (Date.now() - started > within) {
      throw new Error(`gave up waiting for ${what} after ${within}ms`);
    }
    await sleep(100);
  }
}

/** Signs in as the enrolled owner the way the login screen does, and returns the session cookie. */
async function signIn(cloud) {
  const response = await fetch(`${cloud.baseURL}/admin/login`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ password: cloud.password, totp_code: totp(cloud.secret) }),
  });
  if (response.status !== 204) {
    throw new Error(`/admin/login refused the owner: ${response.status} ${await response.text()}`);
  }
  const cookie = response.headers.getSetCookie().map((line) => line.split(";")[0]).join("; ");
  if (cookie === "") {
    throw new Error("/admin/login set no session cookie");
  }
  return cookie;
}

/**
 * A store box for `store` against `cloud`: its `config.toml`, a sealed vault of its own, and the
 * means to start `pos-edge` on them. Every line the edge says is kept with the moment it was said,
 * so a line can be timed against a write the harness made.
 *
 * The vault is sealed under a key made for the run (ADR-0151), so the credential activation stores
 * survives the restart activation asks for, as it does on a box systemd restarts.
 */
async function storeBox(cloud, store) {
  if (!existsSync(EDGE_BINARY)) {
    throw new Error(`${EDGE_BINARY} is not built — run \`cargo build -p pos-edge\`, or set POS_EDGE_BIN`);
  }
  const directory = mkdtempSync(join(tmpdir(), "pos-e2e-edge-"));
  const port = await freePort();
  const config = join(directory, "config.toml");
  const vaultKey = join(directory, "vault-key");
  const vaultDir = join(directory, "vault");
  mkdirSync(vaultDir);
  writeFileSync(vaultKey, randomBytes(32), { mode: 0o600 });
  writeFileSync(
    config,
    // The file the console's wizard writes for this store, and the one line an operator adds for a cloud on
    // a private CA.
    configToml({
      storeName: "",
      storeId: store.store_id,
      tenantLabel: "",
      tenantId: "",
      cloudUrl: cloud.consoleURL,
      cloudHost: "",
      bindPort: String(port),
      key: null,
      storePath: join(directory, "store.sqlite"),
    }) + `cloud_ca_file = "${cloud.caFile}"\n`,
  );
  const lines = [];
  let child = null;
  const start = () => {
    child = spawn(EDGE_BINARY, {
      env: {
        ...process.env,
        POS_EDGE_CONFIG: config,
        POS_EDGE_VAULT_KEY: vaultKey,
        POS_EDGE_VAULT_DIR: vaultDir,
        RUST_LOG: "info",
        NO_COLOR: "1",
      },
      stdio: ["ignore", "pipe", "pipe"],
    });
    let partial = "";
    const collect = (chunk) => {
      const at = performance.now();
      partial += chunk.toString().replaceAll(ANSI, "");
      const parts = partial.split("\n");
      partial = parts.pop() ?? "";
      for (const text of parts) {
        lines.push({ at, text });
      }
    };
    child.stdout.on("data", collect);
    child.stderr.on("data", collect);
  };
  const stop = async () => {
    if (child !== null && child.exitCode === null && child.signalCode === null) {
      child.kill("SIGTERM");
      await new Promise((resolve) => child.once("exit", resolve));
    }
  };
  return {
    baseURL: `http://127.0.0.1:${port}`,
    lines,
    start,
    stop,
    exited: () => child?.exitCode ?? null,
    said: (text) => lines.some((line) => line.text.includes(text)),
    log: () => lines.map((line) => line.text).join("\n"),
  };
}

/** The line in which the edge says it applied `configVersionId` because a wake announced it. */
function wokenApply(edge, configVersionId) {
  return edge.lines.find(
    (line) =>
      line.text.includes("applied the configuration a wake announced") &&
      line.text.includes(`config_version_id=${configVersionId}`),
  );
}

/** Nearest-rank percentile of `values`, as the till's perf gate computes them. */
function percentile(values, p) {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.max(0, Math.ceil((p / 100) * sorted.length) - 1)];
}

async function main() {
  const cloud = await startCloud({});
  let edge = null;
  try {
    cloud.useSession(await signIn(cloud));
    const tenant = await cloud.call("POST", "/admin/tenants", { name: "Publish Timing Tenant" });
    const store = await cloud.call("POST", "/admin/stores", {
      tenant_id: tenant.tenant_id,
      name: "Timing Store",
    });
    const pkg = await cloud.call("POST", "/admin/packages", {
      tenant_id: tenant.tenant_id,
      name: "Dine-in",
    });
    const versions = [];
    for (const version_label of ["March", "April"]) {
      const record = await cloud.call("POST", `/admin/packages/${pkg.package_id}/versions`, {
        tenant_id: tenant.tenant_id,
        version_label,
      });
      versions.push(record.content.package_version_id);
    }

    const setting = (setting_key, value) =>
      cloud.call("PUT", "/admin/settings", {
        tenant_id: tenant.tenant_id,
        setting_key,
        scope: "SETTING_SCOPE_TENANT",
        scope_id: tenant.tenant_id,
        value,
      });
    const standing = () =>
      cloud.call("GET", `/admin/stores/${store.store_id}/package?tenant_id=${tenant.tenant_id}`);
    const published = async () =>
      (await cloud.call("GET", `/admin/fleet/${store.store_id}?tenant_id=${tenant.tenant_id}`))
        .config_version_published ?? null;

    // The box is activated the way a store's is: a device slot, its code from the setup sheet,
    // typed at the box's own `/setup`. The box restarts itself so its cloud loops start with the
    // credential; a service manager starts it again, which here is the harness.
    edge = await storeBox(cloud, store);
    edge.start();
    await until("the edge to come up", () =>
      edge.exited() !== null
        ? Promise.reject(new Error(`pos-edge exited with ${edge.exited()}:\n${edge.log()}`))
        : edge.said("pos_edge listening")
          ? true
          : undefined,
    );
    const slot = await cloud.call("POST", `/admin/stores/${store.store_id}/devices`, {
      tenant_id: tenant.tenant_id,
      name: "Back office box",
      kind: "pos",
    });
    const code = await cloud.call("POST", "/admin/activation-codes", {
      tenant_id: tenant.tenant_id,
      store_id: store.store_id,
      device_id: slot.device_id ?? slot.value?.device_id,
    });
    const activated = await fetch(`${edge.baseURL}/api/activate`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: code.activation_code }),
    });
    if (!activated.ok) {
      throw new Error(`the box refused its activation code: ${activated.status} ${await activated.text()}`);
    }
    await until("the edge to stop for its restart", () => (edge.exited() !== null ? true : undefined));
    edge.start();
    // The store's boot report tells the cloud its release, which decides whether a version may
    // reach it (ADR-0189 decision 5), and its wake rides the order request it holds open. The
    // first of those is answered by the untimed publish below, or by the end of its hold, so nothing
    // here waits on a guess; every timed one after it must arrive by the wake.
    await until("the edge to start its cloud loops", () =>
      edge.exited() !== null
        ? Promise.reject(new Error(`pos-edge exited with ${edge.exited()}:\n${edge.log()}`))
        : edge.said("event publish enabled over HTTPS")
          ? true
          : undefined,
    );

    // What the store writes reaches the cloud from that file as it is: a till is paired, and the cloud hears.
    const pairingCode = await until("the edge to say its pairing code", () =>
      edge.lines.map((line) => /pair\?code=([A-Z0-9-]+)/u.exec(line.text)?.[1]).findLast(Boolean),
    );
    const paired = await fetch(`${edge.baseURL}/api/pair`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: pairingCode }),
    });
    if (!paired.ok) {
      throw new Error(`the box refused its pairing code: ${paired.status} ${await paired.text()}`);
    }
    await until("the cloud to hear of the paired till", async () => {
      const heard = await cloud.call(
        "GET",
        `/admin/stores/${store.store_id}/devices/admitted?tenant_id=${tenant.tenant_id}`,
      );
      return JSON.stringify(heard).includes("device_id") ? true : undefined;
    });

    // Lock the store to the first version, untimed, and wait until it runs it.
    await setting("package.locked_version_id", versions[0]);
    await setting("package.mode", "PACKAGE_MODE_LOCKED");
    await until("the cloud to compile the first version into the store", async () => {
      const now = await standing();
      return now.running_version_id === versions[0] ? true : undefined;
    });
    const first = await published();
    await until("the store to apply the first version", () =>
      edge.lines.some((line) => line.text.includes(`version=${first}`) || line.text.includes(`config_version_id=${first}`))
        ? true
        : undefined,
    );
    await until("the cloud to name the store's version on its order request", () =>
      edge.said("names this store's newest configuration on its order request") ? true : undefined,
    );
    await sleep(GAP_MS);

    const rounds = [];
    for (let round = 0; round < ROUNDS; round += 1) {
      const target = versions[(round + 1) % versions.length];
      const sent = performance.now();
      await setting("package.locked_version_id", target);
      const now = await standing();
      if (now.running_version_id !== target) {
        throw new Error(`the publish did not compile ${target} into the store: ${JSON.stringify(now)}`);
      }
      const configVersionId = await published();
      const applied = await until(
        `the store to apply ${configVersionId} on its wake`,
        () => wokenApply(edge, configVersionId),
        BUDGET_MS * 10,
      );
      rounds.push({ target, configVersionId, ms: Math.round(applied.at - sent) });
      await sleep(GAP_MS);
    }

    const refused = edge.lines.filter((line) => line.text.includes("refused a store config"));
    const times = rounds.map((round) => round.ms);
    const report = {
      rounds,
      p50_ms: percentile(times, 50),
      p95_ms: percentile(times, 95),
      max_ms: Math.max(...times),
      budget_ms: BUDGET_MS,
    };
    console.log(JSON.stringify(report, null, 2));
    if (refused.length > 0) {
      throw new Error(`the store refused a configuration:\n${refused.map((line) => line.text).join("\n")}`);
    }
    if (report.p95_ms > BUDGET_MS) {
      throw new Error(`publish to running took ${report.p95_ms}ms at p95, over the ${BUDGET_MS}ms budget`);
    }
  } catch (error) {
    if (edge !== null) {
      console.error(`--- pos-edge said ---\n${edge.log()}`);
    }
    console.error(`--- pos-cloud said ---\n${cloud.log()}`);
    throw error;
  } finally {
    await edge?.stop();
    await cloud.stop();
  }
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
