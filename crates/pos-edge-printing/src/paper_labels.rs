// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The words a receipt, a pre-bill, a shift report and a kitchen ticket are printed in.
//!
//! The till's screens translate through their catalogue. Paper had no catalogue at all: every label
//! was English, so a Vietnamese guest's receipt said "Subtotal" and "Tax 10.00%" in a shop whose
//! menu, cashier and law are Vietnamese. The store's language is already on the session
//! (`display_language`, from the `locale` node), and this is the table it picks from.
//!
//! # English whenever the box cannot draw the language
//!
//! An ESC/POS printer has no Vietnamese in its character set, and a line the box cannot rasterise
//! refuses the whole document (ADR-0102). A label is the one part of a receipt the store did not
//! write, so it must never be the part that stops one printing. When this box has no fonts, the
//! labels fall back to English and stay printable, whatever the language says.
//!
//! A language without a table here reads English too. Adding one is adding a table to [`TABLES`].

/// Every fixed word a bill document or a shift report prints.
#[derive(Debug, PartialEq, Eq)]
pub struct PaperLabels {
    /// The language tag the table is written in, as a translation map keys it: what a name the
    /// store wrote in several languages, such as a void reason's, is printed in beside these labels.
    pub language: &'static str,
    /// The heading of a check printed before payment.
    pub pre_bill: &'static str,
    /// The line under a pre-bill's total, so it is not taken for a receipt.
    pub not_a_receipt: &'static str,
    /// The heading under a copy's receipt number, so a copy is never taken for a second sale
    /// ([ADR-0164](../../../docs/adr/0164-a-receipt-is-reprinted-as-a-marked-copy-and-every-reprint-is-counted.md)).
    pub copy: &'static str,
    /// The word before a copy's number and the time it was printed.
    pub reprint: &'static str,
    /// The corporate buyer's line on a B2B invoice, before their name.
    pub bill_to: &'static str,
    /// The e-invoice number's line on a receipt whose settle issued one (ADR-0242).
    pub einvoice_number: &'static str,
    /// The line before the code a guest looks the e-invoice up by (ADR-0242).
    pub einvoice_lookup: &'static str,
    /// What the e-invoice number's line says while the vendor has not yet given it (ADR-0251).
    pub einvoice_number_pending: &'static str,
    /// The sum of the lines.
    pub subtotal: &'static str,
    /// Money taken off.
    pub discount: &'static str,
    /// Items given free.
    pub comps: &'static str,
    /// A service charge.
    pub service_charge: &'static str,
    /// A tax rate's line, before the rate.
    pub tax: &'static str,
    /// The cash rounding adjustment.
    pub rounding: &'static str,
    /// The heading of a closed shift's report.
    pub shift_report: &'static str,
    /// The float the drawer opened with.
    pub opening_float: &'static str,
    /// The cash taken during the shift.
    pub cash_taken: &'static str,
    /// Cash put into the drawer outside a sale (ADR-0165).
    pub paid_in: &'static str,
    /// Cash taken out of the drawer outside a sale.
    pub paid_out: &'static str,
    /// What the drawer should hold.
    pub expected_in_drawer: &'static str,
    /// What was counted.
    pub counted: &'static str,
    /// Counted less expected.
    pub variance: &'static str,
    /// The verdict when the drawer is short.
    pub short: &'static str,
    /// The verdict when it balances.
    pub balanced: &'static str,
    /// The verdict when it is over.
    pub over: &'static str,
    /// The heading over the store's totals on a slip for several drawers closed at once.
    pub store_totals: &'static str,
    /// The heading over a shift's tax by component and rate, on its report (ADR-0168 decision 5).
    pub tax_by_component: &'static str,
    /// What a kitchen ticket prints for a guest note the edge no longer holds — it restarted since
    /// the note was written ([ADR-0157](../../../docs/adr/0157-a-guest-note-lives-in-the-stores-memory-for-the-service.md)).
    pub note_lost: &'static str,
    /// The mark on a copy of a receipt whose bill was voided after it was paid, and the heading of
    /// the slip that voids it
    /// ([ADR-0184](../../../docs/adr/0184-a-settled-bill-is-voided-whole-not-refunded.md)).
    pub void: &'static str,
    /// The slip's title: a paid bill voided whole.
    pub bill_voided: &'static str,
    /// What the guest had paid, on the slip.
    pub amount: &'static str,
    /// The reason the void cited.
    pub reason: &'static str,
    /// A yes-or-no custom field's yes, on a receipt template (ADR-0207).
    pub yes: &'static str,
    /// Its no.
    pub no: &'static str,
    /// The till the void was done at.
    pub till: &'static str,
    /// When it was voided.
    pub time: &'static str,
    /// The cash handed back from the drawer.
    pub cash_returned: &'static str,
    /// What was paid by card or another tender, which the till records as reversed and the cashier
    /// gives back on the terminal, before the amount.
    pub card_to_reverse: &'static str,
    /// The reminder under it: the till does not drive the terminal (ADR-0184 decision 6).
    pub reverse_on_terminal: &'static str,
    /// The cash a shift's drawer handed back for bills voided after payment, on its report.
    pub voided_after_payment: &'static str,
    /// The heading over a count's rows, note by note (ADR-0186).
    pub count_by_denomination: &'static str,
    /// What a count's rows do not name.
    pub uncounted: &'static str,
    /// Cash taken from the drawer to the safe, apart from the paid out (ADR-0186).
    pub dropped_to_safe: &'static str,
    /// The heading of an X, which says it closes nothing (ADR-0187 decision 4).
    pub x_not_a_close: &'static str,
    /// What a shift's settled bills came to, on its X.
    pub sales: &'static str,
    /// The line over a store's X once every drawer of the day is closed (decision 5).
    pub all_tills_closed: &'static str,
    /// When the shift opened.
    pub opened_at: &'static str,
    /// When it closed.
    pub closed_at: &'static str,
    /// How many bills it settled.
    pub bills: &'static str,
    /// Cash, in the shift's tender mix.
    pub tender_cash: &'static str,
    /// Card, in the tender mix.
    pub tender_card: &'static str,
    /// A scan-to-pay wallet, in the tender mix.
    pub tender_qr: &'static str,
    /// Every other tender, in the tender mix.
    pub tender_other: &'static str,
    /// Before a delivery app's name, for what was paid in that app (ADR-0259 decision 5).
    pub tender_paid_via: &'static str,
    /// The heading over an X's lines by channel and order type (ADR-0259 decision 4, ADR-0260).
    pub x_by_channel: &'static str,
    /// The heading over the same lines summed by order type.
    pub x_by_order_type: &'static str,
    /// The heading over the same lines summed by base kind
    /// ([ADR-0261](../../../docs/adr/0261-reports-group-by-base-kind-and-the-mix-shows-ordered-and-sold.md)
    /// decision 2), in everyday words: "TỔNG THEO ĂN TẠI CHỖ / MANG VỀ / GIAO HÀNG". Each row under
    /// it is the base kind's own name, with no "(all)" after it (UX Phase 1, owner decision).
    pub x_by_base_kind: &'static str,
    /// The built-in sources and order types by token, for a line the store's lists leave unnamed;
    /// the last entry of each, under the empty token, names any other.
    pub sale_tokens: &'static [(&'static str, &'static str)],
    /// The heading of a handover slip (ADR-0187 decision 3).
    pub handover: &'static str,
    /// What the outgoing shift counted out of the drawer.
    pub counted_out: &'static str,
    /// What the incoming shift counted in, its float.
    pub counted_in: &'static str,
    /// The incoming count less the outgoing one.
    pub handover_difference: &'static str,
    /// The heading of a delivery slip
    /// ([ADR-0215](../../../docs/adr/0215-a-delivery-order-names-its-vendor.md) decision 3).
    pub delivery: &'static str,
    /// The line before the recipient's name and address on it.
    pub deliver_to: &'static str,
    /// The word before the recipient's phone number.
    pub phone: &'static str,
    /// The heading of an order check: every line of one fire on one slip, for the pass or a runner
    /// ([ADR-0297](../../../docs/adr/0297-a-print-is-bound-to-its-trigger-template-printer-and-copies.md)
    /// decision 1).
    pub order_check: &'static str,
    /// The heading of the page a manager prints to check a printer.
    pub printer_test: &'static str,
    /// Before the printer's name, on it.
    pub printer: &'static str,
    /// Before the address the edge reached it at.
    pub address: &'static str,
    /// Before when it was printed.
    pub printed: &'static str,
    /// Before a few characters of a language the store prints in, with its tag.
    pub text_sample: &'static str,
    /// In place of the characters, where this box has no font for them.
    pub no_font: &'static str,
}

