# Release runbook — building and signing an edge release

**Status** Accepted · **Owner** @maintainers-edge · **Last reviewed** 2026-12-16
**Relates to** [ADR-0047](adr/0047-minisign-verification.md) (how the edge verifies a signature) ·
[ADR-0052](adr/0052-ota-rollout-config.md) (how the cloud advertises a release) ·
[deploy-runbook.md](deploy-runbook.md) (the cloud cell it is distributed from) ·
[`docs/roadmap-v3.md`](roadmap-v3.md) (R1)

CI builds and signs; the cloud only distributes, and the signing key never touches a VPS or a store
(debate D1). The [`release`](../.github/workflows/release.yml) workflow cross-compiles `pos-edge`,
signs each artifact with **minisign**, and attaches the artifacts and their `.minisig` signatures to a
GitHub Release. The edge verifies that signature before it installs an update (ADR-0047), so an
unsigned or tampered artifact is inert even if an attacker owns the distribution host.

This is a **human/security gate**: the workflow references a signing key it cannot create, and a
person decides which key the fleet trusts. Do the one-time setup below before the first release.

> **Moving to offline signing ([ADR-0275](adr/0275-releases-are-signed-offline-by-two-named-key-holders.md)).**
> The owner decided that releases are signed outside CI by two named key holders. Until the owner
> applies the `release.yml` change ADR-0275 decision 6 proposes, the workflow still signs on the
> runner as the sections below describe. The offline procedure that replaces them is
> [Offline signing by the two key holders](#offline-signing-by-the-two-key-holders).

## One-time: generate the signing key and tell the fleet to trust it

1. **Generate a keypair** on a trusted machine (not a CI runner, not a VPS). A passwordless key is the
   simplest fit for CI — the GitHub Actions secret store is the thing protecting it:

   ```
   minisign -G -W -p minisign.pub -s minisign.key
   ```

   Use a password instead (`minisign -G` without `-W`) only if you will also store
   `MINISIGN_PASSWORD`; the workflow pipes it to `minisign` on stdin.

2. **Store the secret half** as a GitHub Actions secret named `MINISIGN_SECRET_KEY` — the full
   contents of `minisign.key` (both lines). Put it on the **`production` Environment** so cutting a
   release inherits the same required-reviewer protection as a deploy (ADR-0044/ADR-0045). If you used
   a password, add `MINISIGN_PASSWORD` the same way. **Never commit the secret key**; the
   secret-scanning gate (`gitleaks`) will reject it if you try.

   **Both lines, and the line break between them.** Step 3 below takes the *second line* of
   `minisign.pub`, and carrying that habit one step back is the mistake to avoid. A
   `MINISIGN_SECRET_KEY` holding only the base64 line — or holding both with the break lost to a
   paste — makes `minisign` refuse the file with a single line, `Error while loading the secret key
   file`. The release job checks that shape in its preflight now (*Fail early if the signing key is
   absent or malformed*), so a malformed key stops the run in seconds instead of after both builds,
   with an error that names what to fix.

3. **Publish the public half — as a build input, and only as a build input.** `minisign.pub` is not a
   secret. Set the repository **variable** `POS_EDGE_TRUSTED_KEYS` to the **second line** of the file,
   verbatim; `release.yml` **fails before it builds** without it, and `pos-edge` bakes it in at compile
   time ([ADR-0092](adr/0092-artifact-trust-chain.md)):

   ```
   POS_EDGE_TRUSTED_KEYS="$(sed -n 2p minisign.pub)"
   ```

   A variable rather than a secret, deliberately: it is visible in the run log, where an operator can
   see which anchor a release was built against.

   **Not the cloud's configuration tree.** An earlier version of this step said to record the key
   "wherever the fleet's trust set is configured (the OTA trust configuration)". That is the config
   tree the cloud publishes — and a key taken from there is a key an attacker who controls the cloud
   can choose, which makes the verifier check *their* artifact against *their* key. A trust anchor
   cannot live inside the channel it protects, so `pos-edge` exposes no runtime way to supply one:
   `trusted_keys()` takes no arguments and its parser is private. Following the old instruction would
   not have produced a weaker fleet so much as one that cannot install an update at all — the binary
   refuses rather than trusting nothing — but it would have looked like a configuration problem
   instead of a build one.

   Keep a copy of `minisign.pub` with the ops keys for manual verification, and comma-separate two
   keys in the variable to keep a retirement path open ([ADR-0047](adr/0047-minisign-verification.md)).

4. **Custody.** Keep `minisign.key` offline (a password manager or an HSM/hardware key). Rotating it
   means generating a new pair, adding the new public key to the trust set *before* it signs a
   release, then removing the old one once nothing signed by it is still in a rollout.

## Cutting a release

1. Fold the pending change files into `CHANGELOG.md` with `cargo xtask changelog`, merge that
   through a pull request, and make sure `main` is green and the `[Unreleased]` section describes
   what ships (`changes/README.md`).
   Run `cargo xtask reviewed` too: it lists the documents nobody has reviewed for two releases. Review
   each against the code and move its date, or open an issue that names its owner. Never move a date alone.
2. Tag and push:

   ```
   git tag v1.2.0
   git push origin v1.2.0
   ```

   The push triggers the `release` workflow. (To rebuild an existing tag — e.g. after a transient
   runner failure — run the workflow manually from the Actions tab with that tag; publishing is
   idempotent and re-uploads onto the same Release.)
3. Approve the `production` Environment prompt (the second human) when GitHub asks. **Two jobs name
   that environment** — the Windows build and the signing job — so the run may ask twice. Only the
   second one holds the signing key; the Windows job names the environment because the trust anchor
   it bakes in may be configured there.
4. When the run finishes, the Release for the tag carries, for **each of the three targets**
   (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, `x86_64-pc-windows-msvc`):
   - the archive — `.tar.gz` for the Linux targets, `.zip` for Windows — holding the binary with the
     real embedded UI,
   - the bare executable — `.bin` for the Linux targets, `.exe` for Windows,
   - a `.minisig` beside each of those,
   plus `SHA256SUMS` and its `.minisig`.

   The Windows binary is built on a `windows-2022` runner because `x86_64-pc-windows-msvc` does not
   cross-compile from Linux, and it is signed on the Linux job like the other two: **the signing key
   only ever reaches one runner.** The Windows job hands its unsigned binary over as a run artifact
   with one day of retention.

5. **Get the OTA pair into the cloud.** The Release is where a human downloads from; the cloud is
   where a *store* downloads from, and they are separate steps on purpose (the cloud never sees the
   signing key, [D1](roadmap-v3.md#debates-settled)). Two ways in, and they leave the cloud holding
   exactly the same thing.

   **a. From the console (the short way).** Open **OTA updates → Hosted releases**, type the version
   — bare, without the tag's `v`, the same string the binary reports and a rollout's `target_version`
   names — and press **Fetch from the release**. The cloud reads the release's assets, takes every
   bare executable that has a `.minisig` beside it, and hosts all three targets in one action
   ([ADR-0088](adr/0088-ota-artifact-hosting.md) Amendment 4). It reads the `[release_source]` block
   in `secrets/cloud.toml`, which the deploy writes by itself for a public repository and an
   operator adds by hand for a private one (see `docs/deploy-runbook.md`); without it the button
   says so, and (b) is the way through.

   **b. By upload (needs no outbound network and no credential).** For **each of the three targets**,
   send the bare executable and the signature line beside it. The bare executable is `.bin` on the
   Linux targets and `.exe` on Windows — the extension differs, the step does not:

   ```sh
   TAG=v1.2.3
   # `release` is the version *without* the tag's `v` — the same string the binary reports and a
   # rollout's `target_version` names (ADR-0088 Amendment 2). One release, one spelling.
   for pair in \
     "x86_64-unknown-linux-gnu:bin" \
     "aarch64-unknown-linux-gnu:bin" \
     "x86_64-pc-windows-msvc:exe"
   do
     TARGET=${pair%%:*}
     EXT=${pair##*:}
     curl -fsS --cookie "$CONSOLE_COOKIE" \
       -H "content-type: application/octet-stream" \
       -H "x-pos-minisig: $(sed -n 2p "pos-edge-${TAG}-${TARGET}.${EXT}.minisig")" \
       --data-binary "@pos-edge-${TAG}-${TARGET}.${EXT}" \
       "https://$DOMAIN/admin/ota/releases?release=${TAG#v}&arch=${TARGET}"
   done
   ```

   Either way, re-running is safe: identical bytes answer `200` instead of `201`. Different bytes for
   a release already hosted are refused with `409`, and nothing stored changes — a version a ring has
   installed has to keep meaning the same thing.

   **Why the bare executable and not the archive.** `UpdateInstaller::apply` writes the bytes it is
   handed as the next binary, so the signature the edge checks has to cover exactly those bytes. The
   `.tar.gz` and the `.zip` have their own signatures and their own consumer — a person, and R3's
   installer; unpacking one server-side would install bytes nobody signed.

6. **Update the cloud first, then check what is hosted and promote.** A newer store may say something an
   older cloud does not read: what it sends then waits in the store, and nothing is lost, but the cloud hears
   of no sale until it is updated too. A newer cloud reads what an older store sends. The **Check** button on the same panel lists the targets
   the cloud holds (`GET /admin/ota/releases/1.2.3` is the same read). Then publish the rollout
   (`PUT /admin/config/ota`, or the OTA screen's rollout panel below). Promoting a
   version with no hosted artifact is refused — before the guard existed, a typo published fine and
   then every store in the ring fetched a `404`, which means "install nothing", so the fleet sat
   still with nothing in any log saying why.

7. **Watch the ring take it.** Each store weighs the rollout on its own loop (ten minutes) and waits
   for a moment when nobody is being served, at the longest a day, so give a ring a full day before
   you widen it. Then it fetches
   the artifact for the architecture it was compiled for, verifies the signature against the key
   baked into its binary, copies its database to `.pre-update`, smoke-tests the staged file, swaps
   the `bin/current` symlink and exits so `systemd` starts it on the new version. The Fleet screen
   shows the versions stores report; `GET /admin/ota` is the same data.

   **A store that cannot come up puts itself back.** A committed version stays marked unconfirmed
   until it reaches a healthy boot, and past three attempts the edge retargets `bin/current` at the
   previous version, restores the `.pre-update` database and exits — so a bad release shows up as
   stores reporting the *old* version with `self_test_passed: false`, not as stores going dark. If
   that is what you see, engage the kill switch (`halted`) before the ramp widens, and read the
   failure from the reports rather than from the shop.

   Only a store laid out with `bin/current` updates over the air. One provisioned before that
   layout keeps trading and logs that it found none; [`deploy/edge/README.md`](../deploy/edge/README.md)
   has the migration.

## Offline signing by the two key holders

[ADR-0275](adr/0275-releases-are-signed-offline-by-two-named-key-holders.md). Effective once
`release.yml` publishes a draft without signing. Key holders: `[KEY HOLDER A]` (key A) and
`[KEY HOLDER B]` (key B), recorded in `MAINTAINERS.md` and the key register. **A fork** that
publishes its own builds runs this same procedure with its own two holders and its own keys, and sets
its own `POS_EDGE_TRUSTED_KEYS` (ADR-0280 rule 4).

**Once per key (and at each yearly rotation).** On the holder's offline machine or hardware key:

```
minisign -G -p key-a.pub -s key-a.key      # with a password; the secret half never leaves this machine
```

Copy only `key-a.pub` out. A maintainer sets `POS_EDGE_TRUSTED_KEYS` to both public keys' second
lines, comma-separated, and the next release bakes them in. A new key signs only from the release
after the one that first trusted it.

**Each release.**

1. Tag `vX.Y.Z`. CI builds every artifact and publishes a **draft** release with `SHA256SUMS` and
   the SBOM. Note the sums printed in the run log.
2. A key holder downloads the artifacts and `SHA256SUMS` to removable media and carries them to the
   offline machine.
3. On the offline machine: `sha256sum -c SHA256SUMS`, and compare with the run log. Stop on any
   mismatch: it is an incident.
4. Sign each artifact: `minisign -S -s key-a.key -m pos-edge-X.Y.Z-<target>.bin` (and `.exe`).
5. Carry back only the `.minisig` files and attach them to the draft.
6. The verification job checks every signature against `POS_EDGE_TRUSTED_KEYS`. A maintainer other
   than the signer, where one is available, publishes the release; the cloud can fetch it from then.

**Rotation (yearly per key) and loss.** Generate the new pair as above, add its public half to
`POS_EDGE_TRUSTED_KEYS`, release once, sign with the new key from the next release, then remove the
old public half once no release it signed is in a rollout ring. A lost or exposed key is rotated at
once and reported as an incident (`docs/isms/06-incident-response.md`); the other holder signs
meanwhile.

## Authenticode: signing the Windows binary for Windows itself

Minisign is what the edge's updater checks. **Windows** checks something else — an Authenticode
signature — at the first double-click, in the SmartScreen dialog and the UAC prompt
([ADR-0142](adr/0142-windows-signing-is-the-forks-choice.md)). Whether a fork has a certificate is
its own business, so one script reads the choice from the environment:
[`deploy/release/sign-windows.ps1`](../deploy/release/sign-windows.ps1).

**The step belongs in the `windows` job of `release.yml`, after "Build pos-edge for Windows" and
before "Hand the unsigned binary to the signing job".** It is not wired yet: `AGENTS.md` §8 bars an
agent from editing a release workflow, so this is the owner's one change to make:

```yaml
      - name: Authenticode-sign the Windows binary (ADR-0142)
        shell: pwsh
        env:
          POS_SIGN_PFX_BASE64: ${{ secrets.POS_SIGN_PFX_BASE64 }}
          POS_SIGN_PFX_PASSWORD: ${{ secrets.POS_SIGN_PFX_PASSWORD }}
          POS_SIGN_COMMAND: ${{ vars.POS_SIGN_COMMAND }}
          POS_SIGN_REQUIRED: ${{ vars.POS_SIGN_REQUIRED }}
        run: ./deploy/release/sign-windows.ps1 -Path target/x86_64-pc-windows-msvc/release/pos-edge.exe
```

**The order is not negotiable.** Authenticode writes into the executable, so it must run before the
Linux job's minisign step. Minisign over the pre-Authenticode bytes is a signature over a file that no
longer exists, and every store would refuse the update. The step above sits in the job that runs
first, which is what makes the order structural rather than remembered.

Which mode a fork ends up in:

| The fork has | Set | Result |
|---|---|---|
| nothing | nothing | ships **unsigned**; the build summary says so. SmartScreen warns on first run; updates are unaffected |
| a certificate from a public CA (OV or EV) | `POS_SIGN_COMMAND` (variable): the signing service's command line, e.g. `jsign --storetype TRUSTEDSIGNING --keystore <endpoint> --storepass %AZURE_TOKEN% --alias <account>/<profile> {file}` | signed; SmartScreen reputation builds with downloads |
| no public certificate, but a managed fleet | run `deploy/release/new-internal-signing-cert.ps1`, put the `.pfx` in `POS_SIGN_PFX_BASE64` + `POS_SIGN_PFX_PASSWORD` (secrets), push `pos-signing.cer` to the stores (Group Policy, Intune, or `deploy/edge/trust-internal-signing-cert.ps1`) | UAC names the fork; AppLocker/WDAC can allow by publisher. **No** SmartScreen reputation — that comes only from a public CA |

**A public certificate does not arrive as a `.pfx`.** Since 1 June 2023 the CA/Browser Forum's
code-signing requirements have had the private key of every publicly trusted code-signing
certificate, OV as well as EV, generated and kept in hardware: a USB token, an HSM, or a signing
service run by the CA or a cloud (Azure Trusted Signing, DigiCert KeyLocker, SSL.com eSigner, a key in
a cloud KMS). A token cannot be plugged into a hosted runner, so for this workflow buy the
cloud-signing form and point `POS_SIGN_COMMAND` at it; the key stays with the provider, which is where
it is renewed and revoked. It never belongs on the cloud VPS the stores dial: that machine faces the
internet, and whoever took it would sign anything in the fork's name. The `.pfx` mode is for the
internal certificate in the row above.

Set `POS_SIGN_REQUIRED=true` (a variable) on the build that must never ship unsigned — the official
release. A fork without a certificate leaves it unset and gets a notice instead of a failure.

## Verifying an artifact by hand

```
minisign -Vm pos-edge-v1.2.0-x86_64-unknown-linux-gnu.tar.gz -p minisign.pub
```

`Signature and comment signature verified` means the artifact is authentic and unmodified — the same
check the edge makes automatically (ADR-0047).

## What is not proven here

Both items this section used to defer have shipped, and saying so matters more than the tidiness of
deleting them: a reader who came looking for "the Windows binary is not built yet" would otherwise
find nothing and not know which answer is current.

- **Windows is in the matrix.** `x86_64-pc-windows-msvc` builds on a `windows-2022` runner and is
  signed on the Linux job, so the signing key still reaches exactly one runner (R1c).
- **The cloud hosts the artifacts.** `POST /admin/ota/releases` puts the bare executable and its
  signature line into the object store, `GET /admin/ota/releases/{release}` says what is held, and
  promoting a version with nothing hosted is refused (R2). The cloud is still a dumb host: it never
  holds the signing key, and it never re-signs.

What is genuinely unproven is downstream of this document and needs hardware rather than code:
that a real Windows service reaches `RUNNING`, drains on a stop and restarts on exit `1`; that the
`systemd` unit does the same; that the headless keyring survives a reboot; power loss
mid-transaction; and the 222 ev/s soak. [`gate-register.md`](gate-register.md) §6 is the list. A
signed release is what those checks need in order to run at all, which is why cutting one is not
gated on them.
