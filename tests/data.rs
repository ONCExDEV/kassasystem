//! Tests of the data layer against a real database file.
use kassasystem::calc::{cents, totals, CartItem, PayMethod, PayStep, Payment};
use kassasystem::catalog::{Product, Supplier};
use kassasystem::db::{check_file, is_valid_license, Db};
use kassasystem::sales::{NewSale, ParkedCart, Sale};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

struct Temp(PathBuf);

impl Temp {
    fn new() -> Temp {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!("kassa-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn product(db: &Db, name: &str, price: f64, tax: f64, stock: f64) -> Product {
    db.save_product(&Product {
        name: name.into(),
        price,
        tax_rate: tax,
        barcode: Some(format!("code-{name}")),
        stock,
        track_stock: 1,
        active: 1,
        ..Default::default()
    })
    .unwrap()
}

fn line(p: &Product, qty: f64) -> CartItem {
    CartItem { product_id: Some(p.id), name: p.name.clone(), price: p.price, tax_rate: p.tax_rate, quantity: qty }
}

fn sell(db: &Db, items: &[CartItem], discount: i64, method: PayMethod, shift: Option<i64>) -> Sale {
    let t = totals(items, discount);
    let mut p = Payment::new(cents(t.total));
    p.select(method);
    p.entered = 100_000;
    assert_eq!(p.confirm(), PayStep::Done);
    db.create_sale(&NewSale {
        items,
        totals: t,
        payment: &p,
        user: Some("Ann"),
        shift_id: shift,
        customer_id: None,
        is_invoice: false,
    })
    .unwrap()
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

#[test]
fn sale_moves_stock_and_shows_in_reports() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    let a = product(&db, "a", 12.1, 21.0, 10.0);
    let b = product(&db, "b", 1.09, 9.0, 5.0);
    let s = sell(&db, &[line(&a, 2.0), line(&b, 1.0)], 0, PayMethod::Card, None);
    assert_eq!((cents(s.total), s.payment_method.as_str()), (2529, "pin"));
    assert_eq!(db.product(a.id).unwrap().unwrap().stock, 8.0);
    let r = db.report(&today(), &today(), None).unwrap();
    assert_eq!((r.count, cents(r.revenue)), (1, 2529));
    assert_eq!(r.vat.iter().map(|v| (v.0, cents(v.1), cents(v.2))).collect::<Vec<_>>(), [(21.0, 2420, 420), (9.0, 109, 9)]);
    assert_eq!(db.report(&today(), &today(), Some("Bob")).unwrap().count, 0);
    assert_eq!(db.report("2000-01-01", "2000-01-02", None).unwrap().count, 0);
}

#[test]
fn discount_counts_in_vat_report_and_refund() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    let a = product(&db, "a", 121.0, 21.0, 10.0);
    let s = sell(&db, &[line(&a, 1.0)], 6050, PayMethod::Card, None);
    assert_eq!((cents(s.total), cents(s.tax_total), cents(s.discount_total)), (6050, 1050, 6050));
    let vat = db.report(&today(), &today(), None).unwrap().vat;
    assert_eq!((cents(vat[0].1), cents(vat[0].2)), (6050, 1050));
    let back = db.refund(s.id, &[(0, 1.0)], PayMethod::Card, None, None).unwrap();
    assert_eq!((cents(back.total), back.refund_of_sale_id), (-6050, Some(s.id)));
    assert_eq!(db.product(a.id).unwrap().unwrap().stock, 10.0);
    let r = db.report(&today(), &today(), None).unwrap();
    assert_eq!((cents(r.revenue), cents(r.vat[0].2)), (0, 0));
}

#[test]
fn discounts_made_by_the_electron_app_are_spread_too() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    db.conn()
        .execute_batch(
            "INSERT INTO sales (subtotal, tax_total, total, payment_method, discount_total) VALUES (100, 21, 60.5, 'pin', 60.5);
             INSERT INTO sale_items (sale_id, name, price, tax_rate, quantity, total) VALUES (1, 'x', 60.5, 21, 2, 121);",
        )
        .unwrap();
    let vat = db.report(&today(), &today(), None).unwrap().vat;
    assert_eq!((cents(vat[0].1), cents(vat[0].2)), (6050, 1050));
    assert_eq!(cents(db.refund(1, &[(0, 1.0)], PayMethod::Card, None, None).unwrap().total), -3025);
}

