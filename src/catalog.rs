//! Products, categories, suppliers, quick buttons, customers, scan sessions.
//! Used by both the interface and the phone server.
use crate::db::{e2s, Db, Res};
use crate::i18n::tr;
use rusqlite::{params, Row};
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub sort_order: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Product {
    pub id: i64,
    pub name: String,
    pub category_id: Option<i64>,
    pub price: f64,
    pub tax_rate: f64,
    pub barcode: Option<String>,
    pub stock: f64,
    pub track_stock: i64,
    pub active: i64,
    pub color: Option<String>,
    pub supplier_id: Option<i64>,
    pub low_stock_threshold: Option<f64>,
}

impl Product {
    pub fn is_low(&self) -> bool {
        self.track_stock != 0 && self.low_stock_threshold.is_some_and(|t| self.stock <= t)
    }
    pub fn sold_out(&self) -> bool {
        self.track_stock != 0 && self.stock <= 0.0
    }
    /// "creme" also finds "Crème".
    pub fn matches(&self, term: &str) -> bool {
        let plain = |s: &str| crate::format::strip_accents(s).to_lowercase();
        term.is_empty()
            || plain(&self.name).contains(&plain(term))
            || self.barcode.as_deref().unwrap_or("").contains(term)
    }

    /// From the JSON the phone sends (same rules as the original server).
    pub fn from_json(v: &Value) -> Res<Product> {
        let num = |k: &str| v.get(k).and_then(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse().ok())));
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        Ok(Product {
            id: 0,
            name: text("name").ok_or_else(|| tr("Enter a name"))?,
            category_id: num("category_id").map(|n| n as i64).filter(|n| *n != 0),
            price: num("price").unwrap_or(0.0),
            tax_rate: num("tax_rate").unwrap_or(21.0),
            barcode: text("barcode"),
            stock: num("stock").unwrap_or(0.0),
            track_stock: match v.get("track_stock") {
                Some(Value::Bool(b)) => *b as i64,
                Some(x) => (x.as_f64().unwrap_or(0.0) != 0.0) as i64,
                None => 0,
            },
            active: (v.get("active") != Some(&Value::Bool(false))) as i64,
            color: text("color"),
            supplier_id: num("supplier_id").map(|n| n as i64).filter(|n| *n != 0),
            low_stock_threshold: num("low_stock_threshold"),
        })
    }
}

fn category(r: &Row) -> rusqlite::Result<Category> {
    Ok(Category { id: r.get("id")?, name: r.get("name")?, color: r.get("color")?, sort_order: r.get("sort_order")? })
}

