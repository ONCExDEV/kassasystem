//! The register page: products, cart, paying, parking, refunds and receipts.
use super::*;
use crate::calc::{cents, euros, totals, PayStep, Totals};
use crate::format::{amount, euro, euro_cents, number, quantity, short_date_time, user_name};
use crate::i18n::trf;
use crate::receipt::{Receipt, RowKind};
use crate::sales::{NewSale, ParkedCart};
use crate::ui::{Card, CartLine, Chip, Entry, Paper, PaperItem, PaperRow, ReturnLine};
use serde_json::json;

#[derive(Clone)]
pub(super) enum CardKind {
    Quick(String, f64),
    Product(i64),
}

pub(super) fn paper(r: &Receipt) -> Paper {
    Paper {
        shop: text(&r.shop_name),
        shop_lines: texts(r.shop_lines.clone()),
        title: text(&r.title),
        title_sub: text(&r.title_sub),
        customer: texts(r.customer.clone()),
        items: list(
            r.items
                .iter()
                .map(|(q, name, v)| PaperItem { quantity: text(q), name: text(name), amount: text(euro(*v)) })
                .collect(),
        ),
        rows: list(
            r.rows
                .iter()
                .map(|(label, v, other, kind)| PaperRow {
                    label: text(label),
                    value: text(v.map(euro).unwrap_or_else(|| other.clone())),
                    kind: match kind {
                        RowKind::Normal => 0,
                        RowKind::Total => 1,
                        RowKind::Small => 2,
                    },
                })
                .collect(),
        ),
        footer: texts(r.footer.clone()),
        thanks: text(&r.thanks),
    }
}

impl App {
    pub(super) fn show_chips(&self) {
        let mut chips = vec![Chip { id: -1, name: text(tr("All")), color: color("#3a4358") }];
        chips.extend(self.categories.iter().map(|c| Chip { id: c.id as i32, name: text(&c.name), color: color(&c.color) }));
        self.set(|s| s.set_chips(list(chips)));
    }

    pub(super) fn show_cards(&mut self) {
        if !self.categories.iter().any(|c| c.id == self.category) {
            self.category = -1;
        }
        let mut cards: Vec<(CardKind, Card)> = vec![];
        if self.setting("quick_btw_enabled") != "0" {
            let fixed = [9.0, 21.0].map(|r| (trf("VAT {0}%", &[&number(r)]), r));
            for (label, rate) in fixed.into_iter().chain(self.quick.iter().map(|q| (q.label.clone(), q.tax_rate))) {
                let card = Card {
                    name: text(&label),
                    price: text(tr("Enter amount")),
                    barcode: Default::default(),
                    quick: true,
                    sold_out: false,
                    strip: color("#8fa8f9"),
                };
                cards.push((CardKind::Quick(label, rate), card));
            }
        }
        let before = cards.len();
        let accent = ui::Theme::get(&self.ui()).get_accent();
        for p in &self.products {
            if p.active == 0 || (self.category != -1 && p.category_id != Some(self.category)) || !p.matches(&self.search) {
                continue;
            }
            let strip = match (&p.color, self.categories.iter().find(|c| Some(c.id) == p.category_id)) {
                (Some(c), _) if !c.is_empty() => color(c),
                (_, Some(c)) => color(&c.color),
                _ => accent,
            };
            let card = Card {
                name: text(&p.name),
                price: text(euro(p.price)),
                barcode: text(p.barcode.as_deref().unwrap_or_default()),
                sold_out: p.sold_out(),
                quick: false,
                strip,
            };
            cards.push((CardKind::Product(p.id), card));
        }
        let empty = cards.len() == before;
        let (kinds, cards): (Vec<_>, Vec<_>) = cards.into_iter().unzip();
        self.cards = kinds;
        let chip = self.category as i32;
        self.set(|s| {
            s.set_chip(chip);
            s.set_cards(list(cards));
            s.set_cards_empty(empty);
        });
    }

    // ---------- cart ----------

    fn totals(&self) -> Totals {
        totals(&self.cart, self.discount)
    }

