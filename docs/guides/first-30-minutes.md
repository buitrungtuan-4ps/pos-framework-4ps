# The first 30 minutes for a partner

**Status** Accepted · **Owner** @maintainers-architecture · **Last reviewed** 2026-12-09

From nothing to a first test sale you can see in the reports, in about 30 minutes. For a partner
opening a store or a market on a cloud that HQ already runs: you have a console account, and a
store machine (or a laptop standing in for one) on which the store server `pos_edge` is installed.
Use fake data only: a test store, a test person, test prices.

> **Tóm tắt (tiếng Việt).** Trang này dẫn đối tác từ con số không tới hóa đơn thử đầu tiên trong
> khoảng 30 phút: (1) đăng nhập console bằng mật khẩu và mã 6 số; (2) **Tạo cửa hàng**, chọn
> **quốc gia trước**, xem gói quốc gia điền gì, đặt tên, chọn mẫu của nước đó hoặc sao chép thiết lập từ một cửa hàng;
> (3) điền **Cài đặt → Hồ sơ cửa hàng và ngôn ngữ**, **Thực đơn**, **Nhân sự** (một người có vai trò và mã PIN), cấp
> ký hiệu ở **Hóa đơn điện tử** nếu là cửa hàng Việt Nam, tạo một **máy POS**, rồi bấm **Xem & áp
> dụng → Áp dụng** cho tới khi **Mở cửa hàng** báo 8/8; (4) ở **Máy & kích hoạt** cấp mã kích
> hoạt, nhập mã ở trang `/setup` của máy chủ cửa hàng, ghép máy bán hàng bằng mã 6 số, đăng nhập
> bằng mã nhân viên và PIN, gắn máy với máy POS; (5) **Ca → Mở ca**, rồi **Quầy → Đơn mới → Mang
> về**, chọn món, **Thanh toán → Nhận tiền mặt**; (6) xem doanh thu ở **Báo cáo**. Mọi bước đã được
> làm thử trên bản demo (dữ liệu giả). Kết nối hệ thống ngoài: xem
> [Tích hợp với API](integrate-with-the-api.md).

The words below are the Vietnamese console and till, with the English in brackets. Every step was
walked on the demo stack on 2026-12-09 with fake data (REPORT §16, shots `al-g*`).

## 1. Sign in to the console (2 minutes)

Open the console address HQ gave you, at **https**, and go to `/login`. Type your password and the
6-digit code from your authenticator app, then **Đăng nhập** (*Sign in*). At the top, choose the
tenant you work in.

## 2. Create the store, country first (5 minutes)

**Mở cửa hàng → Cửa hàng & thương hiệu → Tạo cửa hàng** (*Open a store → Stores & brands → New
store*).

1. **Quốc gia** (*Country*) comes first. Once it is chosen, the wizard lists what that country's pack
   sets up: the currency, whether prices are quoted with tax, the caption the tax registration
   prints under ("MST", "登録番号", "GSTIN"), the timezone, the receipt sections the law requires
   and, for Vietnam only, that each issuing point needs an e-invoice symbol
   ([ADR-0269](../adr/0269-the-console-shows-a-countrys-content-from-its-pack.md)).
2. **Tên** (*Name*): a test name, such as "Cửa hàng thử (giả)". **Thương hiệu** (*Brand*) is optional.
3. **Thiết lập ban đầu** (*Starting setup*): nothing, the preset for that country (the Vietnam
   starter preset is offered only for Vietnam), or **Sao chép thiết lập từ cửa hàng …** (*Copy the setup
   of …*), another store. A copy never copies people, the legal entity, devices, the e-invoice symbol or any
   credential.
4. **Tạo cửa hàng** (*Create store*). The closing step says what was filled in and what waits in
   the Áp dụng bar, and links the next steps for this store.

## 3. Give the store what it sells with, and apply it (8 minutes)

Each screen below is in the console menu. Choose the new store at the top first.

