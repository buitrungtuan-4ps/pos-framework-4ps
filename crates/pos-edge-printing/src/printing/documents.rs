// Copyright (c) 2026 Pizza 4P's. All rights reserved.
// Proprietary and confidential. Internal use only. See LICENSE.

//! The documents a till prints: the receipt and its copy, the pre-bill, the shift reports, and the
//! test page.

use pos_core::billing::{BillTotals, TaxComponentLine};
use pos_core::cash_count::CountBreakdown;
use pos_ports::printer::{PrintBlock, PrintDocument, TextStyle};
use pos_proto::PaymentMethod;
use pos_proto::devices::PublishedDevice;
use pos_proto::money::Money;
use pos_proto::reason_codes::PublishedReasonCode;
use pos_proto::store_profile::StoreProfile;

use crate::app::{
    BuyerDetails, CombinedReport, DrawerFigures, EdgeSession, ReceiptLine, ShiftHeader, ShiftReport,
};
use crate::paper_labels::{ENGLISH, PaperLabels};
use crate::printing::blocks::{
    MoneyStyle, amount_line, format_money, percent, plain, row_blocks, short_reference,
    totals_blocks,
};
use crate::printing::language::{SecondLanguage, Words};

/// A centred line, emphasised or not — the header block's shape.
pub(super) fn centred(line: impl Into<String>, emphasised: bool) -> PrintBlock {
    PrintBlock::Text {
        line: line.into(),
        style: TextStyle {
            emphasised,
            double_size: false,
            centred: true,
        },
    }
}

/// The page a manager prints to check a printer is wired, from the Devices screen.
///
/// Says which printer it is, where the edge reached it and when, so the paper in a technician's hand
/// identifies itself — a shop with three printers learns which one is which by printing. The last
/// lines answer the next question, whether the printer will print the store's own text: a sample of
/// the display language and of the country's, drawn by the rasteriser (ADR-0102), or a line saying
/// that this box has no font for it. A language every printer has the letters of needs no sample.
///
/// `draws` says whether this box can draw a text. Never a line it cannot — that refuses the whole
/// page, and a wired printer would look broken — so the page itself reads English where its words in
/// the display language could not be drawn.
#[must_use]
pub fn test_page_document(
    session: &EdgeSession,
    device: &PublishedDevice,
    printed_at: &str,
    draws: impl Fn(&str) -> bool,
) -> PrintDocument {
    let own = PaperLabels::for_store(session.display_language.as_deref(), true);
    let drawable = [
        own.printer_test,
        own.printer,
        own.address,
        own.printed,
        own.text_sample,
        own.no_font,
    ]
    .into_iter()
    .all(&draws);
    let labels = if drawable { own } else { &ENGLISH };
    let mut blocks = Vec::new();
    if let Some(name) = session.profile.display_name() {
        blocks.push(centred(name, true));
    }
    blocks.push(centred(labels.printer_test, true));
    let mut lines = vec![
        format!("{}: {}", labels.printer, device.name.as_str()),
        format!("{}: {}", labels.address, device.address),
        format!("{}: {printed_at}", labels.printed),
    ];
    let mut shown = Vec::new();
    for language in [&session.display_language, &session.country_language]
        .into_iter()
        .flatten()
    {
        let Some(sample) = pos_render::sample_for(language) else {
            continue;
        };
        if shown.contains(&sample) {
            continue;
        }
        shown.push(sample);
        let said = if draws(sample) {
            sample
        } else {
            labels.no_font
        };
        lines.push(format!("{} ({language}): {said}", labels.text_sample));
    }
    blocks.extend(lines.into_iter().map(plain));
    PrintDocument { blocks }
}