#[test]
fn cannot_refund_more_than_was_sold() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    let a = product(&db, "a", 1.02, 21.0, 10.0);
    let s = sell(&db, &[line(&a, 3.0)], 0, PayMethod::Cash, None);
    assert_eq!(cents(s.total), 305);
    let r = db.refund(s.id, &[(0, 1.0)], PayMethod::Cash, None, None).unwrap();
    assert_eq!((cents(r.total), cents(r.amount_cash)), (-100, -100));
    assert_eq!(db.refundable(s.id).unwrap().1[0].max, 2.0);
    let r2 = db.refund(s.id, &[(0, 99.0)], PayMethod::Card, None, None).unwrap();
    assert_eq!(cents(r2.total), -204);
    assert!(db.refundable(s.id).is_err());
    assert!(db.refundable(r.id).is_err());
    assert!(db.refundable(999).is_err());
}

#[test]
fn shift_counts_cash_only() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    let a = product(&db, "a", 10.0, 21.0, 10.0);
    let shift = db.start_shift(50.0, Some("Ann")).unwrap();
    sell(&db, &[line(&a, 1.0)], 0, PayMethod::Cash, Some(shift.id));
    sell(&db, &[line(&a, 2.0)], 0, PayMethod::Card, Some(shift.id));
    let c = db.close_shift(shift.id, 59.5, Some("Ann")).unwrap();
    assert_eq!((c.expected_cash, c.difference), (60.0, -0.5));
    assert!(db.open_shift().unwrap().is_none());
}

#[test]
fn invoice_numbers_count_up() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    let items = [CartItem { product_id: None, name: "VAT 9%".into(), price: 5.0, tax_rate: 9.0, quantity: 1.0 }];
    let mut numbers = vec![];
    for _ in 0..2 {
        let mut p = Payment::new(500);
        p.select(PayMethod::Card);
        p.confirm();
        let s = db
            .create_sale(&NewSale {
                items: &items,
                totals: totals(&items, 0),
                payment: &p,
                user: None,
                shift_id: None,
                customer_id: None,
                is_invoice: true,
            })
            .unwrap();
        numbers.push(s.doc_number.unwrap());
    }
    assert!(numbers[0].ends_with("-0001") && numbers[1].ends_with("-0002"), "{numbers:?}");
}

#[test]
fn parked_receipts_use_the_electron_format() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    db.conn()
        .execute(
            "INSERT INTO parked_sales (label, cart_json) VALUES ('t', ?)",
            [r#"{"items":[{"product_id":null,"name":"BTW 9%","price":5,"tax_rate":9,"quantity":1}],"discountCents":100}"#],
        )
        .unwrap();
    let cart = db.parked_cart(1).unwrap().unwrap();
    assert_eq!((cart.items[0].price, cart.discount_cents), (5.0, 100));
    db.park(" ", &ParkedCart { items: cart.items, discount_cents: 5 }, None).unwrap();
    let list = db.parked().unwrap();
    assert_eq!((list.len(), list[0].label.clone()), (2, None));
}

#[test]
fn duplicate_barcode_is_refused() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    let a = product(&db, "a", 1.0, 21.0, 1.0);
    let e = db.save_product(&Product { id: 0, ..a }).unwrap_err();
    assert_eq!(e, "Another product already uses this barcode");
}

#[test]
fn deleting_cleans_up_links() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    db.save_category(0, "Drinks", "#fff").unwrap();
    db.save_supplier(&Supplier { name: "S".into(), ..Default::default() }).unwrap();
    let p = product(&db, "a", 1.0, 21.0, 1.0);
    db.save_product(&Product { category_id: Some(1), supplier_id: Some(1), ..p.clone() }).unwrap();
    let s = db.create_session("x").unwrap();
    db.session_add(s.id, &[p.id, p.id]).unwrap();
    assert_eq!(db.session(s.id).unwrap().unwrap().product_count, 1);
    db.delete_category(1).unwrap();
    db.delete_supplier(1).unwrap();
    let p2 = db.product(p.id).unwrap().unwrap();
    assert_eq!((p2.category_id, p2.supplier_id), (None, None));
    db.delete_product(p.id).unwrap();
    assert!(db.session_product_ids(s.id).unwrap().is_empty());
}

