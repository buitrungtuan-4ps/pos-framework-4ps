// Specimen data for the component gallery (`./Gallery.tsx`): fake dishes and fake sentences, never a
// real person, store or bill. It is data the way a test fixture is, not copy an operator reads: the
// gallery is built only outside production (`../../main.tsx`), so nothing here ships. The long
// Vietnamese strings are there on purpose, to show a component with text 30% longer than English
// (`docs/ui-ux.md` §1 principle 10).

import type { ChoiceRow } from "../../state/line-choices";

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

/** A manager's badge and PIN fields, named the long way. */
export const PIN_LABELS = { code: "Mã nhân viên của quản lý", pin: "Mã PIN của quản lý" } as const;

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