/// The customer's receipt for a settled bill — and, where a country's law is satisfied by it, its
/// tax invoice ([ADR-0106](../../../../docs/adr/0106-the-store-is-a-legal-person.md)).
///
/// Composed from four things and nothing else: who the store is, **what was sold**, what the bill
/// came to, and the store's own gapless receipt number — which is explicitly **not** a legal invoice
/// number ([ADR-0025](../../../../docs/adr/0025-receipt-number-authority.md)); a country whose law wants
/// an allocated number gets it from `Fiscalization` and prints it beside this one.
///
/// # Every block is omitted when it has nothing to say
///
/// No registration number, no registration line. No service charge, no service-charge line. No
/// components, no indented parts. A store that has filled nothing in gets the receipt this framework
/// printed before ADR-0106 — a number and a total — rather than a page of blank labels, because an
/// empty label on a legal document reads as a value somebody forgot to type.
///
/// # The buyer block, when there is one
///
/// A Japanese qualified invoice issued to a company must carry that company's name and 登録番号, and
/// an Indian tax invoice under Rule 46 must carry the buyer's name, address and GSTIN — without them
/// the buyer cannot claim input tax, which is the reason a business asks for the document at all.
/// The block is printed only when a buyer was captured
/// ([ADR-0107](../../../../docs/adr/0107-the-buyer-is-a-subject.md)); an ordinary retail sale is the
/// receipt it always was.
///
/// # The lines, which every regime asks for
///
/// One row per line sold: the name, then the quantity at the unit price with the extended amount
/// beside it ([ADR-0129](../../../../docs/adr/0129-a-receipt-itemises-what-was-sold.md)). Vietnam's
/// Decree 123/2020 Art. 10 asks for exactly this set (minus a unit of measure the catalog has not
/// got), and a Japanese qualified invoice, an Indian tax invoice and an EU one all want the goods
/// named and counted. The rows sum to `subtotal` printed under them, because they are the same
/// records it was assembled from.
///
/// The name gets a line of its own. It is the one field with no bound on its length, and a receipt
/// whose amounts have been pushed off the right-hand edge of the paper is not a document anybody can
/// check.
///
/// # The tax section is per rate, not per line
///
/// Which is what a Japanese qualified invoice (8 % and 10 % separately) and an Indian tax invoice
/// (CGST and SGST separately) both ask for, what `BillTotals::tax_lines` already computes, and what
/// keeps a long bill's receipt short.
///
/// # A second language
///
/// With `second` (ADR-0160 decision 2), each label prints in both languages, as `Tạm tính /
/// Subtotal` where the two fit on one line and with the second under the first, indented, where
/// they do not; and each name the second language has prints under its row's, indented.
#[must_use]
pub fn receipt_document(
    profile: &StoreProfile,
    money: &MoneyStyle,
    labels: &PaperLabels,
    receipt_number: u64,
    lines: &[ReceiptLine],
    totals: &BillTotals,
    buyer: Option<&BuyerDetails>,
    second: Option<&SecondLanguage<'_>>,
) -> PrintDocument {
    bill_document(
        BillDocument::Receipt { receipt_number },
        profile,
        money,
        Words { labels, second },
        lines,
        totals,
        buyer,
    )
}

/// A copy of a settled bill's receipt
/// ([ADR-0164](../../../../docs/adr/0164-a-receipt-is-reprinted-as-a-marked-copy-and-every-reprint-is-counted.md)):
/// the receipt as it printed, under the same number, with **COPY** and which copy it is, and when
/// it was printed, under that number. `reprinted` is the store's local time, as the caller formats
/// it. A copy of a bill voided after it was paid is marked VOID above COPY (ADR-0184 decision 5).
/// In a second language as [`receipt_document`] is.
#[must_use]
#[expect(
    clippy::too_many_arguments,
    reason = "the receipt's own arguments plus the two a copy adds; a struct for them would be \
              built at one call site and taken apart at the next"
)]
pub fn receipt_copy_document(
    profile: &StoreProfile,
    money: &MoneyStyle,
    labels: &PaperLabels,
    (receipt_number, copy_number, voided): (u64, u32, bool),
    reprinted: &str,
    lines: &[ReceiptLine],
    totals: &BillTotals,
    buyer: Option<&BuyerDetails>,
    second: Option<&SecondLanguage<'_>>,
) -> PrintDocument {
    bill_document(
        BillDocument::ReceiptCopy {
            receipt_number,
            copy_number,
            reprinted,
            voided,
        },
        profile,
        money,
        Words { labels, second },
        lines,
        totals,
        buyer,
    )
}

/// What a void slip prints of a paid bill voided whole
/// ([ADR-0184](../../../../docs/adr/0184-a-settled-bill-is-voided-whole-not-refunded.md)).
///
/// It names no person: the edge holds no staff names, and an approver's code is half a credential
/// (the amendment of 2026-11-02). Who approved is on the log, in the approval's own event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoidSlip {
    /// The receipt's number, which stays used.
    pub receipt_number: u64,
    /// What the guest had paid.
    pub total_due: Money,
    /// The cash handed back from the drawer.
    pub cash_returned: Money,
    /// Card and every other tender, recorded as reversed; the cashier gives it back on the terminal.
    pub other_reversed: Money,
    /// The reason, as the store's list publishes it: the slip prints its name in the labels'
    /// language, as the till shows it in the display language, and its own name where the list has
    /// no translation into that language.
    pub reason: Option<PublishedReasonCode>,
    /// The till the void was done at.
    pub till: Option<String>,
    /// When, in the store's local time, as the caller formats it.
    pub voided_at: String,
}