    pub(super) fn show_cart(&mut self) {
        if self.cart.is_empty() {
            self.discount = 0;
        }
        let t = self.totals();
        let lines = self
            .cart
            .iter()
            .map(|i| CartLine {
                name: text(&i.name),
                each: text(trf("{0} each", &[&euro(i.price)])),
                quantity: text(number(i.quantity)),
                total: text(euro(i.total())),
            })
            .collect();
        self.set(|s| {
            s.set_cart(list(lines));
            s.set_total(text(euro(t.total)));
            s.set_vat(text(euro(t.tax)));
            s.set_discount(text(if t.discount > 0.0 { euro(-t.discount) } else { String::new() }));
        });
        let (port, baud) = self.display_port();
        self.display.cart(&port, baud, self.cart.last().map(|i| i.name.as_str()), t.total);
    }

    pub(super) fn display_port(&self) -> (String, u32) {
        (self.setting("customer_display_port").to_string(), self.setting("customer_display_baud").parse().unwrap_or(9600))
    }

    pub(super) fn press_card(&mut self, index: usize) -> Res<()> {
        match self.cards.get(index).cloned() {
            Some(CardKind::Product(id)) => {
                if let Some(p) = self.products.iter().find(|p| p.id == id).cloned() {
                    self.add(&p);
                }
                self.refocus();
            }
            Some(CardKind::Quick(label, rate)) => {
                self.entered = 0;
                self.set(|s| {
                    s.set_amount_title(text(&label));
                    s.set_amount("0,00".into());
                });
                self.quick_sale = (label, rate);
                self.open(Modal::Amount);
            }
            None => {}
        }
        Ok(())
    }

    fn add(&mut self, p: &Product) {
        self.line = self.cart.iter().position(|i| i.product_id == Some(p.id)).unwrap_or(self.cart.len());
        match self.cart.get_mut(self.line) {
            Some(i) => i.quantity += 1.0,
            None => self.cart.push(CartItem {
                product_id: Some(p.id),
                name: p.name.clone(),
                price: p.price,
                tax_rate: p.tax_rate,
                quantity: 1.0,
            }),
        }
        self.show_cart();
    }

    pub(super) fn change_quantity(&mut self, index: usize, by: f64) -> Res<()> {
        if let Some(i) = self.cart.get_mut(index) {
            i.quantity += by;
            if i.quantity <= 0.0 {
                self.cart.remove(index);
                self.line = self.cart.len().saturating_sub(1);
            } else {
                self.line = index;
            }
        }
        self.show_cart();
        self.refocus();
        Ok(())
    }

    /// For one line of the cart, or with -1 the one that was touched last.
    pub(super) fn open_quantity(&mut self, index: i64) -> Res<()> {
        if self.cart.is_empty() {
            return Err(tr("The cart is empty"));
        }
        self.line = usize::try_from(index).unwrap_or(self.line).min(self.cart.len() - 1);
        let item = &self.cart[self.line];
        self.entered = 0;
        self.set(|s| {
            s.set_amount_title(text(&item.name));
            s.set_amount(text(number(item.quantity)));
        });
        self.open(Modal::Quantity);
        Ok(())
    }

    pub(super) fn confirm_quantity(&mut self) -> Res<()> {
        let mut shown = SharedString::new();
        self.set(|s| shown = s.get_amount());
        // Nothing typed: the number stays what it was.
        if self.entered != 0 || shown == "0" {
            // A scanned barcode ends up here too, and must not become a quantity.
            if !(1..=9999).contains(&self.entered) {
                self.entered = 0;
                self.set(|s| s.set_amount("0".into()));
                return Err(tr("Enter a number from 1 to 9999"));
            }
            if let Some(i) = self.cart.get_mut(self.line) {
                i.quantity = self.entered as f64;
            }
        }
        self.close_modal();
        self.show_cart();
        Ok(())
    }

    pub(super) fn clear_cart(&mut self) {
        self.cart.clear();
        self.discount = 0;
        self.show_cart();
    }