/// English, and the fallback for every case the module documentation names.
pub static ENGLISH: PaperLabels = PaperLabels {
    language: "en",
    pre_bill: "PRE-BILL",
    not_a_receipt: "Not a receipt",
    copy: "COPY",
    reprint: "Reprint",
    bill_to: "Bill to",
    einvoice_number: "E-invoice no.",
    einvoice_lookup: "Lookup code",
    einvoice_number_pending: "Number pending",
    subtotal: "Subtotal",
    discount: "Discount",
    comps: "Comps",
    service_charge: "Service charge",
    tax: "Tax",
    rounding: "Rounding",
    shift_report: "SHIFT REPORT",
    opening_float: "Opening float",
    cash_taken: "Cash taken",
    paid_in: "Paid in",
    paid_out: "Paid out",
    expected_in_drawer: "Expected in drawer",
    counted: "Counted",
    variance: "Variance",
    short: "Short",
    balanced: "Balanced",
    over: "Over",
    store_totals: "STORE TOTALS",
    tax_by_component: "TAX BY COMPONENT",
    note_lost: "A note was written - ask the server",
    void: "VOID",
    bill_voided: "BILL VOIDED",
    amount: "Amount",
    reason: "Reason",
    yes: "Yes",
    no: "No",
    till: "Till",
    time: "Time",
    cash_returned: "Cash returned",
    card_to_reverse: "Card and other",
    reverse_on_terminal: "Reverse it on the card terminal",
    voided_after_payment: "Voided after payment",
    count_by_denomination: "COUNT BY NOTE",
    uncounted: "Other / uncounted",
    dropped_to_safe: "Dropped to safe",
    x_not_a_close: "X - NOT A CLOSE",
    sales: "Sales",
    all_tills_closed: "ALL TILLS CLOSED FOR THE DAY",
    opened_at: "Opened",
    closed_at: "Closed",
    bills: "Bills",
    tender_cash: "Cash",
    tender_card: "Card",
    tender_qr: "QR",
    tender_other: "Other",
    tender_paid_via: "Paid via",
    x_by_channel: "BY CHANNEL AND TYPE",
    x_by_order_type: "BY ORDER TYPE",
    x_by_base_kind: "TOTALS BY DINE-IN / TAKE-AWAY / DELIVERY",
    sale_tokens: &[
        ("SALE_SOURCE_POS", "Store POS"),
        ("SALE_SOURCE_QR", "QR order"),
        ("SALE_SOURCE_KIOSK", "Kiosk"),
        ("SALE_SOURCE_API", "API"),
        ("ORDER_TYPE_DINE_IN", "Dine-in"),
        ("ORDER_TYPE_TAKEAWAY", "Take-away"),
        ("ORDER_TYPE_DELIVERY", "Delivery"),
        ("ORDER_TYPE_UNSPECIFIED", "Type not recorded"),
        ("", "Other"),
    ],
    handover: "SHIFT HANDOVER",
    counted_out: "Counted out",
    counted_in: "Counted in",
    handover_difference: "Difference",
    delivery: "DELIVERY",
    deliver_to: "Deliver to",
    phone: "Phone",
    order_check: "ORDER CHECK",
    printer_test: "PRINTER TEST",
    printer: "Printer",
    address: "Address",
    printed: "Printed",
    text_sample: "Text sample",
    no_font: "no font on this store PC, so it will not print",
};