/// The slip a void after payment prints: the store, **BILL VOIDED** under the receipt's number,
/// the amount, the reason, the till and the time, what cash was handed back, and, where a card or
/// another tender was taken, how much and that it is reversed on the card terminal, which the till
/// does not drive (ADR-0184 decisions 4 and 6). A line with nothing to say is left out.
#[must_use]
pub fn void_slip_document(
    profile: &StoreProfile,
    money: &MoneyStyle,
    labels: &PaperLabels,
    slip: &VoidSlip,
) -> PrintDocument {
    let mut blocks = seller_blocks(profile);
    blocks.push(centred(labels.bill_voided, true));
    blocks.push(centred(format!("#{}", slip.receipt_number), true));
    blocks.push(amount_line(labels.amount, slip.total_due, money));
    for (label, value) in [
        (
            labels.reason,
            slip.reason
                .as_ref()
                .map(|reason| reason.localized_name(labels.language).as_str()),
        ),
        (labels.till, slip.till.as_deref()),
        (labels.time, Some(slip.voided_at.as_str())),
    ] {
        if let Some(value) = value.filter(|value| !value.trim().is_empty()) {
            blocks.push(PrintBlock::Text {
                line: format!("{label}: {value}"),
                style: TextStyle::default(),
            });
        }
    }
    if !slip.cash_returned.is_zero() {
        blocks.push(amount_line(labels.cash_returned, slip.cash_returned, money));
    }
    if !slip.other_reversed.is_zero() {
        blocks.push(amount_line(
            labels.card_to_reverse,
            slip.other_reversed,
            money,
        ));
        blocks.push(centred(labels.reverse_on_terminal, true));
    }
    blocks.push(centred(labels.void, true));
    blocks.push(PrintBlock::Cut);
    PrintDocument { blocks }
}

/// The check a table asks for before it pays: the rows the receipt will print and what they come to,
/// headed as a pre-bill and with **no receipt number** (roadmap-v3 B2.1).
///
/// No number because nothing has been settled. The gapless receipt sequence (ADR-0025) numbers
/// settled bills, and a pre-bill printed three times while a table argues about the wine is not three
/// sales; printing one under a number would leave a hole in the series the day nobody paid. The
/// `reference` is the order's short reference, the one its kitchen tickets carry, so a server holding
/// the paper and a cook holding a ticket are talking about the same table.
///
/// "Not a receipt" is printed under the total because a pre-bill left on the table looks like one to
/// a guest who is not looking closely, and the difference is whether anything was paid. In a second
/// language as [`receipt_document`] is.
#[must_use]
pub fn pre_bill_document(
    profile: &StoreProfile,
    money: &MoneyStyle,
    labels: &PaperLabels,
    reference: &str,
    lines: &[ReceiptLine],
    totals: &BillTotals,
    second: Option<&SecondLanguage<'_>>,
) -> PrintDocument {
    bill_document(
        BillDocument::PreBill { reference },
        profile,
        money,
        Words { labels, second },
        lines,
        totals,
        None,
    )
}

/// A closed shift's drawer on paper: the float, the cash taken, what was paid in and out outside a
/// sale, what that should come to, what was counted, and the difference.
///
/// The drawer's own arithmetic, in the order a supervisor checks it: the float, the cash taken and
/// the paid in, less the paid out, add up to the expectation, and the count less the expectation is
/// the variance. A shift that paid nothing in or out prints neither line. Printed because the domain asks for it on close
/// (`Effect::PrintShiftReport`), which it has done since the shift machine was written while nothing
/// turned the effect into paper — a cashier handing over a drawer had only a screen to show for it.
///
/// "Over" or "short" is written out beside the variance rather than left to its sign, because a
/// minus sign on thermal paper is a single dot-width wide and the word is the thing being checked.
#[must_use]
pub fn shift_report_document(
    profile: &StoreProfile,
    money: &MoneyStyle,
    labels: &PaperLabels,
    report: &ShiftReport,
) -> PrintDocument {
    let mut blocks = Vec::new();
    if let Some(name) = profile.display_name() {
        blocks.push(centred(name, true));
    }
    blocks.push(centred(labels.shift_report, true));
    if let Some(till) = &report.header.till_name {
        blocks.push(centred(till.as_str(), true));
    }
    blocks.push(centred(
        short_reference(&report.shift_id.to_string()),
        false,
    ));
    header_blocks(&mut blocks, money, labels, &report.header);
    figure_blocks(&mut blocks, money, labels, &report.figures());
    reason_block(&mut blocks, labels, &report.header);
    count_blocks(&mut blocks, money, labels, &report.count_breakdown);
    component_blocks(&mut blocks, money, labels, &report.tax_components);
    blocks.push(PrintBlock::Cut);
    PrintDocument { blocks }
}

