// The handoff, rendered a second time for a store that already exists.
//
// The wizard could hand a technician four files for a store it had just created; nothing could hand
// them over again. What that cost was invisible until the day a shop's machine dies, so the
// properties pinned here are the ones that day depends on:
//
//   * the four files render for a store the wizard is no longer holding — a plain registry row plus
//     the browser's origin is enough, which is what makes this need no new cloud route;
//   * the store key reaches the files that are supposed to carry it and *only* those. `config.toml`
//     is the one an operator pastes into a ticket or a chat, and a credential in it would leak by
//     the most ordinary route there is;
//   * the two PowerShell artifacts keep their byte-order mark through the render, because that mark
//     is the difference between an installer that runs and one that dies at parse time on a
//     Vietnamese store name (see `PS_BOM` in `src/installers.mjs`);
//   * every message key the recovery table and the file list name actually exists. They are read
//     through `t()` at render time, so a typo is a screen that shows a key to an operator rather
//     than a compile error.

import { EDGE_UNIT } from "../src/installer-files.mjs";
import { describe, expect, it } from "vitest";

import { HANDOFF_FILES, RECOVERY } from "../src/lib/handoff";
import type { InstallerValues } from "../src/installers.d.mts";
import en from "../src/i18n/en.json";

/**
 * A store as this screen has it: the registry row, the tenant in context, and the origin the
 * console is being served from. Nothing the wizard held privately.
 *
 * The name is deliberately non-ASCII. A Vietnamese store name is the ordinary case, not the edge
 * case, and it is what turns a missing byte-order mark from a cosmetic detail into a store that
 * cannot be installed.
 */
const VALUES: InstallerValues = {
  storeName: "Demo Pizza Bến Thành",
  storeId: "01M221BB8BB5SESQDB895SJHJS",
  tenantLabel: "Demo Pizza Vietnam",
  tenantId: "01M22190WCY5PS7KCA7ET7H679",
  cloudUrl: "https://cloud.example.com",
  cloudHost: "cloud.example.com",
  bindPort: "",
  // Deliberately **not** shaped like a vendor credential — see the note in
  // `store-handoff.test.tsx`. A fixture wearing a live-key prefix is indistinguishable from a real
  // leak to every scanner that will ever read this repository.
  key: "test-store-key-not-a-credential",
};

const named = (name: string) => {
  const found = HANDOFF_FILES.find((file) => file.name === name);
  if (found === undefined) {
    throw new Error(`no handoff file is named ${name}`);
  }
  return found;
};