    pub(super) fn scan(&mut self, code: &str) -> Res<()> {
        let code = code.trim();
        self.refocus();
        if code.is_empty() {
            return Ok(());
        }
        let found = self.db.lock().product_by_barcode(code)?;
        match found {
            Some(p) => {
                self.add(&p);
                self.toast(trf("{0} added", &[&p.name]));
            }
            None => self.toast(trf("Unknown barcode: {0}", &[code])),
        }
        Ok(())
    }

    /// A barcode from a phone that is used as the scanner.
    pub(super) fn phone_scan(&mut self, code: &str) -> crate::server::Scanned {
        let mut now = (Stage::Setup, Modal::None, false);
        self.set(|s| now = (s.get_stage(), s.get_modal(), !s.get_question().is_empty() || !s.get_busy().is_empty()));
        if now.0 != Stage::Main {
            return Err((409, tr("Open the register first")));
        }
        // Somebody may be paying: the cart must not change under their hands.
        if now.1 != Modal::None || now.2 {
            return Err((409, tr("Close the window that is open on the register first")));
        }
        // With or without the leading zero of a UPC code.
        let mut spellings = vec![code.to_string()];
        if code.bytes().all(|b| b.is_ascii_digit()) {
            match code.len() {
                13 if code.starts_with('0') => spellings.push(code[1..].to_string()),
                12 => spellings.push(format!("0{code}")),
                _ => {}
            }
        }
        for code in spellings.iter().filter(|c| !c.is_empty()) {
            let found = self.db.lock().product_by_barcode(code).map_err(|e| (500, e))?;
            if let Some(p) = found {
                self.add(&p);
                self.toast(trf("{0} added", &[&p.name]));
                return Ok(json!({
                    "name": p.name,
                    "price": p.price,
                    "barcode": p.barcode,
                    "quantity": self.cart[self.line].quantity,
                    "total": self.totals().total,
                }));
            }
        }
        Err((404, trf("Unknown barcode: {0}", &[code])))
    }

    pub(super) fn confirm_amount(&mut self) -> Res<()> {
        if self.entered <= 0 {
            return Err(tr("Enter an amount"));
        }
        let (name, tax_rate) = self.quick_sale.clone();
        self.line = self.cart.len();
        self.cart.push(CartItem { product_id: None, name, price: euros(self.entered), tax_rate, quantity: 1.0 });
        self.close_modal();
        self.show_cart();
        Ok(())
    }

    // ---------- discount ----------

    pub(super) fn open_discount(&mut self) -> Res<()> {
        if self.cart.is_empty() {
            return Err(tr("The cart is empty"));
        }
        self.entered = 0;
        self.set(|s| s.set_discount_mode(0));
        self.show_discount();
        self.open(Modal::Discount);
        Ok(())
    }

    pub(super) fn show_discount(&mut self) {
        let mut percent = false;
        self.set(|s| percent = s.get_discount_mode() == 1);
        let shown = if percent { format!("{}%", self.entered) } else { amount(euros(self.entered)) };
        self.set(|s| s.set_amount(text(shown)));
    }

    pub(super) fn confirm_discount(&mut self) -> Res<()> {
        let mut percent = false;
        self.set(|s| percent = s.get_discount_mode() == 1);
        let full = cents(self.cart.iter().map(CartItem::total).sum());
        self.discount = if percent {
            (full as f64 * self.entered.min(100) as f64 / 100.0).round() as i64
        } else {
            self.entered.min(full)
        };
        self.close_modal();
        self.show_cart();
        Ok(())
    }

    // ---------- pay ----------

    pub(super) fn open_pay(&mut self) -> Res<()> {
        if self.cart.is_empty() {
            return Ok(());
        }
        self.payment = Payment::new(cents(self.totals().total));
        self.customers = self.db.lock().customers()?;
        let names = std::iter::once(tr("No customer linked")).chain(self.customers.iter().map(|c| c.name.clone()));
        let names = texts(names);
        self.set(|s| {
            s.set_pay_customers(names);
            s.set_pay_customer(0);
            s.set_pay_invoice(false);
        });
        self.show_payment();
        self.open(Modal::Pay);
        Ok(())
    }