/// Several drawers closed at once on one slip
/// ([ADR-0167](../../../../docs/adr/0167-a-till-has-its-own-cash-drawer.md) decision 10): the store's
/// totals, then each drawer's report under its till's name, each set of figures printed as
/// [`shift_report_document`] prints one drawer's.
#[must_use]
pub fn combined_shift_report_document(
    profile: &StoreProfile,
    money: &MoneyStyle,
    labels: &PaperLabels,
    combined: &CombinedReport,
) -> PrintDocument {
    let mut blocks = Vec::new();
    if let Some(name) = profile.display_name() {
        blocks.push(centred(name, true));
    }
    blocks.push(centred(labels.shift_report, true));
    blocks.push(centred(labels.store_totals, true));
    figure_blocks(&mut blocks, money, labels, &combined.totals);
    component_blocks(&mut blocks, money, labels, &combined.tax_components);
    for (till, report) in &combined.drawers {
        if let Some(till) = till {
            blocks.push(centred(till.as_str(), true));
        }
        blocks.push(centred(
            short_reference(&report.shift_id.to_string()),
            false,
        ));
        header_blocks(&mut blocks, money, labels, &report.header);
        figure_blocks(&mut blocks, money, labels, &report.figures());
        reason_block(&mut blocks, labels, &report.header);
        count_blocks(&mut blocks, money, labels, &report.count_breakdown);
        component_blocks(&mut blocks, money, labels, &report.tax_components);
    }
    blocks.push(PrintBlock::Cut);
    PrintDocument { blocks }
}

/// What a shift report says before its drawer's figures: when the shift opened and closed, how many
/// bills it settled, and what each tender took. No person is named; the till is named above it.
fn header_blocks(
    blocks: &mut Vec<PrintBlock>,
    money: &MoneyStyle,
    labels: &PaperLabels,
    header: &ShiftHeader,
) {
    let times = [
        (labels.opened_at, &header.opened_at),
        (labels.closed_at, &header.closed_at),
    ];
    for (label, at) in times {
        if let Some(at) = at {
            blocks.push(text_line(&format!("{label}: {at}")));
        }
    }
    blocks.push(text_line(&format!("{}: {}", labels.bills, header.bills)));
    for (method, total) in &header.tenders {
        let label = match method {
            PaymentMethod::Cash => labels.tender_cash,
            PaymentMethod::Card => labels.tender_card,
            PaymentMethod::Qr => labels.tender_qr,
            _ => labels.tender_other,
        };
        blocks.push(amount_line(label, *total, money));
    }
}

/// The reason a close gave for its over or short, under the verdict, in the paper's language.
fn reason_block(blocks: &mut Vec<PrintBlock>, labels: &PaperLabels, header: &ShiftHeader) {
    if let Some(reason) = &header.variance_reason {
        let name = reason.localized_name(labels.language);
        blocks.push(text_line(&format!("{}: {}", labels.reason, name.as_str())));
    }
}

/// One plain line on the paper.
fn text_line(line: &str) -> PrintBlock {
    PrintBlock::Text {
        line: line.to_owned(),
        style: TextStyle::default(),
    }
}

