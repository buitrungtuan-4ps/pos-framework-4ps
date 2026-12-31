// The Linux installer refuses a machine its binary cannot run on before it changes anything, and
// carries the service unit, so the binary is the only file to copy beside it. Run for real here up to
// that refusal: `ldd` and `id` are stand-ins, and every later command would leave a mark.

import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

import { afterEach, beforeEach, expect, it } from "vitest";

import { linuxInstaller } from "../src/installers.mjs";

const VALUES = {
  storeName: "Test",
  storeId: "01J9ZQ3M6V4Q1ZB2Y7H8K5N0PX",
  tenantLabel: "Demo",
  tenantId: "01M22190WCY5PS7KCA7ET7H679",
  cloudUrl: "https://cloud.example.com",
  cloudHost: "cloud.example.com",
  bindPort: "",
  key: null,
};

let dir = "";
const shim = (name: string, body: string) => {
  writeFileSync(join(dir, name), `#!/bin/sh\n${body}\n`);
  chmodSync(join(dir, name), 0o755);
};
const install = (...args: string[]) =>
  spawnSync("sh", [join(dir, "install.sh"), ...args], {
    env: { PATH: `${dir}:/usr/bin:/bin` },
    encoding: "utf8",
  });

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "linux-installer-"));
  writeFileSync(join(dir, "install.sh"), linuxInstaller(VALUES));
  writeFileSync(join(dir, "pos-edge"), "");
  shim("id", 'case "$*" in "-u") echo 0 ;; *) touch "$(dirname "$0")/changed"; exit 1 ;; esac');
  shim("systemctl", "exit 0");
  shim("useradd", "exit 1");
});
afterEach(() => rmSync(dir, { recursive: true, force: true }));

it("refuses a Linux older than its binary, naming what to use, and changes nothing", () => {
  shim("ldd", "echo \"$1: /lib/x86_64-linux-gnu/libc.so.6: version \\`GLIBC_2.39' not found\"");
  const run = install(join(dir, "pos-edge"));
  expect(run.status).toBe(1);
  expect(run.stderr).toContain("Use Ubuntu 24.04");
  expect(run.stderr).toContain("GLIBC_2.39");
  expect(existsSync(join(dir, "changed"))).toBe(false);
});

it("goes on where the binary runs, with the binary as its only argument", () => {
  shim("ldd", 'echo "libc.so.6 => /lib/x86_64-linux-gnu/libc.so.6 (0x0)"');
  const run = install(join(dir, "pos-edge"));
  // Past every check: it stops at the service account, whose stand-in refuses.
  expect(run.stderr).toBe("");
  expect(existsSync(join(dir, "changed"))).toBe(true);
});

it("says to activate before it says to pair", () => {
  const script = linuxInstaller(VALUES);
  expect(script).toContain("ExecStart=/var/lib/pos-edge/bin/current");
  expect(script.indexOf(":8787/setup")).toBeGreaterThan(0);
  expect(script.indexOf(":8787/setup")).toBeLessThan(script.indexOf(":8787/pair"));
});