/// Vietnamese, in the words a Vietnamese receipt and cash-up sheet use.
pub static VIETNAMESE: PaperLabels = PaperLabels {
    language: "vi",
    pre_bill: "PHIẾU TẠM TÍNH",
    not_a_receipt: "Không phải hóa đơn thanh toán",
    copy: "BẢN SAO",
    reprint: "In lại lần",
    bill_to: "Người mua",
    einvoice_number: "Số HĐĐT",
    einvoice_lookup: "Mã tra cứu",
    einvoice_number_pending: "Chờ cấp số",
    subtotal: "Tạm tính",
    discount: "Giảm giá",
    comps: "Miễn phí",
    service_charge: "Phí dịch vụ",
    tax: "Thuế",
    rounding: "Làm tròn",
    shift_report: "BÁO CÁO CA",
    opening_float: "Tiền đầu ca",
    cash_taken: "Tiền mặt thu",
    paid_in: "Thu ngoài bán hàng",
    paid_out: "Chi ngoài bán hàng",
    expected_in_drawer: "Tiền trong két dự kiến",
    counted: "Đã đếm",
    variance: "Chênh lệch",
    short: "Thiếu",
    balanced: "Khớp",
    over: "Thừa",
    store_totals: "TỔNG CỬA HÀNG",
    tax_by_component: "THUẾ THEO THÀNH PHẦN",
    note_lost: "Có ghi chú - hỏi nhân viên phục vụ",
    void: "ĐÃ HỦY",
    bill_voided: "HÓA ĐƠN ĐÃ HỦY",
    amount: "Số tiền",
    reason: "Lý do",
    yes: "Có",
    no: "Không",
    till: "Quầy",
    time: "Thời gian",
    cash_returned: "Tiền mặt trả lại",
    card_to_reverse: "Thẻ và hình thức khác",
    reverse_on_terminal: "Hoàn tiền trên máy quẹt thẻ",
    voided_after_payment: "Hủy sau thanh toán",
    count_by_denomination: "ĐẾM THEO MỆNH GIÁ",
    uncounted: "Khác / không đếm",
    dropped_to_safe: "Nộp két",
    x_not_a_close: "X - KHÔNG PHẢI CHỐT CA",
    sales: "Doanh thu",
    all_tills_closed: "TẤT CẢ QUẦY ĐÃ ĐÓNG CA",
    opened_at: "Mở ca",
    closed_at: "Chốt ca",
    bills: "Số hóa đơn",
    tender_cash: "Tiền mặt",
    tender_card: "Thẻ",
    tender_qr: "QR",
    tender_other: "Khác",
    tender_paid_via: "Trả qua",
    x_by_channel: "THEO KÊNH VÀ LOẠI ĐƠN",
    x_by_order_type: "THEO LOẠI ĐƠN",
    x_by_base_kind: "TỔNG THEO ĂN TẠI CHỖ / MANG VỀ / GIAO HÀNG",
    sale_tokens: &[
        ("SALE_SOURCE_POS", "POS tại quầy"),
        ("SALE_SOURCE_QR", "Gọi món bằng QR"),
        ("SALE_SOURCE_KIOSK", "Kiosk"),
        ("SALE_SOURCE_API", "API"),
        ("ORDER_TYPE_DINE_IN", "Ăn tại chỗ"),
        ("ORDER_TYPE_TAKEAWAY", "Mang về"),
        ("ORDER_TYPE_DELIVERY", "Giao hàng"),
        ("ORDER_TYPE_UNSPECIFIED", "Chưa ghi loại đơn"),
        ("", "Khác"),
    ],
    handover: "GIAO CA",
    counted_out: "Ca trước đếm giao",
    counted_in: "Ca sau đếm nhận",
    handover_difference: "Chênh lệch giao ca",
    delivery: "GIAO HÀNG",
    deliver_to: "Giao đến",
    phone: "Điện thoại",
    order_check: "PHIẾU GỌI MÓN",
    printer_test: "IN THỬ MÁY IN",
    printer: "Máy in",
    address: "Địa chỉ",
    printed: "In lúc",
    text_sample: "Chữ mẫu",
    no_font: "máy tính cửa hàng không có phông chữ này nên không in được",
};

