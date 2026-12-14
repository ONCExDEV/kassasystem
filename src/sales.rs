//! Sales, refunds, parked receipts, shifts, reports and staff accounts.
use crate::calc::{cents, euros, round_to_5, vat_part, CartItem, PayMethod, Payment, Totals};
use crate::db::{e2s, Db, Res};
use crate::i18n::{tr, trf};
use chrono::Datelike;
use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sale {
    pub id: i64,
    pub created_at: String,
    pub subtotal: f64,
    pub tax_total: f64,
    pub total: f64,
    pub payment_method: String,
    pub amount_received: f64,
    pub change_given: f64,
    pub amount_cash: f64,
    pub amount_pin: f64,
    pub user_name: Option<String>,
    pub shift_id: Option<i64>,
    pub customer_id: Option<i64>,
    pub discount_total: f64,
    pub refund_of_sale_id: Option<i64>,
    pub is_invoice: bool,
    pub doc_number: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SaleItem {
    pub product_id: Option<i64>,
    pub name: String,
    pub price: f64,
    pub tax_rate: f64,
    pub quantity: f64,
    /// Before discount.
    pub total: f64,
    pub discount_amount: f64,
}

pub struct NewSale<'a> {
    pub items: &'a [CartItem],
    pub totals: Totals,
    pub payment: &'a Payment,
    pub user: Option<&'a str>,
    pub shift_id: Option<i64>,
    pub customer_id: Option<i64>,
    pub is_invoice: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RefundLine {
    pub item: SaleItem,
    /// Still returnable.
    pub max: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shift {
    pub id: i64,
    pub opened_at: String,
    pub closed_at: Option<String>,
    pub opened_by: Option<String>,
    pub opening_cash: f64,
    pub counted_cash: f64,
    pub expected_cash: f64,
    pub difference: f64,
}

#[derive(Debug, Clone, Default)]
pub struct ShiftTotals {
    pub count: i64,
    pub revenue: f64,
    pub cash: f64,
    pub card: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct User {
    pub id: i64,
    pub name: String,
    pub role: String,
    pub active: bool,
    pub pincode_length: i64,
}

impl User {
    pub fn is_admin(&self) -> bool {
        self.role == "beheerder"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ParkedCart {
    #[serde(default)]
    pub items: Vec<CartItem>,
    #[serde(rename = "discountCents", default)]
    pub discount_cents: i64,
}

#[derive(Debug, Clone, Default)]
pub struct Parked {
    pub id: i64,
    pub created_at: String,
    pub label: Option<String>,
    pub user_name: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub count: i64,
    pub revenue: f64,
    pub discount: f64,
    /// rate, revenue including VAT, VAT
    pub vat: Vec<(f64, f64, f64)>,
    pub employees: Vec<(String, i64, f64)>,
    pub products: Vec<(String, f64, f64)>,
    pub sales: Vec<Sale>,
}

fn sale(r: &Row) -> rusqlite::Result<Sale> {
    let f = |k: &str| r.get::<_, Option<f64>>(k).map(|v| v.unwrap_or(0.0));
    Ok(Sale {
        id: r.get("id")?,
        created_at: r.get("created_at")?,
        subtotal: r.get("subtotal")?,
        tax_total: r.get("tax_total")?,
        total: r.get("total")?,
        payment_method: r.get("payment_method")?,
        amount_received: f("amount_received")?,
        change_given: f("change_given")?,
        amount_cash: f("amount_cash")?,
        amount_pin: f("amount_pin")?,
        user_name: r.get("user_name")?,
        shift_id: r.get("shift_id")?,
        customer_id: r.get("customer_id")?,
        discount_total: f("discount_total")?,
        refund_of_sale_id: r.get("refund_of_sale_id")?,
        is_invoice: r.get::<_, i64>("is_invoice")? != 0,
        doc_number: r.get("doc_number")?,
    })
}

fn shift(r: &Row) -> rusqlite::Result<Shift> {
    let f = |k: &str| r.get::<_, Option<f64>>(k).map(|v| v.unwrap_or(0.0));
    Ok(Shift {
        id: r.get("id")?,
        opened_at: r.get("opened_at")?,
        closed_at: r.get("closed_at")?,
        opened_by: r.get("opened_by")?,
        opening_cash: f("opening_cash")?,
        counted_cash: f("counted_cash")?,
        expected_cash: f("expected_cash")?,
        difference: f("difference")?,
    })
}

fn user(r: &Row) -> rusqlite::Result<User> {
    Ok(User {
        id: r.get("id")?,
        name: r.get("name")?,
        role: r.get("role")?,
        active: r.get::<_, i64>("active")? != 0,
        pincode_length: r.get("pincode_length")?,
    })
}

/// Every sale line with its share of the discount. The Electron app only
/// stored the discount on the receipt, so for its sales the share is computed.
const NET_ITEMS: &str = "
  SELECT si.*, s.created_at AS sold_at, s.user_name AS sold_by,
    CASE WHEN COALESCE(s.discount_total, 0) > 0
          AND (SELECT SUM(discount_amount) FROM sale_items x WHERE x.sale_id = s.id) = 0
          AND (SELECT SUM(total) FROM sale_items x WHERE x.sale_id = s.id) > 0
         THEN s.discount_total * si.total / (SELECT SUM(total) FROM sale_items x WHERE x.sale_id = s.id)
         ELSE COALESCE(si.discount_amount, 0) END AS disc
  FROM sale_items si JOIN sales s ON s.id = si.sale_id";

fn insert_item(c: &Connection, sale_id: i64, i: &SaleItem) -> Res<()> {
    c.execute(
        "INSERT INTO sale_items (sale_id, product_id, name, price, tax_rate, quantity, total, discount_amount) VALUES (?,?,?,?,?,?,?,?)",
        params![sale_id, i.product_id, i.name, i.price, i.tax_rate, i.quantity, i.total, i.discount_amount],
    )
    .map_err(e2s)?;
    Ok(())
}

/// Books sold (positive) or returned (negative) quantity out of the stock.
fn move_stock(c: &Connection, i: &SaleItem, reason: &str, user: Option<&str>) -> Res<()> {
    if let Some(id) = i.product_id {
        c.execute("UPDATE products SET stock = stock - ? WHERE id = ? AND track_stock = 1", params![i.quantity, id]).map_err(e2s)?;
        c.execute(
            "INSERT INTO stock_mutations (product_id, product_name, qty_change, reason, user_name) VALUES (?,?,?,?,?)",
            params![id, i.name, -i.quantity, reason, user],
        )
        .map_err(e2s)?;
    }
    Ok(())
}

fn next_invoice_number(c: &Connection) -> Res<String> {
    let year = chrono::Local::now().year();
    let key = format!("invoice_seq_{year}");
    let last: Option<String> =
        c.query_row("SELECT value FROM settings WHERE key = ?", [&key], |r| r.get(0)).optional().map_err(e2s)?;
    let next = last.and_then(|v| v.parse::<i64>().ok()).unwrap_or(0) + 1;
    c.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
        [&key, &next.to_string()],
    )
    .map_err(e2s)?;
    Ok(format!("{year}-{next:04}"))
}

impl Db {
    // ---------- sales ----------
    pub fn create_sale(&self, n: &NewSale) -> Res<Sale> {
        let p = n.payment;
        let total = euros(p.final_total());
        let id = self.transaction(|c| {
            let doc = if n.is_invoice { Some(next_invoice_number(c)?) } else { None };
            c.execute(
                "INSERT INTO sales (subtotal, tax_total, total, payment_method, amount_received, change_given, amount_cash,
                   amount_pin, user_name, shift_id, customer_id, discount_total, is_invoice, doc_number)
                 VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                params![
                    n.totals.subtotal,
                    n.totals.tax,
                    total,
                    p.method_name(),
                    euros(p.paid_cash + p.change),
                    euros(p.change),
                    euros(p.paid_cash),
                    euros(p.paid_card),
                    n.user,
                    n.shift_id,
                    n.customer_id,
                    n.totals.discount,
                    n.is_invoice as i64,
                    doc
                ],
            )
            .map_err(e2s)?;
            let id = c.last_insert_rowid();
            for (i, d) in n.items.iter().zip(&n.totals.line_discounts) {
                let item = SaleItem {
                    product_id: i.product_id,
                    name: i.name.clone(),
                    price: i.price,
                    tax_rate: i.tax_rate,
                    quantity: i.quantity,
                    total: i.total(),
                    discount_amount: *d,
                };
                insert_item(c, id, &item)?;
                move_stock(c, &item, "verkoop", n.user)?;
            }
            Ok(id)
        })?;
        self.audit(n.user, "verkoop", json!({ "sale_id": id, "total": total, "payment_method": p.method_name() }));
        self.sale(id)?.ok_or_else(|| tr("Receipt not found"))
    }

    pub fn sale(&self, id: i64) -> Res<Option<Sale>> {
        self.one("SELECT * FROM sales WHERE id = ?", [id], sale)
    }

    pub fn sale_items(&self, id: i64) -> Res<Vec<SaleItem>> {
        self.all(&format!("{NET_ITEMS} WHERE si.sale_id = ? ORDER BY si.id"), [id], |r| {
            Ok(SaleItem {
                product_id: r.get("product_id")?,
                name: r.get("name")?,
                price: r.get("price")?,
                tax_rate: r.get("tax_rate")?,
                quantity: r.get("quantity")?,
                total: r.get("total")?,
                discount_amount: r.get("disc")?,
            })
        })
    }

    /// Newest first. `id` filters on one receipt number.
    pub fn sales(&self, id: Option<i64>) -> Res<Vec<Sale>> {
        match id {
            Some(id) => Ok(self.sale(id)?.into_iter().collect()),
            None => self.all("SELECT * FROM sales ORDER BY id DESC", [], sale),
        }
    }

    // ---------- refunds ----------
    /// The lines of a receipt with what can still be returned of each.
    pub fn refundable(&self, sale_id: i64) -> Res<(Sale, Vec<RefundLine>)> {
        let s = self.sale(sale_id)?.ok_or_else(|| tr("Receipt not found"))?;
        if s.refund_of_sale_id.is_some() || s.total < 0.0 {
            return Err(tr("This is already a credit note and cannot be refunded again"));
        }
        let mut returned: Vec<(String, f64, f64)> = self.all(
            "SELECT si.name, si.price, -SUM(si.quantity) FROM sale_items si JOIN sales s ON s.id = si.sale_id
             WHERE s.refund_of_sale_id = ? GROUP BY si.name, si.price",
            [sale_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let lines: Vec<RefundLine> = self
            .sale_items(sale_id)?
            .into_iter()
            .map(|item| {
                let mut max = item.quantity;
                for r in returned.iter_mut().filter(|r| r.0 == item.name && r.1 == item.price) {
                    let used = r.2.min(max);
                    r.2 -= used;
                    max -= used;
                }
                RefundLine { item, max }
            })
            .filter(|l| l.max > 1e-9)
            .collect();
        if lines.is_empty() {
            return Err(tr("Everything on this receipt has already been refunded"));
        }
        Ok((s, lines))
    }

    /// `wanted` holds (index in the lines of `refundable`, quantity).
    pub fn refund(
        &self,
        sale_id: i64,
        wanted: &[(usize, f64)],
        method: PayMethod,
        user: Option<&str>,
        shift_id: Option<i64>,
    ) -> Res<Sale> {
        let (_, lines) = self.refundable(sale_id)?;
        let mut items = vec![];
        for (i, qty) in wanted {
            let l = lines.get(*i).ok_or_else(|| tr("Receipt not found"))?;
            let qty = qty.min(l.max);
            if qty > 0.0 {
                // What the customer really paid per piece.
                let net = (l.item.total - l.item.discount_amount) / l.item.quantity * qty;
                items.push(SaleItem { quantity: -qty, total: -net, discount_amount: 0.0, ..l.item.clone() });
            }
        }
        if items.is_empty() {
            return Err(tr("Select at least 1 item to refund"));
        }
        let exact: f64 = items.iter().map(|i| i.total).sum();
        let tax: f64 = items.iter().map(|i| vat_part(i.total, i.tax_rate)).sum();
        let cash = method == PayMethod::Cash;
        let total = euros(if cash { -round_to_5(cents(-exact)) } else { cents(exact) });
        let id = self.transaction(|c| {
            c.execute(
                "INSERT INTO sales (subtotal, tax_total, total, payment_method, amount_cash, amount_pin, user_name, shift_id, refund_of_sale_id)
                 VALUES (?,?,?,?,?,?,?,?,?)",
                params![
                    exact - tax,
                    tax,
                    total,
                    if cash { "contant" } else { "pin" },
                    if cash { total } else { 0.0 },
                    if cash { 0.0 } else { total },
                    user,
                    shift_id,
                    sale_id
                ],
            )
            .map_err(e2s)?;
            let id = c.last_insert_rowid();
            for i in &items {
                insert_item(c, id, i)?;
                move_stock(c, i, "retour", user)?;
            }
            Ok(id)
        })?;
        self.audit(user, "retour", json!({ "refund_sale_id": id, "original_sale_id": sale_id, "total": total }));
        self.sale(id)?.ok_or_else(|| tr("Receipt not found"))
    }

    // ---------- parked receipts ----------
    pub fn park(&self, label: &str, cart: &ParkedCart, user: Option<&str>) -> Res<()> {
        let label = Some(label.trim()).filter(|l| !l.is_empty());
        self.conn()
            .execute(
                "INSERT INTO parked_sales (label, cart_json, user_name) VALUES (?, ?, ?)",
                params![label, serde_json::to_string(cart).map_err(e2s)?, user],
            )
            .map_err(e2s)?;
        Ok(())
    }

    pub fn parked(&self) -> Res<Vec<Parked>> {
        self.all("SELECT id, created_at, label, user_name FROM parked_sales ORDER BY id DESC", [], |r| {
            Ok(Parked { id: r.get(0)?, created_at: r.get(1)?, label: r.get(2)?, user_name: r.get(3)? })
        })
    }

    pub fn parked_cart(&self, id: i64) -> Res<Option<ParkedCart>> {
        let json: Option<String> = self.one("SELECT cart_json FROM parked_sales WHERE id = ?", [id], |r| r.get(0))?;
        json.map(|j| serde_json::from_str(&j).map_err(e2s)).transpose()
    }

    pub fn delete_parked(&self, id: i64) -> Res<()> {
        self.conn().execute("DELETE FROM parked_sales WHERE id = ?", [id]).map_err(e2s)?;
        Ok(())
    }

    // ---------- shifts ----------
    pub fn open_shift(&self) -> Res<Option<Shift>> {
        self.one("SELECT * FROM shifts WHERE closed_at IS NULL ORDER BY id DESC LIMIT 1", [], shift)
    }

    pub fn start_shift(&self, opening_cash: f64, user: Option<&str>) -> Res<Shift> {
        self.conn()
            .execute("INSERT INTO shifts (opened_by, opening_cash) VALUES (?, ?)", params![user, opening_cash])
            .map_err(e2s)?;
        self.audit(user, "kas_geopend", json!({ "opening_cash": opening_cash }));
        self.open_shift()?.ok_or_else(|| tr("No active shift"))
    }

    pub fn shift_totals(&self, id: i64) -> Res<ShiftTotals> {
        Ok(self
            .one(
                "SELECT COUNT(*), COALESCE(SUM(total),0), COALESCE(SUM(amount_cash),0), COALESCE(SUM(amount_pin),0) FROM sales WHERE shift_id = ?",
                [id],
                |r| Ok(ShiftTotals { count: r.get(0)?, revenue: r.get(1)?, cash: r.get(2)?, card: r.get(3)? }),
            )?
            .unwrap_or_default())
    }

    pub fn close_shift(&self, id: i64, counted: f64, user: Option<&str>) -> Res<Shift> {
        let s = self.one("SELECT * FROM shifts WHERE id = ?", [id], shift)?.ok_or_else(|| tr("No active shift"))?;
        let expected = euros(cents(s.opening_cash + self.shift_totals(id)?.cash));
        let difference = euros(cents(counted - expected));
        self.conn()
            .execute(
                "UPDATE shifts SET closed_at = datetime('now','localtime'), closed_by=?, counted_cash=?, expected_cash=?, difference=? WHERE id=?",
                params![user, counted, expected, difference, id],
            )
            .map_err(e2s)?;
        self.audit(
            user,
            "kas_gesloten",
            json!({ "shift_id": id, "expected": expected, "counted": counted, "difference": difference }),
        );
        self.one("SELECT * FROM shifts WHERE id = ?", [id], shift)?.ok_or_else(|| tr("No active shift"))
    }

    // ---------- reports ----------
    /// Dates as YYYY-MM-DD, both included.
    pub fn report(&self, from: &str, to: &str, user: Option<&str>) -> Res<Report> {
        let p = params![from, to, user];
        let mut rep = self
            .one(
                "SELECT COUNT(*), COALESCE(SUM(total),0), COALESCE(SUM(discount_total),0) FROM sales
                 WHERE date(created_at) BETWEEN ?1 AND ?2 AND (?3 IS NULL OR user_name = ?3)",
                p,
                |r| Ok(Report { count: r.get(0)?, revenue: r.get(1)?, discount: r.get(2)?, ..Default::default() }),
            )?
            .unwrap_or_default();
        rep.vat = self.all(
            &format!(
                "SELECT tax_rate, SUM(total - disc), SUM((total - disc) - (total - disc) / (1 + tax_rate / 100.0)) FROM ({NET_ITEMS})
                 WHERE date(sold_at) BETWEEN ?1 AND ?2 AND (?3 IS NULL OR sold_by = ?3) GROUP BY tax_rate ORDER BY tax_rate DESC"
            ),
            p,
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        rep.employees = self.all(
            "SELECT COALESCE(user_name, 'Onbekend'), COUNT(*), COALESCE(SUM(total),0) AS t FROM sales
             WHERE date(created_at) BETWEEN ?1 AND ?2 GROUP BY user_name ORDER BY t DESC",
            params![from, to],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        rep.products = self.all(
            &format!(
                "SELECT name, SUM(quantity) AS q, SUM(total - disc) FROM ({NET_ITEMS})
                 WHERE date(sold_at) BETWEEN ?1 AND ?2 AND (?3 IS NULL OR sold_by = ?3) GROUP BY name ORDER BY q DESC, name LIMIT 20"
            ),
            p,
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        rep.sales = self.all(
            "SELECT * FROM sales WHERE date(created_at) BETWEEN ?1 AND ?2 AND (?3 IS NULL OR user_name = ?3) ORDER BY created_at DESC, id DESC",
            p,
            sale,
        )?;
        Ok(rep)
    }

    /// Semicolons and decimal commas, so Excel with Dutch settings opens it right.
    pub fn report_csv(&self, from: &str, to: &str) -> Res<String> {
        let rows =
            self.all("SELECT * FROM sales WHERE date(created_at) BETWEEN ? AND ? ORDER BY created_at ASC, id ASC", [from, to], sale)?;
        let text = |v: &str| {
            // Excel would run text starting with = + - @ as a formula.
            let v = if v.starts_with(['=', '+', '-', '@']) { format!("'{v}") } else { v.to_string() };
            format!("\"{}\"", v.replace('"', "\"\""))
        };
        let head = [
            tr("Receipt"),
            tr("Date"),
            tr("Employee"),
            tr("Payment method"),
            tr("Subtotal"),
            tr("VAT"),
            tr("Discount"),
            tr("Total"),
            tr("Type"),
            tr("Invoice number"),
        ];
        let mut out = String::from("\u{feff}");
        out += &head.join(";");
        for s in rows {
            let kind = if s.refund_of_sale_id.is_some() {
                tr("Refund")
            } else if s.is_invoice {
                tr("Invoice")
            } else {
                tr("Sale")
            };
            out += "\n";
            out += &[
                s.id.to_string(),
                text(&s.created_at),
                text(&crate::format::user_name(s.user_name.as_deref().unwrap_or(""))),
                text(&crate::format::payment_method(&s.payment_method)),
                crate::format::amount(s.subtotal),
                crate::format::amount(s.tax_total),
                crate::format::amount(s.discount_total),
                crate::format::amount(s.total),
                text(&kind),
                text(s.doc_number.as_deref().unwrap_or("")),
            ]
            .join(";");
        }
        Ok(out)
    }

    pub fn reset_reports(&self, user: Option<&str>) -> Res<()> {
        let file = self.backup()?;
        self.transaction(|c| c.execute_batch("DELETE FROM sale_items; DELETE FROM sales;").map_err(e2s))?;
        self.audit(user, "rapporten_gereset", json!({ "backup_file": file.to_string_lossy() }));
        Ok(())
    }

    // ---------- staff ----------
    pub fn users(&self) -> Res<Vec<User>> {
        self.all("SELECT * FROM users ORDER BY name COLLATE NOCASE ASC", [], user)
    }

    pub fn check_admin_pin(&self, pin: &str) -> Res<()> {
        self.one("SELECT 1 FROM users WHERE pincode = ? AND role = 'beheerder' AND active = 1", [pin], |_| Ok(()))?
            .ok_or_else(|| tr("Wrong PIN"))
    }

    pub fn login(&self, user_id: i64, pin: &str) -> Res<Option<User>> {
        let u = self.one("SELECT * FROM users WHERE id = ? AND pincode = ? AND active = 1", params![user_id, pin], user)?;
        if let Some(u) = &u {
            self.audit(Some(&u.name), "ingelogd", serde_json::Value::Null);
        }
        Ok(u)
    }

    fn valid_pin(pin: &str, length: i64) -> Res<()> {
        if pin.len() as i64 == length && pin.bytes().all(|b| b.is_ascii_digit()) {
            Ok(())
        } else {
            Err(trf("The PIN must be exactly {0} digits", &[&length.to_string()]))
        }
    }

    /// The one administrator of this register, made at first start.
    pub fn create_admin(&self, pin: &str, length: i64) -> Res<User> {
        if self.users()?.iter().any(|u| u.is_admin() && u.active) {
            return Err(tr("There can only be one administrator on this device"));
        }
        self.insert_user("Beheerder", pin, length, "beheerder", true)
    }

    fn insert_user(&self, name: &str, pin: &str, length: i64, role: &str, active: bool) -> Res<User> {
        Self::valid_pin(pin, length)?;
        self.conn()
            .execute(
                "INSERT INTO users (name, pincode, pincode_length, role, active) VALUES (?,?,?,?,?)",
                params![name, pin, length, role, active as i64],
            )
            .map_err(e2s)?;
        let id = self.conn().last_insert_rowid();
        self.audit(None, "medewerker_aangemaakt", json!({ "name": name, "role": role }));
        self.one("SELECT * FROM users WHERE id = ?", [id], user)?.ok_or_else(|| tr("Employee not found"))
    }

    /// id 0 creates an employee. An empty PIN keeps the current one.
    pub fn save_user(&self, id: i64, name: &str, pin: &str, length: i64, active: bool) -> Res<i64> {
        if id == 0 {
            if pin.is_empty() {
                return Err(tr("Enter a PIN"));
            }
            return self.insert_user(name, pin, length, "medewerker", active).map(|u| u.id);
        }
        let old = self.one("SELECT * FROM users WHERE id = ?", [id], user)?.ok_or_else(|| tr("Employee not found"))?;
        // Name and status of the administrator are fixed.
        let (name, active) = if old.is_admin() { ("Beheerder", true) } else { (name, active) };
        if !pin.is_empty() {
            Self::valid_pin(pin, length)?;
            self.conn().execute("UPDATE users SET pincode=?, pincode_length=? WHERE id=?", params![pin, length, id]).map_err(e2s)?;
        }
        self.conn().execute("UPDATE users SET name=?, active=? WHERE id=?", params![name, active as i64, id]).map_err(e2s)?;
        Ok(id)
    }

    pub fn delete_user(&self, id: i64) -> Res<()> {
        let n = self.conn().execute("DELETE FROM users WHERE id = ? AND role != 'beheerder'", [id]).map_err(e2s)?;
        if n == 0 {
            Err(tr("The administrator cannot be deleted"))
        } else {
            let own = ["theme", "cursor", "no_pin", "phone_scan", "scan_token"].map(|k| format!("user_{id}_{k}"));
            self.conn().execute("DELETE FROM settings WHERE key IN (?, ?, ?, ?, ?)", own).map_err(e2s)?;
            Ok(())
        }
    }
}