    pub(super) fn show_payment(&mut self) {
        let p = &self.payment;
        let left = p.remaining();
        let short = p.entered < left;
        let info = if p.paid_cash > 0 { trf("Already received: {0} in cash", &[&euro_cents(p.paid_cash)]) } else { String::new() };
        self.set(|s| {
            s.set_pay_total(text(euro_cents(left)));
            s.set_pay_info(text(info));
            s.set_pay_method((p.method == PayMethod::Card) as i32);
            s.set_amount(text(amount(euros(p.entered))));
            s.set_pay_exact(text(if left > 0 { trf("Exact ({0})", &[&euro_cents(left)]) } else { String::new() }));
            s.set_pay_label(text(if short { tr("Still to pay:") } else { tr("Change:") }));
            s.set_pay_rest(text(euro_cents((left - p.entered).abs())));
            s.set_pay_ready(p.can_confirm());
        });
    }

    pub(super) fn confirm_payment(&mut self) -> Res<()> {
        if !self.payment.can_confirm() {
            return Ok(());
        }
        let cash = self.payment.method == PayMethod::Cash;
        match self.payment.confirm() {
            PayStep::Nothing => return Ok(()),
            PayStep::Partial { applied, open } => {
                self.open_drawer(false);
                self.show_payment();
                self.toast(trf("{0} received in cash, {1} still to pay", &[&euro_cents(applied), &euro_cents(open)]));
                return Ok(());
            }
            PayStep::Done => {}
        }
        let mut choice = (0, false);
        self.set(|s| choice = (s.get_pay_customer(), s.get_pay_invoice()));
        let customer = (choice.0 > 0).then(|| self.customers.get(choice.0 as usize - 1).cloned()).flatten();
        let made = {
            let db = self.db.lock();
            db.create_sale(&NewSale {
                items: &self.cart,
                totals: self.totals(),
                payment: &self.payment,
                user: self.user_name().as_deref(),
                shift_id: self.shift.as_ref().map(|s| s.id),
                customer_id: customer.as_ref().map(|c| c.id),
                is_invoice: choice.1,
            })
            .and_then(|sale| db.sale_items(sale.id).map(|items| (sale, items)))
        };
        let (sale, items) = match made {
            Ok(v) => v,
            Err(e) => {
                // Not stored, so not paid either: start again.
                self.payment = Payment::new(self.payment.total_cents);
                self.show_payment();
                return Err(e);
            }
        };
        if cash {
            self.open_drawer(false);
        }
        let total = euro(sale.total);
        self.toast(if choice.1 { trf("Invoice completed: {0}", &[&total]) } else { trf("Sale completed: {0}", &[&total]) });
        let change = if sale.payment_method == "contant" { trf("Change: {0}", &[&euro(sale.change_given)]) } else { String::new() };
        self.cart.clear();
        self.show_cart();
        let (port, baud) = self.display_port();
        self.display.thank_you(&port, baud, sale.total);
        self.last = Some((sale, items, customer));
        self.set(|s| s.set_change(text(change)));
        self.open(Modal::PrintAsk);
        self.products_changed(json!({}))
    }

    // ---------- receipts ----------

    pub(super) fn print_receipt(&mut self) -> Res<()> {
        let Some((sale, items, customer)) = &self.last else { return Ok(()) };
        let receipt = crate::receipt::build(sale, items, &self.settings, customer.as_ref());
        let data = crate::receipt::escpos(&receipt, self.paper_width());
        self.close_modal();
        self.print(data, |a, r| match r {
            Ok(()) => a.toast(tr("Receipt sent to the printer")),
            Err(e) => a.toast(trf("Printing failed: {0}", &[&e])),
        });
        Ok(())
    }

    /// `asked`: somebody pressed the button, so a missing printer is worth a message.
    pub(super) fn open_drawer(&mut self, asked: bool) {
        if self.setting("printer_name").is_empty() && !asked {
            return;
        }
        self.print(crate::receipt::DRAWER_KICK.to_vec(), |a, r| {
            if let Err(e) = r {
                a.toast(trf("Opening the drawer failed: {0}", &[&e]));
            }
        });
    }