#[test]
fn only_allowed_people_scan_with_a_phone() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    let admin = db.create_admin("1234", 4).unwrap();
    let ann = db.save_user(0, "Ann", "1111", 4, true).unwrap();
    let (a, b) = (db.scan_token(admin.id).unwrap(), db.scan_token(ann).unwrap());
    assert!(a != b && db.scan_token(ann).unwrap() == b);
    assert!(db.is_scan_token(&a) && !db.is_scan_token(&b) && !db.is_scan_token(""));
    assert!(!db.is_scan_token(&db.sync_token().unwrap()));
    db.save_settings(&[(&format!("user_{ann}_phone_scan"), "1")]).unwrap();
    assert!(db.is_scan_token(&b));
    db.save_user(ann, "Ann", "", 4, false).unwrap(); // not active any more
    assert!(!db.is_scan_token(&b));
    db.save_user(ann, "Ann", "", 4, true).unwrap();
    db.new_sync_token().unwrap(); // disconnects every phone
    assert!(!db.is_scan_token(&a) && !db.is_scan_token(&b));
    assert!(db.may_phone_scan(&db.users().unwrap()[0]));
    db.delete_user(ann).unwrap();
    assert!(!db.settings().keys().any(|k| k.starts_with(&format!("user_{ann}_"))));
}

#[test]
fn staff_rules() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    assert!(db.create_admin("12a4", 4).is_err());
    let admin = db.create_admin("1234", 4).unwrap();
    assert!(db.create_admin("5555", 4).is_err());
    assert!(db.save_user(0, "Ann", "12345", 6, true).is_err());
    db.save_user(0, "Ann", "123456", 6, true).unwrap();
    let ann = db.users().unwrap().into_iter().find(|u| u.name == "Ann").unwrap();
    assert!(!ann.is_admin());
    assert!(db.login(ann.id, "1234").unwrap().is_none());
    assert!(db.login(ann.id, "123456").unwrap().is_some());
    assert!(db.check_admin_pin("123456").is_err());
    db.check_admin_pin("1234").unwrap();
    // The administrator can change the PIN but never lock themself out.
    db.save_user(admin.id, "Other", "654321", 6, false).unwrap();
    let a = db.login(admin.id, "654321").unwrap().unwrap();
    assert_eq!((a.name.as_str(), a.active, a.pincode_length), ("Beheerder", true, 6));
    assert!(db.delete_user(admin.id).is_err());
    db.save_user(ann.id, "Ann", "", 6, false).unwrap();
    assert!(db.login(ann.id, "123456").unwrap().is_none());
    db.delete_user(ann.id).unwrap();
}

#[test]
fn export_import_round_trip() {
    let (t1, t2) = (Temp::new(), Temp::new());
    let db1 = Db::open(&t1.0).unwrap();
    product(&db1, "Café", 2.5, 9.0, 3.0);
    db1.save_settings(&[("shop_name", "Shop 1")]).unwrap();
    let file = t2.0.join("export.db");
    db1.export_to(&file).unwrap();
    let mut db2 = Db::open(&t2.0.join("data")).unwrap();
    db2.save_settings(&[("language", "nl")]).unwrap();
    db2.replace_with(&file, "data_geimporteerd").unwrap();
    assert_eq!(db2.products().unwrap()[0].name, "Café");
    assert_eq!(db2.setting("shop_name").unwrap(), "Shop 1");
    assert_eq!(db2.setting("language").unwrap(), "nl");
    assert!(db1.export_to(&db1.file()).is_err());
}

