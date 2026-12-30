// Specimen data for the component gallery (`./Gallery.tsx`): fake dishes and fake sentences, never a
// real person, store or bill. It is data the way a test fixture is, not copy an operator reads: the
// gallery is built only outside production (`../../main.tsx`), so nothing here ships. The long
// Vietnamese strings are there on purpose, to show a component with text 30% longer than English
// (`docs/ui-ux.md` §1 principle 10).

import en from "../../i18n/en.json";
import ja from "../../i18n/ja.json";
import vi from "../../i18n/vi.json";
import type { ChoiceRow } from "../../state/line-choices";
import type { NavItem } from "../Nav";

/** A dish name, short and long. */
export const DISHES = ["Margherita", "Pizza phô mai burrata cà chua bi nướng lò củi", "Iced tea", "Tiramisu"] as const;

/** A long table's bill: more lines than a specimen's box shows, so its region scrolls. */
export const BILL_LINES: readonly string[] = Array.from({ length: 12 }, (_, index) => `${index + 1} × ${DISHES[index % DISHES.length] ?? ""}`);

/** A refusal's sentence, as the edge would word one. */
export const REFUSAL = "Không thể thực hiện: hóa đơn đã được thanh toán trên một quầy thu ngân khác.";

/** A delivery vendor's name. */
export const VENDOR = "Example Delivery";

/** What a pad is named for a screen reader. */
export const PAD_LABEL = "Mã nhân viên";

/** Button labels: an act, a way out, and a money act in its long Vietnamese form. */
export const BUTTON_LABELS = { primary: "Xác nhận", secondary: "Hủy", quiet: "Giảm giá", money: "Nhận tiền mặt 1.250.000 ₫", danger: "Ngừng dùng thiết bị này" } as const;

/** A sheet's title and body, and a dialog's title, the Vietnamese long. */
export const SHEET_TEXT = {
  title: "Hủy món đã gửi bếp: Pizza phô mai burrata",
  approval: "Quản lý duyệt",
  body: ["Khách đổi ý", "Món ra sai", "Nhà bếp làm hỏng món, phải làm lại từ đầu", "Hết nguyên liệu"],
} as const;

/** A manager's badge and PIN fields, named the long way. */
export const PIN_LABELS = { code: "Mã nhân viên của quản lý", pin: "Mã PIN của quản lý" } as const;

/** A store's reasons for an act, one long enough to wrap. */
export const REASONS = SHEET_TEXT.body.map((label, index) => ({ id: `reason-${index}`, label }));

/** A line's options, two levels deep, one marked for the kitchen. */
export const CHOICE_ROWS: readonly ChoiceRow[] = [
  { key: "a", text: "Size L", depth: 1, kitchenOnly: false },
  { key: "b", text: "Extra cheese", depth: 2, kitchenOnly: false },
  { key: "c", text: "Ít đá, không đường, mang về", depth: 1, kitchenOnly: true },
];

/** A bill's arithmetic, already formatted. */
export const CHECK_ROWS = [
  { label: "Subtotal", amount: "245.000" },
  { label: "Giảm giá thành viên", amount: "24.500", minus: true },
] as const;

/** A kitchen ticket: whose food, how long it has waited (on time and late), and its dishes. */
export const TICKET = {
  heading: "Bàn 12 · Bếp nướng",
  age: "4:05",
  lateAge: "12:48",
  dishes: ["2× Margherita", "Pizza phô mai burrata cà chua bi nướng lò củi"],
  foot: "Chạm để hoàn tất",
  act: "Mang ra hết",
} as const;

/** Cash presets as the pay screen words them, amounts already formatted. */
export const TENDERS = { exact: "Vừa đủ", due: "245.000₫", note: "500.000₫", other: "Số tiền khác", none: "Không tip", tip: "10%", tipAmount: "24.500₫" } as const;

/** A keypad's words and the field it is bound to, named the long way. */
export const KEYPAD = { label: "Bàn phím số", clear: "Xóa số tiền", clearShort: "C", backspace: "Xóa chữ số cuối", field: "Khách đưa" } as const;

/** A discount's modes, short and long. */
export const SEGMENTS = {
  label: "Cách nhập giảm giá",
  two: [
    { value: "amount", label: "Số tiền" },
    { value: "rate", label: "%" },
  ],
  three: [
    { value: "amount", label: "Theo số tiền cố định" },
    { value: "rate", label: "Theo phần trăm hóa đơn" },
    { value: "line", label: "Theo món" },
  ],
} as const;

