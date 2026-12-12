//! Money maths of the register. Pure functions, so everything that decides
//! what a customer pays is covered by tests.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CartItem {
    #[serde(default)]
    pub product_id: Option<i64>,
    pub name: String,
    pub price: f64,
    pub tax_rate: f64,
    pub quantity: f64,
}

impl CartItem {
    pub fn total(&self) -> f64 {
        self.price * self.quantity
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Totals {
    pub subtotal: f64,
    pub tax: f64,
    pub discount: f64,
    /// What has to be paid, before cash rounding.
    pub total: f64,
    /// Share of the discount per line, same order as the items.
    pub line_discounts: Vec<f64>,
}

pub fn cents(amount: f64) -> i64 {
    (amount * 100.0 + if amount >= 0.0 { 1e-6 } else { -1e-6 }).round() as i64
}

pub fn euros(cents: i64) -> f64 {
    cents as f64 / 100.0
}

/// There are no 1 and 2 cent coins in use, so cash is rounded to 5 cents.
pub fn round_to_5(cents: i64) -> i64 {
    (cents as f64 / 5.0).round() as i64 * 5
}

/// VAT contained in an amount that already includes it.
pub fn vat_part(amount_incl: f64, rate: f64) -> f64 {
    amount_incl - amount_incl / (1.0 + rate / 100.0)
}

/// Spreads a discount over the lines in proportion to their value. Whole
/// cents, and the parts always add up to exactly the discount.
pub fn spread_discount(lines: &[f64], discount_cents: i64) -> Vec<f64> {
    let sum: f64 = lines.iter().sum();
    if discount_cents <= 0 || sum <= 0.0 {
        return vec![0.0; lines.len()];
    }
    let mut parts: Vec<i64> =
        lines.iter().map(|l| (l / sum * discount_cents as f64).floor() as i64).collect();
    let mut rest = discount_cents - parts.iter().sum::<i64>();
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|a, b| lines[*b].total_cmp(&lines[*a]));
    for i in order.iter().cycle() {
        if rest <= 0 {
            break;
        }
        parts[*i] += 1;
        rest -= 1;
    }
    parts.into_iter().map(euros).collect()
}

pub fn totals(items: &[CartItem], discount_cents: i64) -> Totals {
    let lines: Vec<f64> = items.iter().map(CartItem::total).collect();
    let raw: f64 = lines.iter().sum();
    let discount_cents = discount_cents.clamp(0, cents(raw).max(0));
    let line_discounts = spread_discount(&lines, discount_cents);
    let tax: f64 = items
        .iter()
        .zip(&lines)
        .zip(&line_discounts)
        .map(|((item, line), disc)| vat_part(line - disc, item.tax_rate))
        .sum();
    let discount = euros(discount_cents);
    let total = raw - discount;
    Totals { subtotal: total - tax, tax, discount, total, line_discounts }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PayMethod {
    #[default]
    Cash,
    Card,
}

/// One checkout. Cash may be a part payment; card always settles the rest.
#[derive(Debug, Clone, Default)]
pub struct Payment {
    pub total_cents: i64,
    pub method: PayMethod,
    pub entered: i64,
    pub paid_cash: i64,
    pub paid_card: i64,
    pub change: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PayStep {
    Nothing,
    /// Part paid in cash, this much is still open.
    Partial { applied: i64, open: i64 },
    Done,
}

impl Payment {
    pub fn new(total_cents: i64) -> Self {
        Payment { total_cents, ..Default::default() }
    }

    pub fn remaining(&self) -> i64 {
        let total = match self.method {
            PayMethod::Cash => round_to_5(self.total_cents),
            PayMethod::Card => self.total_cents,
        };
        total - self.paid_cash - self.paid_card
    }

    pub fn select(&mut self, method: PayMethod) {
        self.method = method;
        self.entered = 0;
    }

    pub fn confirm(&mut self) -> PayStep {
        let remaining = self.remaining();
        match self.method {
            PayMethod::Cash => {
                if remaining <= 0 && self.paid_cash == 0 {
                    // Everything discounted away, or less than 3 cents in cash.
                    self.change = self.entered;
                    return PayStep::Done;
                }
                if self.entered <= 0 {
                    return PayStep::Nothing;
                }
                let applied = self.entered.min(remaining);
                self.paid_cash += applied;
                self.change = (self.entered - remaining).max(0);
                if self.remaining() > 0 {
                    self.select(PayMethod::Card);
                    return PayStep::Partial { applied, open: self.remaining() };
                }
            }
            PayMethod::Card => self.paid_card += remaining,
        }
        PayStep::Done
    }

    pub fn can_confirm(&self) -> bool {
        self.method == PayMethod::Card || self.entered > 0 || self.remaining() <= 0
    }

    /// Stored value, shared with the Electron app.
    pub fn method_name(&self) -> &'static str {
        match (self.paid_cash > 0, self.paid_card > 0) {
            (true, true) => "gemengd",
            (false, true) => "pin",
            (false, false) if self.method == PayMethod::Card => "pin",
            _ => "contant",
        }
    }

    pub fn final_total(&self) -> i64 {
        self.paid_cash + self.paid_card
    }
}

/// Digits typed on the number pad build up cents from right to left.
pub fn push_digit(value: i64, digit: i64) -> i64 {
    let next = value * 10 + digit;
    if next > 9_999_999 { value } else { next }
}

/// Accepts "1,50" as well as "1.50".
pub fn parse_amount(text: &str) -> Option<f64> {
    let t = text.trim().trim_start_matches('€').trim().replace(',', ".");
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Valid EAN-13 in the range reserved for a shop's own products.
pub fn generate_ean13(random: [u8; 10]) -> String {
    let mut d = vec![2u32, 0];
    d.extend(random.iter().map(|b| (*b % 10) as u32));
    let sum: u32 = d.iter().enumerate().map(|(i, v)| v * if i % 2 == 0 { 1 } else { 3 }).sum();
    d.push((10 - sum % 10) % 10);
    d.iter().map(u32::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(price: f64, tax: f64, qty: f64) -> CartItem {
        CartItem { product_id: None, name: "x".into(), price, tax_rate: tax, quantity: qty }
    }

    #[test]
    fn totals_without_discount() {
        let t = totals(&[item(1.21, 21.0, 2.0), item(1.09, 9.0, 1.0)], 0);
        assert_eq!(cents(t.total), 351);
        assert_eq!(cents(t.tax), 51);
        assert_eq!(cents(t.subtotal), 300);
    }

    #[test]
    fn discount_lowers_vat() {
        let t = totals(&[item(121.0, 21.0, 1.0)], 6050);
        assert_eq!(cents(t.total), 6050);
        assert_eq!(cents(t.tax), 1050);
    }

    #[test]
    fn discount_never_exceeds_total_and_parts_add_up() {
        let items = [item(0.99, 21.0, 1.0), item(2.49, 9.0, 3.0), item(0.10, 0.0, 1.0)];
        let t = totals(&items, 333);
        assert_eq!(cents(t.line_discounts.iter().sum()), 333);
        assert_eq!(cents(totals(&items, 999_999).total), 0);
    }

    #[test]
    fn cash_rounding() {
        for (i, o) in [(1001, 1000), (1002, 1000), (1003, 1005), (1007, 1005), (1008, 1010)] {
            assert_eq!(round_to_5(i), o);
        }
    }

    #[test]
    fn cash_payment_with_change() {
        let mut p = Payment::new(1003);
        p.entered = 2000;
        assert_eq!(p.confirm(), PayStep::Done);
        assert_eq!((p.paid_cash, p.change, p.final_total(), p.method_name()), (1005, 995, 1005, "contant"));
    }

    #[test]
    fn card_is_exact() {
        let mut p = Payment::new(1003);
        p.select(PayMethod::Card);
        assert_eq!(p.confirm(), PayStep::Done);
        assert_eq!((p.final_total(), p.method_name()), (1003, "pin"));
    }

    #[test]
    fn split_payment_total_is_what_was_paid() {
        let mut p = Payment::new(1002);
        p.entered = 500;
        assert_eq!(p.confirm(), PayStep::Partial { applied: 500, open: 502 });
        assert_eq!(p.confirm(), PayStep::Done);
        assert_eq!((p.paid_cash, p.paid_card, p.final_total(), p.method_name()), (500, 502, 1002, "gemengd"));
    }

    #[test]
    fn fully_discounted_sale_can_be_completed() {
        let mut p = Payment::new(0);
        assert!(p.can_confirm());
        assert_eq!(p.confirm(), PayStep::Done);
        assert_eq!((p.final_total(), p.method_name()), (0, "contant"));
    }

    #[test]
    fn numpad_and_parsing() {
        let v = [7, 9, 6].iter().fold(0, |v, d| push_digit(v, *d));
        assert_eq!(v, 796);
        assert_eq!(push_digit(9_999_999, 1), 9_999_999);
        assert_eq!(parse_amount(" 1,50 "), Some(1.5));
        assert_eq!(parse_amount("abc"), None);
    }

    #[test]
    fn ean13_checksum() {
        let code = generate_ean13([0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
        assert_eq!(code.len(), 13);
        let sum: u32 = code.bytes().enumerate().map(|(i, b)| (b - b'0') as u32 * if i % 2 == 0 { 1 } else { 3 }).sum();
        assert_eq!(sum % 10, 0);
    }
}