- **Cài đặt → Hồ sơ cửa hàng và ngôn ngữ** (*Settings → Store profile and language*): the country
  fills the currency, timezone and rounding; add the legal entity's name, address and tax code, save
  each draft and apply it.
- **Thực đơn** (*Menu*): a menu with at least one priced item, applied to the store.
- **Nhân sự** (*People*): **Thêm nhân viên** (*Add employee*) with a code, such as `A01`, a PIN,
  and a role at this store. **Thêm vai trò mẫu** (*Add role presets*) gives you the eight presets if
  the tenant lacks them; a role with the manager's rights can open a shift.
- **Hóa đơn điện tử** (*E-invoices*), for a Vietnamese store: allocate the store's symbol. A store
  in another country reads that its pack numbers no e-invoice by symbol.
- **Máy & kích hoạt** (*Devices & activation*): create one till (**máy POS**), such as "Quầy 1",
  because a new store keeps a drawer for each till and takes cash only at a device bound to one.

Then, in the bar under the breadcrumb, **Xem & áp dụng → Áp dụng** (*Review & apply → Apply*).
**Mở cửa hàng** (*Open a store*) shows each of its eight steps ✓ or ✗; carry on when it reads
**8/8 bước**.

## 4. Activate the store server, pair a till, sign in (8 minutes)

1. **Máy & kích hoạt → Thêm thiết bị** (*Add device*) for the store server, then **Phát hành mã
   kích hoạt** (*Issue activation code*). The code is shown once.
2. On the store machine, open the store server's **`/setup`** page, type the code under **Mã kích
   hoạt** and press **Kích hoạt** (*Activate*). It restarts and says **Đã kích hoạt**
   (*Activated*).
3. **Pair the till.** The store server writes a pairing link, `http://<address>:8787/pair?code=NNNNNN`,
   to its log at every start (on Windows, also to `pairing-url.txt`;
   [Bring a store online](bring-a-store-online.md), step 5). Open it on the till and press **Ghép
   nối** (*Pair*). The code lives five minutes and pairs one device; a manager gets the next one on
   a paired till under **Thiết bị → Lấy mã ghép nối**.
4. **Đăng nhập** (*Sign in*) with **Mã nhân viên** (*Staff code*) and **Mã PIN**.
5. **Thiết bị** (*Devices*) → **Máy này** (*This device*): choose "Quầy 1", then **Gắn máy này với
   Quầy 1** (*Bind this device to Quầy 1*).

## 5. The first sale (3 minutes)

1. **Ca → Mở ca** (*Shift → Open shift*), with the float you counted, or 0₫ for a test.
2. **Quầy → Đơn mới → Mang về** (*Counter → New order → Take away*), and tap an item.
3. **Thanh toán** (*Take payment*). An order nobody sent to the kitchen asks first: **Gửi bếp và
   thanh toán** (*Send and pay*). Then **Nhận tiền mặt** (*Take cash*). The till says **Đã thanh
   toán** with the bill's number and, in Vietnam, its e-invoice number.

## 6. See it in the reports (2 minutes)

In the console, choose the store and open **Báo cáo** (*Reports*). Within a minute of the sale the
figures show it: revenue, one bill, tax. **Tổng quan cửa hàng** (*Store overview*) shows the store
online, its configuration current and, under **Tích hợp**, whether its integrations work.

## Next

- Connecting another system (a marketplace, an ERP, an analytics tool): [Integrate with the
  API](integrate-with-the-api.md). Each connection's health, its last error and **Thử kết nối**
  (*Test connection*) are on **Kết nối → Tích hợp**
  ([ADR-0270](../adr/0270-each-integration-shows-its-health-and-can-be-tested.md)).
- Installing a real store machine, the files it needs and replacing it: [Bring a store
  online](bring-a-store-online.md), [Replace a store box](replace-a-store-box.md).
- A new country's tax and receipts: [Add a country module](add-a-country-module.md).