/// A drawer's count note by note under its heading (ADR-0186): each note, how many, and what they
/// come to, then what the rows do not name. Nothing where the count was typed as one amount, so such
/// a shift prints the report it always did. The rows add up to the count printed above them, which
/// the edge checked before it recorded it.
pub(super) fn count_blocks(
    blocks: &mut Vec<PrintBlock>,
    money: &MoneyStyle,
    labels: &PaperLabels,
    breakdown: &CountBreakdown,
) {
    if breakdown.is_empty() {
        return;
    }
    blocks.push(centred(labels.count_by_denomination, true));
    for row in &breakdown.denomination_counts {
        // The edge refused a count whose rows overflow before it recorded one, so this never
        // falls back; it keeps the paper off a panic path all the same.
        let value = row
            .denomination
            .checked_mul(i64::from(row.quantity))
            .unwrap_or(row.denomination);
        let label = format!(
            "{} x {}",
            format_money(row.denomination, money),
            row.quantity
        );
        blocks.push(amount_line(&label, value, money));
    }
    if let Some(uncounted) = breakdown.uncounted_amount {
        blocks.push(amount_line(labels.uncounted, uncounted, money));
    }
}

/// A shift's tax by component and rate under its heading, each as its tax line prints it on a
/// receipt (ADR-0168 decision 5). Nothing at all where the shift's bills recorded none, so a store
/// whose `tax` node names no components prints the report it always did; and no total, since a bill
/// that recorded none is not in it.
fn component_blocks(
    blocks: &mut Vec<PrintBlock>,
    money: &MoneyStyle,
    labels: &PaperLabels,
    components: &[TaxComponentLine],
) {
    if components.is_empty() {
        return;
    }
    blocks.push(centred(labels.tax_by_component, true));
    blocks.extend(components.iter().map(|component| {
        amount_line(
            &format!(
                "{} {}",
                component.name,
                percent(component.rate_basis_points)
            ),
            component.tax,
            money,
        )
    }));
}

/// A drawer's figures, or several drawers' together, in the order a supervisor checks them: the
/// float, the cash taken and the paid in, less the paid out, add up to the expectation, and the
/// count less the expectation is the variance, with the verdict in words beneath it.
fn figure_blocks(
    blocks: &mut Vec<PrintBlock>,
    money: &MoneyStyle,
    labels: &PaperLabels,
    figures: &DrawerFigures,
) {
    blocks.push(amount_line(
        labels.opening_float,
        figures.opening_float,
        money,
    ));
    blocks.push(amount_line(
        labels.cash_taken,
        figures.cash_collected,
        money,
    ));
    // Only when there was one, so a shift that paid nothing in or out prints the report it always
    // did; when there was, the lines are what make the expectation add up on paper (ADR-0165).
    if figures.paid_in.amount_minor != 0 {
        blocks.push(amount_line(labels.paid_in, figures.paid_in, money));
    }
    if figures.paid_out.amount_minor != 0 {
        blocks.push(amount_line(labels.paid_out, figures.paid_out, money));
    }
    // Apart from the paid out, so a drop to the safe is not read as an expense (ADR-0186).
    if figures.dropped.amount_minor != 0 {
        blocks.push(amount_line(labels.dropped_to_safe, figures.dropped, money));
    }
    // The cash handed back for bills voided after payment (ADR-0184), which the expectation leaves
    // out: without it the paper would not add up. Only when there was some, as for paid in and out.
    if figures.voided_cash.amount_minor != 0 {
        blocks.push(amount_line(
            labels.voided_after_payment,
            figures.voided_cash,
            money,
        ));
    }
    blocks.push(amount_line(
        labels.expected_in_drawer,
        figures.expected_amount,
        money,
    ));
    blocks.push(amount_line(labels.counted, figures.counted_amount, money));
    blocks.push(amount_line(labels.variance, figures.variance, money));
    blocks.push(centred(verdict(labels, figures.variance), true));
}

/// "Over", "short" or "balanced" for a difference, in words beside its sign.
pub(super) fn verdict(labels: &PaperLabels, difference: Money) -> &'static str {
    match difference.amount_minor.cmp(&0) {
        core::cmp::Ordering::Less => labels.short,
        core::cmp::Ordering::Equal => labels.balanced,
        core::cmp::Ordering::Greater => labels.over,
    }
}

/// Which document a bill's rows and totals are printed as.
///
/// One body with a kind rather than two functions, because the two documents are the same rows and
/// the same arithmetic and differ only in how they are headed and signed off. A second copy of the
/// body is how a receipt and a pre-bill come to disagree about the tax line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BillDocument<'a> {
    /// The guest's receipt for a settled bill, under its gapless number.
    Receipt { receipt_number: u64 },
    /// A copy of that receipt, under the same number and marked as a copy (ADR-0164).
    ReceiptCopy {
        receipt_number: u64,
        copy_number: u32,
        reprinted: &'a str,
        /// The bill was voided after it was paid, so the copy says so (ADR-0184 decision 5).
        voided: bool,
    },
    /// The check before payment: headed as such, under the order's reference, and unnumbered.
    PreBill { reference: &'a str },
}