fn product(r: &Row) -> rusqlite::Result<Product> {
    Ok(Product {
        id: r.get("id")?,
        name: r.get("name")?,
        category_id: r.get("category_id")?,
        price: r.get("price")?,
        tax_rate: r.get("tax_rate")?,
        barcode: r.get("barcode")?,
        stock: r.get("stock")?,
        track_stock: r.get("track_stock")?,
        active: r.get("active")?,
        color: r.get("color")?,
        supplier_id: r.get("supplier_id")?,
        low_stock_threshold: r.get("low_stock_threshold")?,
    })
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Supplier {
    pub id: i64,
    pub name: String,
    pub contact: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Customer {
    pub id: i64,
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub address: Option<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct QuickButton {
    pub id: i64,
    pub label: String,
    pub tax_rate: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct ScanSession {
    pub id: i64,
    pub name: String,
    pub status: String,
    pub created_at: String,
    pub product_count: i64,
}

const SESSION_SQL: &str = "SELECT s.*, (SELECT COUNT(*) FROM scan_session_products sp JOIN products p ON p.id = sp.product_id \
     WHERE sp.session_id = s.id) AS product_count FROM scan_sessions s";

fn session(r: &Row) -> rusqlite::Result<ScanSession> {
    Ok(ScanSession {
        id: r.get("id")?,
        name: r.get("name")?,
        status: r.get("status")?,
        created_at: r.get("created_at")?,
        product_count: r.get("product_count")?,
    })
}

fn missing() -> String {
    tr("This item no longer exists")
}

impl Db {
    // ---------- categories ----------
    pub fn categories(&self) -> Res<Vec<Category>> {
        self.all("SELECT * FROM categories ORDER BY sort_order ASC, id ASC", [], category)
    }

    /// id 0 creates a new one.
    pub fn save_category(&self, id: i64, name: &str, color: &str) -> Res<()> {
        if id == 0 {
            self.conn().execute(
                "INSERT INTO categories (name, color, sort_order) VALUES (?, ?, (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM categories))",
                [name, color],
            )
        } else {
            self.conn().execute("UPDATE categories SET name = ?, color = ? WHERE id = ?", params![name, color, id])
        }
        .map_err(e2s)?;
        Ok(())
    }

    pub fn delete_category(&self, id: i64) -> Res<()> {
        self.transaction(|c| {
            c.execute("UPDATE products SET category_id = NULL WHERE category_id = ?", [id]).map_err(e2s)?;
            c.execute("DELETE FROM categories WHERE id = ?", [id]).map_err(e2s)?;
            Ok(())
        })
    }

    // ---------- products ----------
    pub fn products(&self) -> Res<Vec<Product>> {
        self.all("SELECT * FROM products ORDER BY name COLLATE NOCASE ASC", [], product)
    }

    pub fn product(&self, id: i64) -> Res<Option<Product>> {
        self.one("SELECT * FROM products WHERE id = ?", [id], product)
    }

    pub fn product_by_barcode(&self, code: &str) -> Res<Option<Product>> {
        self.one("SELECT * FROM products WHERE barcode = ? AND active = 1", [code], product)
    }

    pub fn save_product(&self, p: &Product) -> Res<Product> {
        let id = if p.id == 0 {
            self.conn()
                .execute(
                    "INSERT INTO products (name, category_id, price, tax_rate, barcode, stock, track_stock, active, color, supplier_id, low_stock_threshold)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                    params![
                        p.name, p.category_id, p.price, p.tax_rate, p.barcode, p.stock, p.track_stock, p.active, p.color,
                        p.supplier_id, p.low_stock_threshold
                    ],
                )
                .map_err(e2s)?;
            self.conn().last_insert_rowid()
        } else {
            self.conn()
                .execute(
                    "UPDATE products SET name=?1, category_id=?2, price=?3, tax_rate=?4, barcode=?5, stock=?6, track_stock=?7,
                     active=?8, color=?9, supplier_id=?10, low_stock_threshold=?11 WHERE id=?12",
                    params![
                        p.name, p.category_id, p.price, p.tax_rate, p.barcode, p.stock, p.track_stock, p.active, p.color,
                        p.supplier_id, p.low_stock_threshold, p.id
                    ],
                )
                .map_err(e2s)?;
            p.id
        };
        self.product(id)?.ok_or_else(missing)
    }

    /// Past sales keep their own copy of the name and price.
    pub fn delete_product(&self, id: i64) -> Res<()> {
        self.transaction(|c| {
            c.execute("DELETE FROM scan_session_products WHERE product_id = ?", [id]).map_err(e2s)?;
            c.execute("UPDATE sale_items SET product_id = NULL WHERE product_id = ?", [id]).map_err(e2s)?;
            c.execute("UPDATE stock_mutations SET product_id = NULL WHERE product_id = ?", [id]).map_err(e2s)?;
            c.execute("DELETE FROM products WHERE id = ?", [id]).map_err(e2s)?;
            Ok(())
        })
    }

    pub fn change_stock(&self, product_id: i64, change: f64, reason: &str, user: Option<&str>) -> Res<()> {
        self.transaction(|c| {
            c.execute("UPDATE products SET stock = stock + ? WHERE id = ?", params![change, product_id]).map_err(e2s)?;
            c.execute(
                "INSERT INTO stock_mutations (product_id, product_name, qty_change, reason, user_name)
                 VALUES (?1, (SELECT name FROM products WHERE id = ?1), ?2, ?3, ?4)",
                params![product_id, change, reason, user],
            )
            .map_err(e2s)?;
            Ok(())
        })?;
        self.audit(user, "voorraad_mutatie", json!({ "product_id": product_id, "qty_change": change, "reason": reason }));
        Ok(())
    }

    // ---------- suppliers ----------
    pub fn suppliers(&self) -> Res<Vec<Supplier>> {
        self.all("SELECT * FROM suppliers ORDER BY name COLLATE NOCASE ASC", [], |r| {
            Ok(Supplier {
                id: r.get("id")?,
                name: r.get("name")?,
                contact: r.get("contact")?,
                phone: r.get("phone")?,
                email: r.get("email")?,
            })
        })
    }

    pub fn save_supplier(&self, s: &Supplier) -> Res<()> {
        if s.id == 0 {
            self.conn().execute(
                "INSERT INTO suppliers (name, contact, phone, email) VALUES (?,?,?,?)",
                params![s.name, s.contact, s.phone, s.email],
            )
        } else {
            self.conn().execute(
                "UPDATE suppliers SET name=?, contact=?, phone=?, email=? WHERE id=?",
                params![s.name, s.contact, s.phone, s.email, s.id],
            )
        }
        .map_err(e2s)?;
        Ok(())
    }

    pub fn delete_supplier(&self, id: i64) -> Res<()> {
        self.transaction(|c| {
            c.execute("UPDATE products SET supplier_id = NULL WHERE supplier_id = ?", [id]).map_err(e2s)?;
            c.execute("DELETE FROM suppliers WHERE id = ?", [id]).map_err(e2s)?;
            Ok(())
        })
    }

    // ---------- customers ----------
    pub fn customers(&self) -> Res<Vec<Customer>> {
        self.all("SELECT * FROM customers ORDER BY name COLLATE NOCASE ASC", [], |r| {
            Ok(Customer {
                id: r.get("id")?,
                name: r.get("name")?,
                email: r.get("email")?,
                phone: r.get("phone")?,
                address: r.get("address")?,
                notes: r.get("notes")?,
            })
        })
    }

    pub fn save_customer(&self, c: &Customer) -> Res<()> {
        if c.id == 0 {
            self.conn().execute(
                "INSERT INTO customers (name, email, phone, address, notes) VALUES (?,?,?,?,?)",
                params![c.name, c.email, c.phone, c.address, c.notes],
            )
        } else {
            self.conn().execute(
                "UPDATE customers SET name=?, email=?, phone=?, address=?, notes=? WHERE id=?",
                params![c.name, c.email, c.phone, c.address, c.notes, c.id],
            )
        }
        .map_err(e2s)?;
        Ok(())
    }

    pub fn delete_customer(&self, id: i64) -> Res<()> {
        self.conn().execute("DELETE FROM customers WHERE id = ?", [id]).map_err(e2s)?;
        Ok(())
    }

    // ---------- quick buttons ----------
    pub fn quick_buttons(&self) -> Res<Vec<QuickButton>> {
        self.all("SELECT * FROM quick_buttons ORDER BY sort_order ASC, id ASC", [], |r| {
            Ok(QuickButton { id: r.get("id")?, label: r.get("label")?, tax_rate: r.get("tax_rate")? })
        })
    }

    pub fn save_quick_button(&self, q: &QuickButton) -> Res<()> {
        if q.id == 0 {
            self.conn().execute(
                "INSERT INTO quick_buttons (label, tax_rate, sort_order) VALUES (?, ?, (SELECT COALESCE(MAX(sort_order), -1) + 1 FROM quick_buttons))",
                params![q.label, q.tax_rate],
            )
        } else {
            self.conn().execute("UPDATE quick_buttons SET label=?, tax_rate=? WHERE id=?", params![q.label, q.tax_rate, q.id])
        }
        .map_err(e2s)?;
        Ok(())
    }

    pub fn delete_quick_button(&self, id: i64) -> Res<()> {
        self.conn().execute("DELETE FROM quick_buttons WHERE id = ?", [id]).map_err(e2s)?;
        Ok(())
    }

    // ---------- scan sessions ----------
    pub fn sessions(&self) -> Res<Vec<ScanSession>> {
        self.all(&format!("{SESSION_SQL} ORDER BY s.created_at DESC, s.id DESC"), [], session)
    }

    pub fn session(&self, id: i64) -> Res<Option<ScanSession>> {
        self.one(&format!("{SESSION_SQL} WHERE s.id = ?"), [id], session)
    }

    pub fn session_product_ids(&self, id: i64) -> Res<Vec<i64>> {
        self.all("SELECT product_id FROM scan_session_products WHERE session_id = ? ORDER BY added_at ASC, id ASC", [id], |r| r.get(0))
    }

    pub fn create_session(&self, name: &str) -> Res<ScanSession> {
        self.conn().execute("INSERT INTO scan_sessions (name, status) VALUES (?, 'active')", [name]).map_err(e2s)?;
        self.session(self.conn().last_insert_rowid())?.ok_or_else(missing)
    }

    pub fn set_session_status(&self, id: i64, status: &str) -> Res<ScanSession> {
        self.conn().execute("UPDATE scan_sessions SET status = ? WHERE id = ?", params![status, id]).map_err(e2s)?;
        self.session(id)?.ok_or_else(missing)
    }

    pub fn session_add(&self, id: i64, products: &[i64]) -> Res<()> {
        self.transaction(|c| {
            for p in products {
                c.execute("INSERT OR IGNORE INTO scan_session_products (session_id, product_id) VALUES (?, ?)", [id, *p])
                    .map_err(e2s)?;
            }
            Ok(())
        })
    }

    pub fn session_remove(&self, id: i64, products: &[i64]) -> Res<()> {
        self.transaction(|c| {
            for p in products {
                c.execute("DELETE FROM scan_session_products WHERE session_id = ? AND product_id = ?", [id, *p]).map_err(e2s)?;
            }
            Ok(())
        })
    }

    pub fn delete_session(&self, id: i64) -> Res<()> {
        self.transaction(|c| {
            c.execute("DELETE FROM scan_session_products WHERE session_id = ?", [id]).map_err(e2s)?;
            c.execute("DELETE FROM scan_sessions WHERE id = ?", [id]).map_err(e2s)?;
            Ok(())
        })
    }
}