    pub(super) fn open_history(&mut self) -> Res<()> {
        self.form(|f| f.set_search("".into()));
        self.show_history("")?;
        self.open(Modal::History);
        Ok(())
    }

    pub(super) fn show_history(&mut self, search: &str) -> Res<()> {
        let sales = self.db.lock().sales(search.trim().parse().ok())?;
        let entries = sales
            .iter()
            .map(|s| {
                let mut title = trf("Receipt #{0}", &[&s.id.to_string()]);
                if s.refund_of_sale_id.is_some() {
                    title += &format!(" ({})", tr("refund"));
                } else if s.is_invoice {
                    title += &format!(" ({})", trf("invoice {0}", &[s.doc_number.as_deref().unwrap_or("")]).trim_end());
                }
                let mut sub = vec![short_date_time(&s.created_at)];
                sub.extend(s.user_name.as_deref().filter(|u| !u.is_empty()).map(user_name));
                sub.push(euro(s.total));
                Entry { id: s.id as i32, title: text(title), sub: text(sub.join(" · ")) }
            })
            .collect();
        self.set(|s| s.set_entries(list(entries)));
        Ok(())
    }

    pub(super) fn view_receipt(&mut self, id: i64) -> Res<()> {
        let (sale, items, customer) = {
            let db = self.db.lock();
            let sale = db.sale(id)?.ok_or_else(|| tr("Receipt not found"))?;
            let customer = db.customers()?.into_iter().find(|c| Some(c.id) == sale.customer_id);
            (sale, db.sale_items(id)?, customer)
        };
        let shown = paper(&crate::receipt::build(&sale, &items, &self.settings, customer.as_ref()));
        self.last = Some((sale, items, customer));
        self.set(|s| s.set_paper(shown));
        self.open(Modal::Receipt);
        Ok(())
    }

    // ---------- park ----------

    pub(super) fn open_park(&mut self) -> Res<()> {
        if self.cart.is_empty() {
            return Err(tr("The cart is empty"));
        }
        self.form(|f| f.set_name("".into()));
        self.open(Modal::Park);
        Ok(())
    }

    pub(super) fn park(&mut self) -> Res<()> {
        let mut label = SharedString::new();
        self.form(|f| label = f.get_name());
        let cart = ParkedCart { items: self.cart.clone(), discount_cents: self.discount };
        self.db.lock().park(label.trim(), &cart, self.user_name().as_deref())?;
        self.clear_cart();
        self.close_modal();
        self.toast(tr("Receipt parked"));
        Ok(())
    }

    pub(super) fn open_parked(&mut self) -> Res<()> {
        let parked = self.db.lock().parked()?;
        let entries = parked
            .iter()
            .map(|p| {
                let when = short_date_time(&p.created_at);
                let title = p.label.clone().filter(|l| !l.is_empty()).unwrap_or_else(|| trf("Receipt of {0}", &[&when]));
                let mut sub = vec![when];
                sub.extend(p.user_name.as_deref().filter(|u| !u.is_empty()).map(user_name));
                Entry { id: p.id as i32, title: text(title), sub: text(sub.join(" · ")) }
            })
            .collect();
        self.set(|s| s.set_entries(list(entries)));
        self.open(Modal::Parked);
        Ok(())
    }

    pub(super) fn resume_parked(&mut self, id: i64) -> Res<()> {
        if self.cart.is_empty() {
            return self.resume_now(id);
        }
        self.ask(
            &tr("There are still products in the cart. Replace them with the parked receipt?"),
            &tr("Replace"),
            true,
            move |a| a.resume_now(id),
        );
        Ok(())
    }

