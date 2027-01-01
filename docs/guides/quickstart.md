# Quickstart: an empty server to a first sale

**Status** Accepted · **Owner** @maintainers-architecture · **Last reviewed** 2026-12-24

The whole path on one page, for the person who sets up a deployment: **eleven steps**, about an hour,
and **two values** you type yourself (`DOMAIN` and `ACME_EMAIL`). Every other secret is generated on
the machine that uses it. Each step links to the page that explains it; this page is the order and
the places people get stuck. Use fake data until [Go live](../go-live.md) says otherwise.
For a test store with what to buy, what you should see at each step and how to start over, follow
[Set up one test store](set-up-a-test-store.md).

> **Tóm tắt (tiếng Việt).** 11 bước, khoảng một giờ: (1) chạy `doctor.sh` trên VPS; (2) triển khai
> cloud; (3) mở `https://<DOMAIN>/setup`, dán mã một lần, đặt mật khẩu, thêm mã vào ứng dụng xác thực;
> (4) tạo tenant; (5) tạo cửa hàng, chọn quốc gia trước; (6) điền cài đặt, thực đơn, nhân sự, máy POS
> rồi **Áp dụng** tới 8/8; (7) tải tệp cài đặt và chạy trên máy cửa hàng; (8) cấp mã kích hoạt, nhập ở
> trang `/setup` của máy cửa hàng; (9) ghép máy bán hàng, đăng nhập, gắn với máy POS; (10) mở ca, bán
> một đơn tiền mặt; (11) xem báo cáo.

## What you need

| | |
|---|---|
| A **VPS** | Ubuntu or Debian, 2 GB of memory, Docker with the Compose plugin, `:80` and `:443` open to the internet |
| A **host name** | your own domain, or none: `<ip-with-dashes>.sslip.io` (e.g. `203-0-113-9.sslip.io`) is a free name that already points at the IP |
| An **email address** | for the certificate authority's expiry notices |
| A **store PC** | Windows or Linux, on the internet, on the same network as the tills |
| A **phone** | with an authenticator app, for the console's second factor |

## A. The cloud (about 20 minutes)

1. **Check the VPS.** Copy [`deploy/doctor.sh`](../../deploy/doctor.sh) to it and run it with the two
   values. It changes nothing and prints the fix beside each problem; run it until it says `ready`.

   ```bash
   DOMAIN=203-0-113-9.sslip.io ACME_EMAIL=ops@example.com ./doctor.sh
   ```

2. **Deploy.** Either from GitHub, which needs no command on the server: four SSH secrets plus `DOMAIN`
   and `ACME_EMAIL`, a `production` Environment with a reviewer, then **Actions → deploy → Run
   workflow** ([Start from zero, Part 2](start-from-zero.md#part-2--deploy-the-cloud-to-a-vps-15-minutes)).
   Or on the VPS itself, from a clone of your fork, with the same two values:
   `cd deploy && DOMAIN=… ACME_EMAIL=… ./bootstrap.sh` ([`deploy/README.md`](../../deploy/README.md)).
   Building on the VPS needs 4 GB of memory, where running needs 2; the workflow builds in CI.
3. **Enrol yourself.** The log prints a one-time setup token and the address to use it at. Open
   `https://<DOMAIN>/setup`, paste the token, choose a passphrase of 12 or more characters, and add the
   code the page shows to your authenticator app. It is shown once. Sign in at `https://<DOMAIN>/login`.

## B. The store, in the console (about 15 minutes)

[The first 30 minutes](first-30-minutes.md) walks these screens with the Vietnamese labels.

4. **Create the tenant** the console asks for first, then choose it at the top.
5. **Create the store**: **Open a store → Stores & brands → New store**. Choose the **country first**:
   it fills the currency, timezone, rounding and receipt rules. Name it, and start from the country's
   preset or copy another store.
6. **Give it what it sells with**: the **Store profile and language** group in **Settings** (the legal entity), **Menu** (at least one priced
   item), **People** (one person with a code, a PIN and a role at this store), **E-invoices** for a
   Vietnamese store, and **Devices & activation → one till**. Then **Review & apply → Apply** until
   **Open a store** reads 8/8.

## C. The store PC (about 15 minutes)

7. **Install the store server.** On Windows, the last step of the new-store wizard offers **Download
   the setup file**, already named for this store and cloud: double-click it and accept the
   administrator prompt. On Linux, use the wizard's installer script or let the box claim itself
   ([Bring a store online, step 2](bring-a-store-online.md#step-2--install-the-store-server-and-drop-the-config),
   [The store appliance](appliance.md)).
8. **Activate it.** **Devices & activation → Issue activation code**, shown once. Open the store
   server's address in a browser on the shop's network (the Windows setup file opens it for you): an
   unactivated store server shows only its `/setup` page. Type the code and press **Activate**. One code per store server,
   not per device.
9. **Pair a till and sign in.** Open the pairing link the store server prints at each start (on
   Windows also in `pairing-url.txt`) on the till, sign in with the staff code and PIN from step 6,
   and in **Devices → This device** bind it to the till.

## D. The first sale (5 minutes)

10. **Shift → Open shift**, then **Counter → New order → Take away**, an item, **Take payment → Take
    cash**.
11. **Reports** in the console show the sale within a minute. The store sends its events to the cloud
    over HTTPS by itself; there is no broker to open
    ([ADR-0143](../adr/0143-the-device-credential-syncs-and-events-travel-over-https.md)).

## Where people get stuck

| Symptom | Cause and fix |
|---|---|
| The certificate never issues; the browser warns | `:80`/`:443` closed in the provider's firewall or security group, or `DOMAIN` does not point at the VPS. `doctor.sh` checks both from the box; the provider's firewall it cannot see |
| The setup token scrolled away | It is printed on the first run only, and the run ends with the command that shows it again. On the VPS: `sudo grep '^admin_setup_token' ~/pos-cloud/deploy/secrets/cloud.toml` (or your clone's `deploy/secrets/`) |
| The authenticator was lost | Re-run the deploy workflow with `reset_admin=true`; the reviewer approves it ([deploy runbook](../deploy-runbook.md), day-two) |
| The wizard offers no setup file | The console was opened over `http`. Open it at `https://<DOMAIN>` |
| The store PC's `/setup` says the cloud cannot be reached, or its certificate is not trusted | The PC's internet, or something intercepting HTTPS on the shop's network; a company-CA certificate needs `cloud_ca_file` ([Bring a store online, step 3](bring-a-store-online.md#step-3--activate-the-store)) |
| The till says nobody can sign in yet | **People** was not applied, or the person has no PIN or no role at this store |
| Cash is refused at the till | The device is not bound to a till (step 9) |

## Next

Real stores and real customers: [Go live](../go-live.md) lists every point where a person has to
decide first (the signing key, backups, the privacy basis), in order.