fn bill_document(
    kind: BillDocument<'_>,
    profile: &StoreProfile,
    money: &MoneyStyle,
    words: Words<'_>,
    lines: &[ReceiptLine],
    totals: &BillTotals,
    buyer: Option<&BuyerDetails>,
) -> PrintDocument {
    let mut blocks = seller_blocks(profile);
    blocks.extend(heading_blocks(kind, words));
    if let Some(buyer) = buyer {
        blocks.extend(buyer_blocks(buyer, words));
    }

    // What was sold, before what it came to. A settle always has rows — an empty bill has nothing to
    // allocate across and `assemble` refuses it — so this is not a "some receipts are itemised"
    // branch; passing none is how the cases below hold the rest of the document still while they
    // check one block of it.
    blocks.extend(row_blocks(lines, money, words.second));

    blocks.extend(totals_blocks(totals, money, words));

    blocks.push(PrintBlock::Text {
        line: format_money(totals.total_due, money),
        style: TextStyle {
            emphasised: true,
            double_size: true,
            centred: true,
        },
    });
    if matches!(kind, BillDocument::PreBill { .. }) {
        blocks.extend(words.centred(|labels| labels.not_a_receipt, "", false));
    }

    blocks.extend(
        profile
            .contact_lines
            .iter()
            .chain(profile.footer_lines.iter())
            .filter(|line| !line.trim().is_empty())
            .map(|line| centred(line.clone(), false)),
    );
    blocks.push(PrintBlock::Cut);
    PrintDocument { blocks }
}

/// Who sold. The trading name leads and the legal name backs it up; the address and registration
/// follow, each only if it is there.
pub(super) fn seller_blocks(profile: &StoreProfile) -> Vec<PrintBlock> {
    let mut blocks = Vec::new();
    if let Some(name) = profile.display_name() {
        blocks.push(centred(name, true));
    }
    blocks.extend(
        profile
            .address_lines
            .iter()
            .filter(|line| !line.trim().is_empty())
            .map(|line| centred(line.clone(), false)),
    );
    if let Some(registration) = profile.registration_line() {
        blocks.push(centred(registration, false));
    }
    blocks
}

/// What the paper is: a receipt under its number, a copy of one, or the check before payment.
fn heading_blocks(kind: BillDocument<'_>, words: Words<'_>) -> Vec<PrintBlock> {
    let mut blocks = Vec::new();
    match kind {
        BillDocument::Receipt { receipt_number } => {
            blocks.push(centred(format!("#{receipt_number}"), false));
        }
        // The number the original printed, then what this paper is: a copy, which copy, and when it
        // was printed. A copy the guest takes away must not read as a second sale.
        BillDocument::ReceiptCopy {
            receipt_number,
            copy_number,
            reprinted,
            voided,
        } => {
            blocks.push(centred(format!("#{receipt_number}"), false));
            if voided {
                blocks.extend(words.centred(|labels| labels.void, "", true));
            }
            blocks.extend(words.centred(|labels| labels.copy, "", true));
            blocks.extend(words.centred(
                |labels| labels.reprint,
                &format!(" {copy_number} - {reprinted}"),
                false,
            ));
        }
        BillDocument::PreBill { reference } => {
            blocks.extend(words.centred(|labels| labels.pre_bill, "", true));
            blocks.push(centred(reference, false));
        }
    }
    blocks
}

/// Who bought, on a B2B invoice. Left-aligned rather than centred: this is a party to the
/// document, not a letterhead, and the two must not read as one block.
fn buyer_blocks(buyer: &BuyerDetails, words: Words<'_>) -> Vec<PrintBlock> {
    let mut blocks =
        Words::lines(words.label(|labels| labels.bill_to, &format!(": {}", buyer.name)));
    for line in [buyer.tax_code.as_ref(), buyer.address.as_ref()]
        .into_iter()
        .flatten()
        .filter(|line| !line.trim().is_empty())
    {
        blocks.push(PrintBlock::Text {
            line: line.clone(),
            style: TextStyle::default(),
        });
    }
    blocks
}