/** The device classes a specimen is drawn on, as the root's `data-device-class` names them. */
export const CLASSES = ["phone", "tablet", "terminal"] as const;

/** The themes a specimen is drawn in. */
export const THEMES = ["light", "dark"] as const;

/** The nav's destinations: one the signed-in person is not offered, which the nav leaves out. */
export const NAV_ITEMS: readonly NavItem[] = [
  { href: "/", label: "Floor" },
  { href: "/counter", label: "Counter" },
  { href: "/kds", label: "Kitchen", allowed: () => false },
  { href: "/today", label: "Today" },
  { href: "/shift", label: "Shift" },
];

/** The same destinations in long Vietnamese. */
export const NAV_ITEMS_LONG: readonly NavItem[] = [
  { href: "/", label: "Sơ đồ bàn" },
  { href: "/counter", label: "Quầy mang về" },
  { href: "/guests", label: "Đơn khách đặt" },
  { href: "/today", label: "Hôm nay" },
  { href: "/shift", label: "Ca làm việc" },
  { href: "/devices", label: "Thiết bị" },
];

/** What the nav is named for a screen reader. */
export const NAV_LABEL = "Màn hình";

/** The screen the nav's specimens are drawn on. */
export const NAV_SHOWN = "/shift";

/** Menu tiles: a price, a repeat-tapped dish with its badge, a long name, a dish run out of. */
export const MENU_TILES = [
  { label: DISHES[0], detail: "185.000" },
  { label: DISHES[2], detail: "45.000", badge: "×2" },
  { label: DISHES[1], detail: "320.000", badge: "×12" },
  { label: DISHES[3], detail: "Hết món", struck: true },
] as const;

/** A region's error state: what it says, and its button, the Vietnamese long. */
export const REGION_TEXT = { message: "Không hiển thị được phần này của màn hình.", retry: "Thử lại" } as const;
/** Amounts and the store styles they are drawn in: Vietnam's marks and symbol, a symbol before a fraction, and no symbol published. */
export const AMOUNTS = {
  vn: { exponent: 0, format: { decimal_separator: ",", group_separator: ".", digits_per_group: 3, currency_symbol: "₫", symbol_position: "SYMBOL_POSITION_AFTER" } },
  us: { exponent: 2, format: { decimal_separator: ".", group_separator: ",", digits_per_group: 3, currency_symbol: "$", symbol_position: "SYMBOL_POSITION_BEFORE" } },
  bare: { exponent: 0, format: { decimal_separator: ".", group_separator: ",", digits_per_group: 3 } },
  rows: [
    { style: "vn", amount: { currency_code: "VND", amount_minor: 1_250_000 } },
    { style: "vn", amount: { currency_code: "VND", amount_minor: -49_000 } },
    { style: "us", amount: { currency_code: "USD", amount_minor: 123_456 } },
    { style: "bare", amount: { currency_code: "JPY", amount_minor: 1_000 } },
  ],
} as const;

/** A stepper's count and its keys' names, the long way. */
export const STEPPER = { one: "1", many: "12", fewer: "Bớt một Pizza phô mai burrata cà chua bi", remove: "Bỏ Pizza phô mai burrata cà chua bi", more: "Thêm một Pizza phô mai burrata cà chua bi" } as const;

/** A row menu's name and its acts, the long way. */
export const ROW_MENU = { label: "Tùy chọn cho Pizza phô mai burrata cà chua bi", acts: ["Đổi giá", "Hủy món đã gửi bếp"] } as const;

/** The bill bar's summary, its total inside the one string as the order screen words it. */
export const BILL_SUMMARY = "12 món · 2.940.000₫";

/**
 * The longest string in each of the till's catalogues, by key: a package's button draws any of them
 * as its label, so the specimen draws the longest of every language at the narrowest device class,
 * where it must wrap and never be cut (ADR-0334 decision 6). Computed, so a longer string added to a
 * catalogue is the one drawn. `tests/kit.spec.mjs` computes the same and checks the specimen's.
 */
export const LONGEST_LABELS: readonly { key: string; text: string }[] = [en, vi, ja].map((catalogue) =>
  Object.entries(catalogue as Record<string, string>).reduce(
    (longest, [key, text]) => (text.length > longest.text.length ? { key, text } : longest),
    { key: "", text: "" },
  ),
);