#[test]
fn importing_a_wrong_file_changes_nothing() {
    let t = Temp::new();
    let mut db = Db::open(&t.0.join("data")).unwrap();
    product(&db, "a", 1.0, 21.0, 1.0);
    let junk = t.0.join("junk.db");
    std::fs::write(&junk, b"this is not a database at all").unwrap();
    assert!(db.replace_with(&junk, "x").is_err());
    let other = t.0.join("other.db");
    rusqlite::Connection::open(&other).unwrap().execute_batch("CREATE TABLE products (id)").unwrap();
    assert!(db.replace_with(&other, "x").is_err());
    assert!(db.replace_with(&t.0.join("missing.db"), "x").is_err());
    assert_eq!(db.products().unwrap().len(), 1);
}

#[test]
fn keeps_three_backups_and_restores() {
    let t = Temp::new();
    let mut db = Db::open(&t.0).unwrap();
    product(&db, "a", 1.0, 21.0, 1.0);
    for _ in 0..5 {
        db.backup().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(3));
    }
    let list = db.backups();
    assert_eq!(list.len(), 3);
    product(&db, "b", 1.0, 21.0, 1.0);
    db.replace_with(&list[0].path, "backup_hersteld").unwrap();
    assert_eq!(db.products().unwrap().len(), 1);
    db.wipe().unwrap();
    assert!(db.products().unwrap().is_empty() && db.backups().is_empty());
}

#[test]
fn retention_is_off_by_default() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    db.conn()
        .execute_batch(
            "INSERT INTO sales (created_at, subtotal, tax_total, total) VALUES (datetime('now','-40 days'), 1, 0, 1), (datetime('now','localtime'), 1, 0, 1);
             INSERT INTO sale_items (sale_id, name, price, quantity, total) VALUES (1,'x',1,1,1), (2,'x',1,1,1);
             INSERT INTO parked_sales (created_at, cart_json) VALUES (datetime('now','-3 days'), '{}');",
        )
        .unwrap();
    assert_eq!(db.cleanup().unwrap(), (0, 0));
    db.save_settings(&[("sales_retention_days", "30"), ("parked_sales_retention_days", "1")]).unwrap();
    assert_eq!(db.cleanup().unwrap(), (1, 1));
    assert_eq!(db.sales(None).unwrap().len(), 1);
    assert_eq!(db.sale_items(1).unwrap().len(), 0);
}

#[test]
fn csv_is_safe_for_excel() {
    let t = Temp::new();
    let db = Db::open(&t.0).unwrap();
    db.conn()
        .execute("INSERT INTO sales (subtotal, tax_total, total, user_name) VALUES (1.5, 0, -1.5, '=1+\"1')", [])
        .unwrap();
    let csv = db.report_csv(&today(), &today()).unwrap();
    assert!(csv.starts_with("\u{feff}Receipt;Date;"));
    assert!(csv.contains(r#""'=1+""1""#) && csv.contains(";1,50;0,00;0,00;-1,50;"), "{csv}");
}

#[test]
fn opens_a_very_old_database() {
    let t = Temp::new();
    rusqlite::Connection::open(t.0.join("kassa.db"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE sales (id INTEGER PRIMARY KEY, created_at TEXT, subtotal REAL, tax_total REAL, total REAL, payment_method TEXT, amount_received REAL, change_given REAL);
             INSERT INTO sales VALUES (1, '2025-01-01 10:00:00', 1, 0.21, 1.21, 'contant', 2, 0.79);
             CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, pincode TEXT, role TEXT, active INTEGER);
             INSERT INTO users VALUES (1, 'Beheerder', '12345', 'beheerder', 1);",
        )
        .unwrap();
    let db = Db::open(&t.0).unwrap();
    assert_eq!(db.sale(1).unwrap().unwrap().total, 1.21);
    assert_eq!(db.users().unwrap()[0].pincode_length, 5);
    check_file(&db.file()).unwrap();
}

#[test]
fn license_checksum() {
    let body = b"ABCDEFGHIJKL";
    let sum: u32 = body.iter().enumerate().map(|(i, b)| *b as u32 * (i as u32 + 1)).sum();
    let key = format!("ABCD-EFGH-IJKL-{sum:04X}");
    assert!(is_valid_license(&key) && is_valid_license(&key.to_lowercase()));
    assert!(!is_valid_license("") && !is_valid_license("ABCD-EFGH-IJKL-0000"));
}