/// Japanese, in the words a Japanese restaurant's receipt and register close (点検・精算) use.
///
/// A Japanese register calls an X a 点検 and a close a 精算, a drop to the safe a 中間回収, and a
/// copy of a receipt a 控え; the order check is 注文確認. CJK prints only where this box holds a
/// Japanese face ([`pos_render`]'s start-up coverage line names it), as Vietnamese needs its marks.
pub static JAPANESE: PaperLabels = PaperLabels {
    language: "ja",
    pre_bill: "仮伝票",
    not_a_receipt: "領収書ではありません",
    copy: "控え",
    reprint: "再発行",
    bill_to: "宛名",
    einvoice_number: "電子インボイス番号",
    einvoice_lookup: "照会コード",
    einvoice_number_pending: "番号発行待ち",
    subtotal: "小計",
    discount: "値引",
    comps: "サービス品",
    service_charge: "サービス料",
    tax: "消費税",
    rounding: "端数調整",
    shift_report: "精算レポート",
    opening_float: "釣銭準備金",
    cash_taken: "現金売上",
    paid_in: "入金",
    paid_out: "出金",
    expected_in_drawer: "理論在高",
    counted: "実在高",
    variance: "過不足",
    short: "不足",
    balanced: "過不足なし",
    over: "過剰",
    store_totals: "店舗合計",
    tax_by_component: "税内訳",
    note_lost: "備考あり - 担当者に確認してください",
    void: "取消",
    bill_voided: "会計取消",
    amount: "金額",
    reason: "理由",
    yes: "はい",
    no: "いいえ",
    till: "レジ",
    time: "日時",
    cash_returned: "現金返金",
    card_to_reverse: "カード・その他",
    reverse_on_terminal: "カード端末で取消してください",
    voided_after_payment: "会計後取消",
    count_by_denomination: "金種別内訳",
    uncounted: "その他・未計数",
    dropped_to_safe: "中間回収",
    x_not_a_close: "X 点検 - 精算ではありません",
    sales: "売上",
    all_tills_closed: "本日の全レジ精算済み",
    opened_at: "開始",
    closed_at: "終了",
    bills: "会計件数",
    tender_cash: "現金",
    tender_card: "カード",
    tender_qr: "QR",
    tender_other: "その他",
    tender_paid_via: "決済",
    x_by_channel: "チャネル別・注文種別",
    x_by_order_type: "注文種別",
    x_by_base_kind: "店内 / テイクアウト / デリバリー別合計",
    sale_tokens: &[
        ("SALE_SOURCE_POS", "店舗POS"),
        ("SALE_SOURCE_QR", "QRオーダー"),
        ("SALE_SOURCE_KIOSK", "キオスク"),
        ("SALE_SOURCE_API", "API"),
        ("ORDER_TYPE_DINE_IN", "店内"),
        ("ORDER_TYPE_TAKEAWAY", "テイクアウト"),
        ("ORDER_TYPE_DELIVERY", "デリバリー"),
        ("ORDER_TYPE_UNSPECIFIED", "注文種別なし"),
        ("", "その他"),
    ],
    handover: "シフト引継ぎ",
    counted_out: "前シフト計数",
    counted_in: "次シフト計数",
    handover_difference: "引継ぎ差額",
    delivery: "デリバリー",
    deliver_to: "お届け先",
    phone: "電話",
    order_check: "注文確認",
    printer_test: "プリンターテスト",
    printer: "プリンター",
    address: "接続先",
    printed: "印刷日時",
    text_sample: "文字見本",
    no_font: "この店舗PCにフォントがないため印刷できません",
};