describe("the files a replacement box needs", () => {
  it("renders all four from a registry row and an origin", () => {
    expect(HANDOFF_FILES.map((file) => file.name)).toEqual([
      "install-pos-edge.ps1",
      "install-pos-edge.sh",
      "config.toml",
      "env",
    ]);
    for (const file of HANDOFF_FILES) {
      const body = file.render(VALUES);
      expect(body.length).toBeGreaterThan(0);
      // The store this is for has to be in the file, or the technician is holding four
      // indistinguishable downloads for an estate of shops.
      expect(body).toContain(VALUES.storeId);
    }
  });

  it("keeps the key out of the file an operator pastes into a chat", () => {
    // `config.toml` is the readable one — it is quoted in tickets, screenshotted, and checked into
    // a fork's own repository. It carries the store's identity and no credential, and the type says
    // so, so the two claims cannot drift apart.
    expect(named("config.toml").holdsSecret).toBe(false);
    expect(named("config.toml").render(VALUES)).not.toContain(VALUES.key);

    for (const file of HANDOFF_FILES.filter((entry) => entry.holdsSecret)) {
      expect(file.render(VALUES)).toContain(VALUES.key);
    }
  });

  it("emits a credential-less env file rather than a broken one, when no key was issued", () => {
    // The keyless path, the ordinary one since ADR-0143. It must produce a file that installs and
    // it must not smuggle a placeholder that looks like a credential.
    const body = named("env").render({ ...VALUES, key: null });
    expect(body).not.toContain(VALUES.key);
    expect(body.length).toBeGreaterThan(0);
  });

  it("tells a keyless install it needs no key, because activation is what lets it sync", () => {
    // The installers used to end a keyless run with a warning that config sync and the order
    // relay would not work, which sent technicians looking for a key nothing needs (ADR-0143).
    for (const name of ["install-pos-edge.sh", "install-pos-edge.ps1"]) {
      const body = named(name).render({ ...VALUES, key: null });
      expect(body).toContain("none is needed");
      expect(body).not.toContain("will not work until one is installed");
    }
  });

  it("has the Linux installer seal a vault key and restart the service (ADR-0151)", () => {
    // The restart is the point for a box already running: it applies the vault drop-in and moves a
    // credential still in the kernel keyring into the sealed store before a reboot empties it.
    // `enable --now` does neither on a running service.
    const body = named("install-pos-edge.sh").render(VALUES);
    expect(body).toContain("/usr/local/libexec/pos-edge/pos-edge-vault seal");
    expect(body).toContain("systemctl restart pos-edge");
    // The unit the installer carries names that command in its own header, for a person who installs by hand.
    expect(body.replace(EDGE_UNIT, "")).not.toContain("systemctl enable --now pos-edge");
    // The drop-in only after a seal that succeeded, and gone when none did: an edge whose drop-in
    // cannot get it a key answers vault errors, where the keyring would at least activate it.
    // The full path, because the helper's own header, embedded above, names `pos-edge-vault seal`.
    const seal = "/usr/local/libexec/pos-edge/pos-edge-vault seal";
    const dropIn = "cat > /etc/systemd/system/pos-edge.service.d/vault.conf";
    expect(body.indexOf(seal)).toBeGreaterThan(-1);
    expect(body.indexOf(seal)).toBeLessThan(body.indexOf(dropIn));
    expect(body).toContain("rm -f /etc/systemd/system/pos-edge.service.d/vault.conf");
  });

  it("has the Linux installer carry its unit, and say to activate before it says to pair", () => {
    const body = named("install-pos-edge.sh").render(VALUES);
    const port = VALUES.bindPort || "8787";
    expect(body).toContain("ExecStart=/var/lib/pos-edge/bin/current");
    expect(body.indexOf(`:${port}/setup`)).toBeGreaterThan(-1);
    expect(body.indexOf(`:${port}/setup`)).toBeLessThan(body.indexOf(`:${port}/pair`));
  });

  it("has the Windows installer drop the last run's pairing code and wait for the store", () => {
    // A re-install printed the previous process's code, because the file survives a service stop,
    // and opened /setup before the new process listened. scripts/installer-behaviour.ps1 runs the
    // script against a fake Windows; this pins the order in the copy a technician downloads.
    const body = named("install-pos-edge.ps1").render(VALUES);
    const removal = body.indexOf("Remove-Item -LiteralPath $pairingPath");
    const start = body.indexOf("$startOutput = (& sc.exe start $service");
    expect(removal).toBeGreaterThan(-1);
    expect(removal).toBeLessThan(start);
    expect(body).toContain("WaitForStatus('Stopped'");
    expect(body).not.toContain("Start-Sleep -Seconds 2");
    // The summary compares what answers on the port with this store, and probes this cloud.
    expect(body).toContain(`$expectedStore = '${VALUES.storeId}'`);
    expect(body).toContain(`$cloudOrigin = '${VALUES.cloudUrl}'`);
    expect(body).toContain("/healthz");
    expect(body).toContain("pos-edge setup summary");
  });

  it("carries the PowerShell byte-order mark out through the render", () => {
    // Windows PowerShell 5.1 reads a BOM-less script in the machine's ANSI code page, where the
    // store name above becomes mojibake and one of its bytes is U+201D — which the parser accepts
    // as a string delimiter. The mark is what makes the file UTF-8 to the edition a shop actually
    // runs, and the `Blob` in `downloadFile` encodes it as the EF BB BF bytes on the way out.
    expect(named("install-pos-edge.ps1").render(VALUES).startsWith("﻿")).toBe(true);
    // And the shell script must NOT have one: three bytes before `#!` stop it being a shebang.
    expect(named("install-pos-edge.sh").render(VALUES).startsWith("#!")).toBe(true);
    expect(named("config.toml").render(VALUES).startsWith("﻿")).toBe(false);
  });
});

describe("what a dead machine takes with it", () => {
  it("names the device credential as unrecoverable, which is the fact operators miss", () => {
    // Not a spelling check. The failure this table exists to prevent is a replacement box that
    // installs, boots and then will not sell, because the credential activation minted lives in the
    // dead machine's keyring and no file here carries it. If that row ever softens to "re-issue",
    // the drawer stops warning about the one step that has no download button.
    const credential = RECOVERY.find((fact) => fact.labelKey === "handoff.factCredential");
    expect(credential?.recovery).toBe("lost");
    const log = RECOVERY.find((fact) => fact.labelKey === "handoff.factLog");
    expect(log?.recovery).toBe("lost");
  });

  it("has a message for every key it names", () => {
    // These keys are resolved at render time, so a typo shows an operator `handoff.factKeyAction`
    // where a sentence should be. `i18n:parity` proves en and vi agree; this proves en has them.
    const messages = en as Record<string, string>;
    for (const fact of RECOVERY) {
      expect(messages[fact.labelKey], fact.labelKey).toBeTruthy();
      expect(messages[fact.actionKey], fact.actionKey).toBeTruthy();
    }
    for (const file of HANDOFF_FILES) {
      expect(messages[file.labelKey], file.labelKey).toBeTruthy();
      expect(messages[file.hintKey], file.hintKey).toBeTruthy();
    }
  });
});