    fn resume_now(&mut self, id: i64) -> Res<()> {
        let cart = {
            let db = self.db.lock();
            let cart = db.parked_cart(id)?.ok_or_else(|| tr("This item no longer exists"))?;
            db.delete_parked(id)?;
            cart
        };
        self.cart = cart.items;
        self.discount = cart.discount_cents;
        self.show_cart();
        self.close_modal();
        self.toast(tr("Receipt resumed"));
        Ok(())
    }

    pub(super) fn delete_parked(&mut self, id: i64) -> Res<()> {
        self.ask(&tr("Delete this parked receipt?"), &tr("Delete"), true, move |a| {
            a.db.lock().delete_parked(id)?;
            a.open_parked()
        });
        Ok(())
    }

    // ---------- refund ----------

    pub(super) fn open_refund(&mut self) -> Res<()> {
        self.refund = None;
        self.form(|f| {
            f.set_search("".into());
            f.set_info("".into());
        });
        self.set(|s| s.set_returns(list(vec![])));
        self.open(Modal::Refund);
        Ok(())
    }

    pub(super) fn find_refund(&mut self) -> Res<()> {
        let mut number_text = SharedString::new();
        self.form(|f| {
            number_text = f.get_search();
            f.set_info("".into());
        });
        self.refund = None;
        self.set(|s| s.set_returns(list(vec![])));
        let Ok(id) = number_text.trim().parse::<i64>() else { return Ok(()) };
        let found = self.db.lock().refundable(id);
        match found {
            Err(e) => self.form(|f| f.set_info(text(e))),
            Ok((sale, lines)) => {
                self.refund = Some((id, lines.iter().map(|l| (false, l.max, number(l.max))).collect()));
                let shown = lines
                    .iter()
                    .map(|l| {
                        let each = (l.item.total - l.item.discount_amount) / l.item.quantity;
                        ReturnLine {
                            title: text(format!("{} ({} {})", l.item.name, quantity(l.max), euro(each * l.max))),
                            checked: false,
                            quantity: text(number(l.max)),
                        }
                    })
                    .collect();
                self.set(|s| {
                    s.set_pay_method((sale.payment_method == "pin") as i32);
                    s.set_returns(list(shown));
                });
            }
        }
        Ok(())
    }

    pub(super) fn check_refund(&mut self, index: usize) -> Res<()> {
        if let Some(l) = self.refund.as_mut().and_then(|r| r.1.get_mut(index)) {
            l.0 = !l.0;
            let (checked, quantity) = (l.0, text(&l.2));
            self.set(|s| {
                let rows = s.get_returns();
                if let Some(mut row) = rows.row_data(index) {
                    row.checked = checked;
                    row.quantity = quantity;
                    rows.set_row_data(index, row);
                }
            });
        }
        Ok(())
    }

    pub(super) fn confirm_refund(&mut self) -> Res<()> {
        let Some((id, lines)) = self.refund.clone() else { return self.find_refund() };
        let mut wanted = vec![];
        for (i, (checked, max, entered)) in lines.iter().enumerate() {
            if *checked {
                let quantity = crate::calc::parse_amount(entered).filter(|q| *q > 0.0).ok_or_else(|| tr("Enter a valid quantity"))?;
                if quantity > *max {
                    return Err(trf("At most {0} can be returned", &[&number(*max)]));
                }
                wanted.push((i, quantity));
            }
        }
        if wanted.is_empty() {
            return Err(tr("Select at least 1 item to return"));
        }
        let mut method = PayMethod::Cash;
        self.set(|s| {
            if s.get_pay_method() == 1 {
                method = PayMethod::Card;
            }
        });
        let (sale, items) = {
            let db = self.db.lock();
            let sale = db.refund(id, &wanted, method, self.user_name().as_deref(), self.shift.as_ref().map(|s| s.id))?;
            let items = db.sale_items(sale.id)?;
            (sale, items)
        };
        if method == PayMethod::Cash {
            self.open_drawer(false);
        }
        self.toast(trf("Refund processed: {0}", &[&euro(sale.total)]));
        self.refund = None;
        self.last = Some((sale, items, None));
        self.set(|s| s.set_change("".into()));
        self.open(Modal::PrintAsk);
        self.products_changed(json!({}))
    }
}
