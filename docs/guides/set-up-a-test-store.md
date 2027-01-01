# Set up one test store

**Status** Accepted · **Owner** @maintainers-architecture · **Last reviewed** 2026-12-31

From nothing to a first receipt at one Vietnamese test store that you own: the server, the store computer, a
tablet, a phone and a printer. Plan half a day the first time. Each step says what you should see before you go
on; if you see something else, stop there and look at [When it goes wrong](#when-it-goes-wrong).

**What nobody has tried yet.** A script does these steps on one Linux machine, with stand-ins. So these are
written from the code and not from experience: **a Windows computer, a real printer, a real certificate, and copies at a
real second provider**. Nor has anybody yet used a rented server, a tablet, or cut a release from today's `main`. Expect
something to differ there, and write down what.

The words in **bold** are the English console's, with the Vietnamese in brackets. The till shows Vietnamese.

## What a test store must never hold

| Never | Because |
|---|---|
| **Real guests' data**: no real name, phone number, address or tax code | A test cloud is emptied and built again whenever the schema changes, and nobody has recorded a basis for keeping their data |
| **Real staff data** | Make people up. A PIN used here must not be one used anywhere else |
| **Real e-invoices** | A new cloud sends invoices to its **sandbox**, which is nobody. Do not enter a provider's account. A paper receipt from here has no value: say so in its footer |
| **Real card or wallet payments** | "Card" at the till only writes down that a card was used. No money moves, and nothing checks that it did |
| **Real sales** | Before the first one, a person has to go through [Go live](../go-live.md) |

## What to have ready

| | What | Notes |
|---|---|---|
| Server | A rented server with **Ubuntu 24.04**, 2 processors, **4 GB** of memory and 40 GB of disk, in the country you test for | Building the cloud on the server needs 4 GB; running it needs 2. Docker with the Compose plugin. Ports 80 and 443 open **in the provider's firewall too** |
| Name | A domain you control, or none | Without one, use the server's address with dashes and `.sslip.io`: `203-0-113-9.sslip.io`. It is free and needs nothing set up |
| Email | An address | For the certificate |
| Store computer | A PC that stays on, wired to the shop's router. **Windows 10 or 11**, or **Ubuntu 24.04** | Not Debian 12 or an older Ubuntu: the released program does not start there. 4 GB of memory is plenty |
| Till | Any tablet or laptop with a current Chrome, Edge or Safari, on the same network | There is no app to install: it is a web page. The Android and iPad apps are not built yet |
| Guest's phone | Your own, on mobile data | To order by QR |
| Printer | A receipt printer that speaks **ESC/POS** and has a **network port**, 80 mm or 58 mm paper | See below |
| Your phone | An authenticator app that accepts a typed key | Google Authenticator, Microsoft Authenticator and most others do |

**The printer.** The store server sends ESC/POS to port **9100** and prints text as pictures, so that Vietnamese is
right on any of them. **No model has been tried with this release yet.** Most printers sold as "80 mm ESC/POS,
LAN" should work. Give it a fixed address in your router. A cash drawer opens only when the printer is connected
by USB to the store computer. You can do everything else without a printer.

## 1. A release to install

**Do not use v0.14.0.** It is the newest release at the time of writing, it is far behind `main`, and its store
server does not work with a cloud built from today's `main`. Cut a new one first:

**Once, before the first release**, in the repository on GitHub → **Settings**:

1. **Environments → production**: it exists, and names you under *Required reviewers*.
2. In that environment, under *Environment secrets*: `MINISIGN_SECRET_KEY`, the whole signing key file, **both lines**.
3. **Secrets and variables → Actions → Variables**: `POS_EDGE_TRUSTED_KEYS`, the **second line** of the public key file.

The [release runbook](../release-runbook.md#one-time-generate-the-signing-key-and-tell-the-fleet-to-trust-it) says how the
two key files are made. If v0.14.0 was made with your keys, all three are there already: change nothing.

**Each time:**

1. On the repository's front page, look at the newest commit of `main`. **You must see** a green tick beside it. If it is
   yellow, wait; if it is red, stop.
2. Somebody with the code on their computer runs `cargo xtask changelog`, opens a pull request with what it changed and merges
   it when it is green. **You must see** the files in `changes/` gone from `main` and their text in `CHANGELOG.md`.
3. On a computer with the code, type these three lines. The number is the next free one; it starts with `v`.

   ```bash
   git switch main && git pull
   git tag v0.15.0
   git push origin v0.15.0
   ```

   **You must see** `* [new tag] v0.15.0 -> v0.15.0`.
4. On GitHub, click **Actions**, then **release** on the left. **You must see** a run named after your tag, waiting, in yellow.
5. Click the run → **Review deployments** → tick **production** → **Approve and deploy**. GitHub may ask for this **twice**, the
   second time after the Windows part is built: come back after ten to fifteen minutes and look. **You must see** every
   part turn green. That takes about half an hour in all.
6. On the repository's front page, click **Releases**. **You must see** `pos-edge v0.15.0`, marked *Pre-release*, and under
   *Assets* **14 files** besides the two "Source code" ones: for each of Linux on Intel (`x86_64-unknown-linux-gnu`), Linux on ARM
   (`aarch64-unknown-linux-gnu`) and Windows (`x86_64-pc-windows-msvc`) an archive and a bare program (`.bin`, or `.exe` for
   Windows), each with a `.minisig` beside it; then `SHA256SUMS` and its `.minisig`.

If a part turns red, click it. In the first minute it can only be a missing or broken key, and the message names which. If
it failed later for no clear reason, go to **Actions → release → Run workflow**, type the same tag and start it again:
that is safe. Never move a tag that has a release: take the next number.

## 2. The cloud

On the server:

```bash
git clone https://github.com/<your organisation>/<your fork>.git && cd <your fork>/deploy
DOMAIN=203-0-113-9.sslip.io ACME_EMAIL=you@example.com ./doctor.sh
```

**You should see** a list of checks ending in `ready`. Each problem has its fix beside it.

```bash
DOMAIN=203-0-113-9.sslip.io ACME_EMAIL=you@example.com RELEASE_SOURCE_REPOSITORY=<your organisation>/<your fork> ./bootstrap.sh
```

Leave `RELEASE_SOURCE_REPOSITORY` out if the repository is private; step 7 has the other way. Building takes 10 to 20
minutes. Use the GitHub workflow **deploy** instead if you would rather not build on the server
([deploy runbook](../deploy-runbook.md)).

**You should see** at the end a **setup token**, once, and an address ending in `/setup`. Open it:

1. Paste the token, choose a password of 12 characters or more, press **Enrol**.
2. The page shows a key, **once**. In the authenticator app choose "enter a key by hand" and type it. Keep a copy of
   it somewhere safe.
3. Sign in at `/login` with the password and the six digits.

**You should see** the console, asking you to set up this POS Cloud. An alert that the database's copies are behind
is correct: nothing is copied yet ([below](#before-the-first-real-sale)).

## 3. The store, in the console

**Turn the console to the language your staff read before you create the store** (it follows the browser's): the
starter's names, the kitchen stations and the reasons, are created in that language.

1. **Working in** (Đang làm việc tại), at the top → **New chain name** (Tên chuỗi mới) → **Create**.
2. **Open a store → Stores & brands → New store** (Mở cửa hàng → Cửa hàng & thương hiệu). Choose the
   **Country** first: Vietnam. Under *Start from*, choose the **starter of Vietnam** (Mẫu khởi đầu của Việt Nam); it stands at *Nothing* until you do.
   Create it. **You should see** "Filled in: 1 tax class, 5 rates, 5 reason codes, 2 stations": stay on the page until
   you do. Then check that the store is the one chosen at the top.
3. **Settings → Store profile and language** (Cài đặt): choose the country **again**, which fills the currency, the
   time zone and the rounding, and save the draft. Fill in the made-up company, and "Hóa đơn thử, không có giá trị"
   as the footer. Save it, then **Review & apply** (Xem & áp dụng) at the top → **Apply**.
   **Do this before the first sale: a store without a country opens no bill**, and its till says so on every screen.
4. **Menu** (Thực đơn): create two or three items with a tax class, create a menu, **Open items**, and add each with
   a price for **Dine-in**, for **Takeaway** and for **QR**. An item without a price in one of them is not sold there.
   Then choose the menu under **Menu to publish** and press **Publish**.
5. **Floor plan** (Sơ đồ bàn): add an area and a few tables. Call a table `1`, not "Bàn 1": the till writes "Bàn" itself.
   **Publish to store**.
6. **Settings → Sales channels and payment methods**: save both as they stand. **Settings → QR ordering**: turn it on. Then
   **Review & apply**.
7. **People** (Nhân sự): add yourself as a manager and one cashier. Each needs a staff code, a **PIN** of 4 to 8 digits
   and a role **at this store**. **Publish to store**.
8. **E-invoices** (Hóa đơn điện tử): **Allocate the next symbol** (Cấp ký hiệu tiếp theo).
9. To let a manager ask for a paid bill to be cancelled, set **Settings → E-invoices → Voiding a bill with an
   e-invoice** to **Manager asks HQ** (Quản lý gửi trụ sở duyệt) and apply it. Until then only the console can.
10. **Devices & activation** (Máy & kích hoạt): **New till**, "Quầy 1". Then **Add a printer** (Thêm máy in): its name
    and its address in the shop, such as `192.168.1.50`. **Approve** it, then **Publish to this store**.

**You should see** **Open a store** reading **8 of 8 steps** once the code of step 4 is issued.

## 4. The store computer

In **Devices & activation**: **Add a device** (Thêm thiết bị), a name such as "Máy chủ cửa hàng", kind *Till*, then
**Issue** (Cấp). The code is shown **once** and is for the store computer only, not for the tablet.

**Windows.** First bring the release into the cloud (step 7, points 1 and 2). Then **Stores & brands → your store →
For the technician → Download the setup file**. Do not rename it: its name says which store it is. Double-click it on
the store computer. Windows says that it protected your PC, because the file is not signed for Windows:
**More info → Run anyway**, then accept the administrator prompt. It opens the activation page by itself.

**Ubuntu 24.04.** Download the release's `pos-edge-v0.15.0-x86_64-unknown-linux-gnu.bin` and, from **For the technician**,
the installer. Skip the key it offers. Then:

```bash
sudo sh install-pos-edge.sh ./pos-edge-v0.15.0-x86_64-unknown-linux-gnu.bin
```

It fetches the font that Vietnamese receipts need (`fonts-dejavu-core`) from Ubuntu's own archive, so the computer
must be on the internet.

**You should see** the address to activate at, `http://<address>:8787/setup`. Open it, type the code, press
**Kích hoạt**. **You should see** "Đã kích hoạt" and then the page that pairs a till. Delete the installer file.

## 5. The till

1. On the tablet, open the **pairing link**. The store server writes a new one each time it starts: on Windows in
   `pairing-url.txt`, on Linux at the end of `journalctl -u pos-edge`. The link lives **five minutes** and pairs one
   device. For another one, restart the store server, or use **Thiết bị → Lấy mã ghép nối** on a paired till.
2. Sign in with the staff code and the PIN.
3. **Thiết bị**: choose "Quầy 1" and **Gắn máy này**. **You should see** "Máy này là quầy thu ngân Quầy 1."
4. Press **In thử**. **You should see** a test page come out, with Vietnamese letters that read correctly.

## 6. The first receipt

1. **Ca**: count the notes you start with, **Mở ca**.
2. **Quầy → Đơn mới → Mang về**, tap a dish, **Thanh toán**, **Nhận tiền mặt**. **You should see** "Đã thanh toán" and a
   receipt.
3. **Sơ đồ bàn**: tap a table, add dishes, **Gửi bếp**. Pair the phone or a second screen, sign in as the cook, and
   see the order under **Bếp**.
4. In the console's floor plan press **Load QR tokens** (Tải mã QR) and scan a table's code with a phone on mobile data.
   Order something. **You should see** the table become occupied on the till by itself, and the order under **Khách**.
5. Pull the network cable between the shop's router and the internet, and sell again. **You should see** a line saying
   that the head office is not reachable, and nothing else change.
6. **Ca**: count the drawer and close the shift. **You should see** "Chênh lệch 0₫".
7. In the console, **Reports** (Báo cáo). **You should see** the same figures within two minutes.

That is a working test store.

## 7. Updating

**The cloud.** On the server: `git pull`, then `./bootstrap.sh` again in `deploy/`. It keeps every secret and all data.
Before launch the database's text is sometimes changed in place; the new cloud then refuses to start, and its log names
[ADR-0350](../adr/0350-each-database-is-built-from-one-baseline-and-a-ledger-says-what-was-applied.md). That is
expected: [start over](#starting-over).

**The store server** updates itself from the cloud, never from GitHub:

1. Cut the release (step 1).
2. **Technical → OTA updates → Hosted releases** (Kỹ thuật → Cập nhật OTA → Tệp phát hành đang lưu): type `0.15.0`, without
   the `v`, and press **Fetch from the release**. **You should see** three files. For a private repository, or if the button
   says that no source is set, see the [release runbook](../release-runbook.md#cutting-a-release), step 5b.
3. On the same screen, with the store chosen at the top, under **Rollout placement**: ring **Fleet**, bucket `0`, **Save
   placement**. Once per store. **Without it the store never updates, and nothing says why.**
4. Under **Publish a rollout**: target version `0.15.0`, minimum ring **Fleet**, 100 percent, and the **signing key id**: the 16
   letters and digits at the end of the **first** line of your public key file. **Publish rollout**.
5. The store asks every ten minutes, and waits until fifteen minutes have passed without a sale and no table is open. To have it
   at once on a quiet store, restart the store server. It is away for a few seconds. **You should see** the new version beside
   the store in **Fleet**. An update that cannot start puts the old version back by itself.

## Starting over

- **Only the store.** Issue a new code under **Devices & activation**, and remove the store server's data on its computer:
  on Ubuntu `sudo systemctl stop pos-edge && sudo rm -rf /var/lib/pos-edge /etc/pos-edge`. Then step 4 again. Sales the
  cloud already has stay there.
- **Everything.** On the server, in `deploy/`:

  ```bash
  docker compose down
  docker volume ls -q --filter name=pgdata
  docker volume rm <the name it printed>
  ./bootstrap.sh
  ```

  **All chains, stores, people and sales are gone**, and you begin again at `/setup` with the same setup token
  (`sudo grep admin_setup_token secrets/cloud.toml`) and a new authenticator key. The store computer has to be
  installed and activated again too. If the copies below are on, run `./recovery/install.sh` once more.

  Do **not** use `docker compose down -v`: it also deletes the certificates, which are issued only a few times a
  week, and the object store, which `bootstrap.sh` then does not set up again.

## Before the first real sale

A test cloud without copies is acceptable; the console says **POS Cloud backups behind**, and it is right. Before a real
sale somebody has to do this once, as [`deploy/README.md`](../../deploy/README.md#continuous-backup) describes:

1. Rent **a second place** for the copies, with **another provider in the same country**.
2. On the server, `rclone config`: that place first, then a remote of type **crypt** over it. Let rclone make the password and
   the salt, and **keep both somewhere that is not the server**. Without them nobody can read the copies.
3. Write `secrets/backup.env` and run `./recovery/install.sh`. **You should see** the alert go away within a few minutes.
4. Practise a recovery on an empty server, with [After the server is lost](../deploy-runbook.md#after-the-server-is-lost).
   After it, **e-invoices are held** until a person compares the last numbers with the provider's and releases them:
   `docker compose exec pos_cloud pos-cloud einvoice held`, then `… einvoice release`.

Then [Go live](../go-live.md).

## What is known not to work yet

| | |
|---|---|
| Real e-invoices, card terminals and wallets | Sandbox or a note only |
| Pictures of dishes | They show in the console, not on the till and not on the guest's page |
| The Android and iPad apps, and POS Desktop | Not in a release. Use the browser |
| A cash drawer on a network printer | It opens only by USB |
| Finding a printer by itself | Type its address |
| The Windows setup file | It starts with a warning, because it is not signed for Windows |
| Rejecting a guest's order, and paying money in or out of the drawer | The starter has no reasons for them: add some under **Reason codes** (Mã lý do) first |

## When it goes wrong

| You see | Do this |
|---|---|
| The browser warns about the certificate | Port 80 or 443 is closed at the provider, or the name does not point at the server. `./doctor.sh` checks the rest |
| The setup token scrolled away | `sudo grep admin_setup_token deploy/secrets/cloud.toml` |
| The authenticator is lost | The [deploy runbook](../deploy-runbook.md), section 5, resets the administrator |
| The installer says the program cannot run on this Linux | It is older than Ubuntu 24.04. Nothing was changed |
| "Cửa hàng này chưa có quốc gia" on the till, and no bill opens | Step 3, point 3, and **Apply** |
| Nobody can sign in at the till | The person has no PIN, or no role at this store, or **Publish to store** was not pressed |
| **Thiết bị** lists no till or no printer | The page was open before the console published. Leave it and come back |
| Cash is refused | The device is not bound to a till: step 5, point 3 |
| The pairing link no longer works | It is older than five minutes: step 5, point 1 |
| Nothing prints | From the store computer, `ping` the printer. Then look at its address in **Devices & activation** and publish again |
| The guest's page says that ordering is off | Step 3, point 6, or a dish without a **QR** price |

## Proving that this page is still true

`tools/test-store/walk.sh` does the steps above on one Linux machine with Docker: a cloud from `bootstrap.sh`, a computer with
systemd, three browsers and a stand-in printer. It needs no account and removes what it made. It cannot try a certificate
from Let's Encrypt, the GitHub workflows, Windows, a tablet or a real printer. CI does not run it.