/// Every table: one for each of [`pos_proto::printing::PaperLanguage::ALL`] (ADR-0371). `cargo xtask
/// i18n` fails when a supported interface language has none.
static TABLES: [&PaperLabels; 3] = [&ENGLISH, &VIETNAMESE, &JAPANESE];

impl PaperLabels {
    /// The labels for a store printing in `language` (a BCP 47 tag, `vi` or `vi-VN`), on a box that
    /// can or cannot rasterise text its printer has no characters for.
    #[must_use]
    pub fn for_store(language: Option<&str>, can_rasterise: bool) -> &'static Self {
        if !can_rasterise {
            return &ENGLISH;
        }
        language.and_then(Self::in_language).unwrap_or(&ENGLISH)
    }

    /// The table written in `language`, or `None` for a language the edge has no labels in.
    #[must_use]
    pub fn in_language(language: &str) -> Option<&'static Self> {
        let primary = language
            .split(['-', '_'])
            .next()
            .map(str::to_ascii_lowercase);
        TABLES
            .into_iter()
            .find(|table| primary.as_deref() == Some(table.language))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use pos_proto::printing::PaperLanguage;

    use super::{ENGLISH, JAPANESE, PaperLabels, TABLES, VIETNAMESE};

    #[test]
    fn a_store_may_choose_exactly_the_languages_paper_has_words_in() {
        let tables: BTreeSet<_> = TABLES.iter().map(|table| table.language).collect();
        let choices: BTreeSet<_> = PaperLanguage::ALL
            .iter()
            .map(|language| language.tag())
            .collect();
        assert_eq!(tables, choices);
    }

    /// The languages stores launch with, which every release prints. Before one joins them, HQ needs a
    /// way to hide it from a store whose release has no words for it (ADR-0371 decision 4).
    #[test]
    fn no_language_is_added_before_an_older_store_can_be_spared_it() {
        let tags: Vec<_> = PaperLanguage::ALL
            .iter()
            .map(|language| language.tag())
            .collect();
        assert_eq!(tags, ["vi", "en", "ja"]);
    }

    #[test]
    fn a_vietnamese_store_prints_vietnamese_only_where_the_box_can_draw_it() {
        assert_eq!(PaperLabels::for_store(Some("vi"), true), &VIETNAMESE);
        assert_eq!(PaperLabels::for_store(Some("vi-VN"), true), &VIETNAMESE);
        assert_eq!(PaperLabels::for_store(Some("VI_vn"), true), &VIETNAMESE);
        // No fonts: a label must never be the line that stops a receipt printing.
        assert_eq!(PaperLabels::for_store(Some("vi"), false), &ENGLISH);
    }

    #[test]
    fn a_japanese_store_prints_japanese_only_where_the_box_can_draw_it() {
        assert_eq!(PaperLabels::for_store(Some("ja"), true), &JAPANESE);
        assert_eq!(PaperLabels::for_store(Some("ja-JP"), true), &JAPANESE);
        assert_eq!(PaperLabels::for_store(Some("JA_jp"), true), &JAPANESE);
        assert_eq!(PaperLabels::for_store(Some("ja"), false), &ENGLISH);
        assert_eq!(JAPANESE.order_check, "注文確認");
        assert_eq!(JAPANESE.copy, "控え");
    }

    #[test]
    fn a_language_with_no_table_or_no_language_reads_english() {
        assert_eq!(PaperLabels::for_store(Some("th-TH"), true), &ENGLISH);
        assert_eq!(PaperLabels::for_store(None, true), &ENGLISH);
        assert_eq!(PaperLabels::in_language("th-TH"), None);
        assert_eq!(PaperLabels::in_language("en-GB"), Some(&ENGLISH));
    }

    /// Every label is written: the struct makes a missing field a compile error, and this makes an
    /// empty one, or one left in English, a test failure. "QR" and "API" are the same in every
    /// language.
    #[test]
    fn the_japanese_table_translates_every_label() {
        let same_everywhere = ["QR", "API"];
        let pairs = [
            (ENGLISH.pre_bill, JAPANESE.pre_bill),
            (ENGLISH.not_a_receipt, JAPANESE.not_a_receipt),
            (ENGLISH.copy, JAPANESE.copy),
            (ENGLISH.reprint, JAPANESE.reprint),
            (ENGLISH.bill_to, JAPANESE.bill_to),
            (ENGLISH.einvoice_number, JAPANESE.einvoice_number),
            (ENGLISH.einvoice_lookup, JAPANESE.einvoice_lookup),
            (
                ENGLISH.einvoice_number_pending,
                JAPANESE.einvoice_number_pending,
            ),
            (ENGLISH.subtotal, JAPANESE.subtotal),
            (ENGLISH.discount, JAPANESE.discount),
            (ENGLISH.comps, JAPANESE.comps),
            (ENGLISH.service_charge, JAPANESE.service_charge),
            (ENGLISH.tax, JAPANESE.tax),
            (ENGLISH.rounding, JAPANESE.rounding),
            (ENGLISH.shift_report, JAPANESE.shift_report),
            (ENGLISH.opening_float, JAPANESE.opening_float),
            (ENGLISH.cash_taken, JAPANESE.cash_taken),
            (ENGLISH.paid_in, JAPANESE.paid_in),
            (ENGLISH.paid_out, JAPANESE.paid_out),
            (ENGLISH.expected_in_drawer, JAPANESE.expected_in_drawer),
            (ENGLISH.counted, JAPANESE.counted),
            (ENGLISH.variance, JAPANESE.variance),
            (ENGLISH.short, JAPANESE.short),
            (ENGLISH.balanced, JAPANESE.balanced),
            (ENGLISH.over, JAPANESE.over),
            (ENGLISH.store_totals, JAPANESE.store_totals),
            (ENGLISH.tax_by_component, JAPANESE.tax_by_component),
            (ENGLISH.note_lost, JAPANESE.note_lost),
            (ENGLISH.void, JAPANESE.void),
            (ENGLISH.bill_voided, JAPANESE.bill_voided),
            (ENGLISH.amount, JAPANESE.amount),
            (ENGLISH.reason, JAPANESE.reason),
            (ENGLISH.yes, JAPANESE.yes),
            (ENGLISH.no, JAPANESE.no),
            (ENGLISH.till, JAPANESE.till),
            (ENGLISH.time, JAPANESE.time),
            (ENGLISH.cash_returned, JAPANESE.cash_returned),
            (ENGLISH.card_to_reverse, JAPANESE.card_to_reverse),
            (ENGLISH.reverse_on_terminal, JAPANESE.reverse_on_terminal),
            (ENGLISH.voided_after_payment, JAPANESE.voided_after_payment),
            (
                ENGLISH.count_by_denomination,
                JAPANESE.count_by_denomination,
            ),
            (ENGLISH.uncounted, JAPANESE.uncounted),
            (ENGLISH.dropped_to_safe, JAPANESE.dropped_to_safe),
            (ENGLISH.x_not_a_close, JAPANESE.x_not_a_close),
            (ENGLISH.sales, JAPANESE.sales),
            (ENGLISH.all_tills_closed, JAPANESE.all_tills_closed),
            (ENGLISH.opened_at, JAPANESE.opened_at),
            (ENGLISH.closed_at, JAPANESE.closed_at),
            (ENGLISH.bills, JAPANESE.bills),
            (ENGLISH.tender_cash, JAPANESE.tender_cash),
            (ENGLISH.tender_card, JAPANESE.tender_card),
            (ENGLISH.tender_qr, JAPANESE.tender_qr),
            (ENGLISH.tender_other, JAPANESE.tender_other),
            (ENGLISH.tender_paid_via, JAPANESE.tender_paid_via),
            (ENGLISH.x_by_channel, JAPANESE.x_by_channel),
            (ENGLISH.x_by_order_type, JAPANESE.x_by_order_type),
            (ENGLISH.x_by_base_kind, JAPANESE.x_by_base_kind),
            (ENGLISH.handover, JAPANESE.handover),
            (ENGLISH.counted_out, JAPANESE.counted_out),
            (ENGLISH.counted_in, JAPANESE.counted_in),
            (ENGLISH.handover_difference, JAPANESE.handover_difference),
            (ENGLISH.delivery, JAPANESE.delivery),
            (ENGLISH.deliver_to, JAPANESE.deliver_to),
            (ENGLISH.phone, JAPANESE.phone),
            (ENGLISH.order_check, JAPANESE.order_check),
            (ENGLISH.printer_test, JAPANESE.printer_test),
            (ENGLISH.printer, JAPANESE.printer),
            (ENGLISH.address, JAPANESE.address),
            (ENGLISH.printed, JAPANESE.printed),
            (ENGLISH.text_sample, JAPANESE.text_sample),
            (ENGLISH.no_font, JAPANESE.no_font),
        ];
        let tokens = ENGLISH.sale_tokens.iter().zip(JAPANESE.sale_tokens).map(
            |((english_token, english), (japanese_token, japanese))| {
                assert_eq!(english_token, japanese_token, "the tokens are listed alike");
                (*english, *japanese)
            },
        );
        assert_eq!(ENGLISH.sale_tokens.len(), JAPANESE.sale_tokens.len());
        for (english, japanese) in pairs.into_iter().chain(tokens) {
            assert!(!japanese.is_empty(), "{english} has a Japanese label");
            assert!(
                japanese != english || same_everywhere.contains(&english),
                "{english} is translated"
            );
        }
    }

    #[test]
    fn the_english_table_is_ascii_so_it_prints_on_any_printer() {
        for label in [
            ENGLISH.pre_bill,
            ENGLISH.not_a_receipt,
            ENGLISH.copy,
            ENGLISH.reprint,
            ENGLISH.bill_to,
            ENGLISH.subtotal,
            ENGLISH.discount,
            ENGLISH.comps,
            ENGLISH.service_charge,
            ENGLISH.tax,
            ENGLISH.rounding,
            ENGLISH.shift_report,
            ENGLISH.opening_float,
            ENGLISH.cash_taken,
            ENGLISH.paid_in,
            ENGLISH.paid_out,
            ENGLISH.expected_in_drawer,
            ENGLISH.counted,
            ENGLISH.variance,
            ENGLISH.short,
            ENGLISH.balanced,
            ENGLISH.over,
            ENGLISH.store_totals,
            ENGLISH.tax_by_component,
            ENGLISH.printer_test,
            ENGLISH.printer,
            ENGLISH.address,
            ENGLISH.printed,
            ENGLISH.text_sample,
            ENGLISH.no_font,
            ENGLISH.void,
            ENGLISH.bill_voided,
            ENGLISH.amount,
            ENGLISH.reason,
            ENGLISH.till,
            ENGLISH.time,
            ENGLISH.cash_returned,
            ENGLISH.card_to_reverse,
            ENGLISH.reverse_on_terminal,
            ENGLISH.voided_after_payment,
            ENGLISH.count_by_denomination,
            ENGLISH.uncounted,
            ENGLISH.dropped_to_safe,
            ENGLISH.x_not_a_close,
            ENGLISH.sales,
            ENGLISH.all_tills_closed,
            ENGLISH.opened_at,
            ENGLISH.closed_at,
            ENGLISH.bills,
            ENGLISH.tender_cash,
            ENGLISH.tender_card,
            ENGLISH.tender_qr,
            ENGLISH.tender_other,
            ENGLISH.tender_paid_via,
            ENGLISH.x_by_channel,
            ENGLISH.x_by_order_type,
            ENGLISH.x_by_base_kind,
            ENGLISH.handover,
            ENGLISH.counted_out,
            ENGLISH.counted_in,
            ENGLISH.handover_difference,
            ENGLISH.order_check,
        ] {
            assert!(label.is_ascii(), "{label}");
        }
        for (_, label) in ENGLISH.sale_tokens {
            assert!(label.is_ascii(), "{label}");
        }
    }
}
