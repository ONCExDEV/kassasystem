//! Receipt contents (shared by the preview and the printer) and ESC/POS bytes.
use crate::catalog::Customer;
use crate::format::{amount, ascii, date_time, euro, quantity, user_name};
use crate::i18n::{tr, trf};
use crate::sales::{Sale, SaleItem};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Normal,
    Total,
    Small,
}

#[derive(Debug, Clone, Default)]
pub struct Receipt {
    pub shop_name: String,
    pub shop_lines: Vec<String>,
    /// "CREDIT NOTE" or "INVOICE 2026-0001"
    pub title: String,
    pub title_sub: String,
    pub customer: Vec<String>,
    /// quantity, name, amount
    pub items: Vec<(String, String, f64)>,
    pub rows: Vec<(String, Option<f64>, String, RowKind)>,
    pub footer: Vec<String>,
    pub thanks: String,
}

fn filled(v: Option<&String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub fn build(sale: &Sale, items: &[SaleItem], settings: &HashMap<String, String>, customer: Option<&Customer>) -> Receipt {
    let refund = sale.refund_of_sale_id;
    let doc = sale.doc_number.clone().unwrap_or_default();
    let mut r = Receipt {
        shop_name: filled(settings.get("shop_name")).unwrap_or_else(|| tr("My Shop")),
        shop_lines: ["shop_address", "shop_city"].iter().filter_map(|k| filled(settings.get(*k))).collect(),
        items: items.iter().map(|i| (quantity(i.quantity), i.name.clone(), i.total)).collect(),
        thanks: tr("Thank you for your visit!"),
        ..Default::default()
    };
    if let Some(id) = refund {
        r.title = tr("CREDIT NOTE");
        r.title_sub = trf("Refund of receipt #{0}", &[&id.to_string()]);
    } else if sale.is_invoice {
        r.title = trf("INVOICE {0}", &[&doc]);
        if let Some(c) = customer {
            r.customer.push(c.name.clone());
            r.customer.extend(c.address.clone().filter(|a| !a.is_empty()));
        }
    }
    let mut row = |label: String, v: f64, kind| r.rows.push((label, Some(v), String::new(), kind));
    if sale.discount_total > 0.0 {
        row(tr("Discount"), -sale.discount_total, RowKind::Normal);
    }
    row(if refund.is_some() { tr("Refunded") } else { tr("Total") }, sale.total, RowKind::Total);
    // Already included in the total, shown for information only.
    row(tr("VAT"), sale.tax_total, RowKind::Small);
    match sale.payment_method.as_str() {
        "contant" if refund.is_none() => {
            row(tr("Paid"), sale.amount_received, RowKind::Normal);
            row(tr("Change"), sale.change_given, RowKind::Normal);
        }
        "gemengd" => {
            row(tr("Cash"), sale.amount_cash, RowKind::Normal);
            row(tr("Card"), sale.amount_pin, RowKind::Normal);
        }
        m => r.rows.push((tr("Payment method"), None, crate::format::payment_method(m), RowKind::Normal)),
    }
    r.footer.push(if sale.is_invoice { trf("Invoice {0}", &[&doc]) } else { trf("Receipt #{0}", &[&sale.id.to_string()]) });
    r.footer.push(date_time(&sale.created_at));
    r.footer.extend(sale.user_name.as_deref().filter(|u| !u.is_empty()).map(user_name));
    r
}

const ESC: u8 = 0x1B;
const GS: u8 = 0x1D;

struct Printer {
    out: Vec<u8>,
    width: usize,
}

impl Printer {
    fn new(width: usize) -> Self {
        Printer { out: vec![ESC, 0x40], width }
    }
    fn center(&mut self, on: bool) {
        self.out.extend([ESC, 0x61, on as u8]);
    }
    fn bold(&mut self, on: bool) {
        self.out.extend([ESC, 0x45, on as u8]);
    }
    fn line(&mut self, text: &str) {
        for l in wrap(&ascii(text), self.width) {
            self.out.extend(l.as_bytes());
            self.out.push(b'\n');
        }
    }
    fn divider(&mut self) {
        self.line(&"-".repeat(self.width));
    }
    fn finish(mut self) -> Vec<u8> {
        self.out.extend([0x0A, 0x0A, 0x0A, GS, 0x56, 0x00]); // feed and cut
        self.out
    }
}

fn pad(left: &str, right: &str, width: usize) -> String {
    let free = width.saturating_sub(right.len() + 1);
    let left: String = left.chars().take(free).collect();
    format!("{left}{}{right}", " ".repeat(width.saturating_sub(left.len() + right.len())))
}

/// Text is ASCII by now, so bytes and characters are the same.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = vec![];
    let mut cur = String::new();
    if text.len() <= width {
        return vec![text.to_string()];
    }
    for word in text.split(' ') {
        let mut word = word;
        if !cur.is_empty() && cur.len() + 1 + word.len() > width {
            lines.push(std::mem::take(&mut cur));
        }
        while word.len() > width {
            let (a, b) = word.split_at(width);
            lines.push(a.to_string());
            word = b;
        }
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(word);
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

fn eur(v: f64) -> String {
    let a = amount(v);
    match a.strip_prefix('-') {
        Some(rest) => format!("-EUR {rest}"),
        None => format!("EUR {a}"),
    }
}

pub fn escpos(r: &Receipt, width: usize) -> Vec<u8> {
    let mut p = Printer::new(width);
    p.center(true);
    p.bold(true);
    p.line(&ascii(&r.shop_name).to_uppercase());
    p.bold(false);
    r.shop_lines.iter().for_each(|l| p.line(l));
    if !r.title.is_empty() {
        p.line("");
        p.bold(true);
        p.line(&r.title);
        p.bold(false);
        if !r.title_sub.is_empty() {
            p.line(&r.title_sub);
        }
    }
    p.center(false);
    if !r.customer.is_empty() {
        p.divider();
        r.customer.iter().for_each(|l| p.line(l));
    }
    p.divider();
    for (qty, name, total) in &r.items {
        let name = ascii(&format!("{qty} {name}"));
        let amount = eur(*total);
        if name.len() + 1 + amount.len() <= width {
            p.line(&pad(&name, &amount, width));
        } else {
            p.line(&name);
            p.line(&pad("", &amount, width));
        }
    }
    p.divider();
    for (label, value, text, kind) in &r.rows {
        let right = value.map(eur).unwrap_or_else(|| ascii(text));
        p.bold(*kind == RowKind::Total);
        p.line(&pad(&ascii(label), &right, width));
        p.bold(false);
    }
    p.divider();
    p.center(true);
    r.footer.iter().for_each(|l| p.line(l));
    p.line("");
    p.line(&r.thanks);
    p.center(false);
    p.finish()
}

/// Plain text, used for the X and Z report.
pub fn escpos_text(lines: &[String], width: usize) -> Vec<u8> {
    let mut p = Printer::new(width);
    lines.iter().for_each(|l| p.line(l));
    p.finish()
}

pub fn escpos_test(width: usize) -> Vec<u8> {
    let mut p = Printer::new(width);
    p.center(true);
    p.bold(true);
    p.line(&tr("TEST PRINT"));
    p.bold(false);
    p.line("KASSA");
    p.line(&chrono::Local::now().format("%d-%m-%Y %H:%M").to_string());
    p.center(false);
    p.finish()
}

/// Standard pulse on pin 2 of the drawer connector.
pub const DRAWER_KICK: [u8; 5] = [ESC, 0x70, 0x00, 0x19, 0xFA];

pub fn x_report(s: &crate::sales::Shift, t: &crate::sales::ShiftTotals) -> Vec<String> {
    vec![
        tr("X REPORT (interim)"),
        format!("{}: {}", tr("Opened"), date_time(&s.opened_at)),
        "-".repeat(24),
        format!("{}: {}", tr("Number of sales"), t.count),
        format!("{}: {}", tr("Revenue"), euro(t.revenue)),
        format!("{}: {}", tr("Cash"), euro(t.cash)),
        format!("{}: {}", tr("Card"), euro(t.card)),
        "-".repeat(24),
        format!("{}: {}", tr("Opening amount"), euro(s.opening_cash)),
        format!("{}: {}", tr("Expected in drawer"), euro(s.opening_cash + t.cash)),
    ]
}

pub fn z_report(s: &crate::sales::Shift, t: &crate::sales::ShiftTotals) -> Vec<String> {
    vec![
        tr("Z REPORT (register closed)"),
        format!("{}: {}", tr("Opened"), date_time(&s.opened_at)),
        format!("{}: {}", tr("Closed"), date_time(s.closed_at.as_deref().unwrap_or(""))),
        "-".repeat(24),
        format!("{}: {}", tr("Number of sales"), t.count),
        format!("{}: {}", tr("Revenue"), euro(t.revenue)),
        format!("{}: {}", tr("Cash"), euro(t.cash)),
        format!("{}: {}", tr("Card"), euro(t.card)),
        "-".repeat(24),
        format!("{}: {}", tr("Opening amount"), euro(s.opening_cash)),
        format!("{}: {}", tr("Expected"), euro(s.expected_cash)),
        format!("{}: {}", tr("Counted"), euro(s.counted_cash)),
        format!("{}: {}", tr("Difference"), euro(s.difference)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn printable(b: &[u8]) -> Vec<String> {
        let mut out = String::new();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                ESC if b[i + 1] == 0x40 => i += 2,
                ESC | GS => i += 3,
                c => {
                    out.push(c as char);
                    i += 1;
                }
            }
        }
        out.lines().map(str::to_string).collect()
    }

    #[test]
    fn every_line_fits_the_paper() {
        let sale = Sale {
            id: 7,
            created_at: "2026-01-02 03:04:05".into(),
            total: 1234.5,
            discount_total: 1.0,
            payment_method: "contant".into(),
            amount_received: 1300.0,
            change_given: 65.5,
            ..Default::default()
        };
        let items = [
            SaleItem { name: "Very long product name that cannot fit on one line".into(), quantity: 2.0, total: 10.0, ..Default::default() },
            SaleItem { name: "Crème brûlée".into(), quantity: 1.0, total: 3.5, ..Default::default() },
            SaleItem { name: "Donaudampfschifffahrtselektrizitätenhauptbetriebswerk".into(), quantity: 1.0, total: 3.5, ..Default::default() },
        ];
        for width in [32, 48] {
            let lines = printable(&escpos(&build(&sale, &items, &HashMap::new(), None), width));
            assert!(lines.iter().all(|l| l.len() <= width), "{lines:#?}");
            assert!(lines.iter().any(|l| l.starts_with("1x Creme brulee") && l.ends_with("EUR 3,50") && l.len() == width));
            assert!(lines.iter().any(|l| l.starts_with("Total") && l.ends_with("EUR 1234,50")));
            assert!(lines.iter().any(|l| l.ends_with("-EUR 1,00")));
        }
    }

    #[test]
    fn shift_report_prints_euro_as_text() {
        let b = escpos_text(&x_report(&Default::default(), &Default::default()), 32);
        assert!(!b.contains(&b'?'));
        assert!(String::from_utf8_lossy(&b).contains("EUR 0,00"));
    }
}
