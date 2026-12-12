//! Fills a folder with demo data: `cargo run --example demo_data -- <folder>`.
//! The administrator PIN is 1234, employee Emma has 123456.
use kassasystem::calc::{cents, generate_ean13, totals, CartItem, PayMethod, Payment};
use kassasystem::catalog::{Customer, Product, QuickButton, Supplier};
use kassasystem::db::Db;
use kassasystem::sales::{NewSale, ParkedCart};

#[allow(dead_code)] // the interface test only uses `fill`
fn main() -> Result<(), String> {
    fill(std::env::args().nth(1).ok_or("give a folder")?.as_ref())
}

pub fn fill(dir: &std::path::Path) -> Result<(), String> {
    let db = Db::open(dir)?;
    if !db.products()?.is_empty() {
        return Err("this folder already has data".into());
    }
    db.create_admin("1234", 4)?;
    db.save_user(0, "Emma", "123456", 6, true)?;
    db.save_user(0, "Christopher-Alexander van der Berg", "2222", 4, true)?;
    db.save_settings(&[("shop_name", "Corner Shop"), ("shop_address", "Main Street 1"), ("shop_city", "1234 AB Amsterdam")])?;
    for (name, color) in [("Drinks", "#2f6fed"), ("Snacks", "#f5a623"), ("Fruit & vegetables", "#1a9e6e"), ("Household", "#8e5cf6")] {
        db.save_category(0, name, color)?;
    }
    db.save_supplier(&Supplier {
        name: "Wholesale Foods".into(),
        contact: Some("J. Baker".into()),
        phone: Some("020 123 4567".into()),
        email: Some("orders@example.com".into()),
        ..Default::default()
    })?;
    db.save_supplier(&Supplier { name: "Local Farm".into(), ..Default::default() })?;
    for (name, address) in [("Bakery Smith", "Church Street 12, Amsterdam"), ("John Doe", "")] {
        db.save_customer(&Customer {
            name: name.into(),
            email: Some("info@example.com".into()),
            phone: Some("06 1234 5678".into()),
            address: Some(address.into()),
            ..Default::default()
        })?;
    }
    db.save_quick_button(&QuickButton { label: "Deposit".into(), tax_rate: 0.0, ..Default::default() })?;
    let list = [
        ("Cola 330 ml", 1, 1.50, 48.0), ("Orange juice 1 L", 1, 2.75, 20.0), ("Mineral water 500 ml", 1, 0.95, 3.0),
        ("Coffee to go", 1, 2.20, 0.0), ("Energy drink", 1, 1.85, 30.0), ("Chocolate bar", 2, 1.25, 60.0),
        ("Crisps paprika 200 g", 2, 1.99, 25.0), ("Crème brûlée dessert with caramel sauce, family pack", 2, 4.95, 6.0),
        ("Salted peanuts", 2, 1.49, 40.0), ("Bananas (kg)", 3, 1.69, 12.0), ("Apples (kg)", 3, 2.49, 15.0),
        ("Tomatoes 500 g", 3, 1.89, 0.0), ("Dish soap", 4, 2.15, 10.0), ("Toilet paper 8 rolls", 4, 4.49, 9.0),
        ("Batteries AA 4 pack", 4, 5.99, 14.0),
    ];
    let mut products = vec![];
    for (i, (name, cat, price, stock)) in list.into_iter().enumerate() {
        let i = i as u8;
        products.push(db.save_product(&Product {
            name: name.into(),
            category_id: Some(cat),
            price,
            tax_rate: if cat == 4 { 21.0 } else { 9.0 },
            barcode: (i != 9).then(|| generate_ean13([i / 10, i % 10, 7, 1, 3, 9, 2, 5, 8, 4])),
            stock,
            track_stock: (name != "Coffee to go") as i64,
            active: 1,
            supplier_id: Some(1),
            low_stock_threshold: Some(5.0),
            ..Default::default()
        })?);
    }
    let line = |i: usize, q: f64| {
        let p = &products[i];
        CartItem { product_id: Some(p.id), name: p.name.clone(), price: p.price, tax_rate: p.tax_rate, quantity: q }
    };
    let sell = |items: &[CartItem], discount, method, entered, invoice: bool, user: &str| -> Result<i64, String> {
        let t = totals(items, discount);
        let mut pay = Payment::new(cents(t.total));
        pay.select(method);
        pay.entered = entered;
        pay.confirm();
        if pay.final_total() < cents(t.total) - 2 {
            pay.confirm();
        }
        Ok(db
            .create_sale(&NewSale {
                items,
                totals: t,
                payment: &pay,
                user: Some(user),
                shift_id: None,
                customer_id: invoice.then_some(1),
                is_invoice: invoice,
            })?
            .id)
    };
    sell(&[line(0, 2.0), line(5, 1.0)], 0, PayMethod::Cash, 1000, false, "Beheerder")?;
    sell(&[line(13, 1.0), line(12, 2.0), line(7, 1.0)], 100, PayMethod::Card, 0, true, "Emma")?;
    let split = sell(&[line(14, 3.0), line(9, 2.0)], 0, PayMethod::Cash, 1000, false, "Emma")?;
    db.refund(split, &[(0, 1.0)], PayMethod::Cash, Some("Emma"), None)?;
    db.park("Table 3", &ParkedCart { items: vec![line(1, 2.0), line(6, 1.0)], discount_cents: 50 }, Some("Emma"))?;
    db.park("", &ParkedCart { items: vec![line(0, 1.0)], discount_cents: 0 }, None)?;
    let s = db.create_session("New stock week 12")?;
    db.session_add(s.id, &[products[0].id, products[5].id, products[7].id])?;
    let s = db.create_session("Old tags")?;
    db.set_session_status(s.id, "stopped")?;
    Ok(())
}
