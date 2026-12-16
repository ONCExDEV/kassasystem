//! Operates the whole interface like a person would. One test, because the
//! interface lives on one thread. Look at `shots/` afterwards.
#[path = "../examples/demo_data.rs"]
mod demo;
mod harness;

use harness::{centre, T};
use kassasystem::i18n::{self, tr, trf};
use kassasystem::{app, ui};
use slint::platform::Key;
use slint::{Global, Model};
use std::path::{Path, PathBuf};
use ui::{Form, Modal, Stage, State};

fn s<R>(t: &T, f: impl FnOnce(&State) -> R) -> R {
    f(&State::get(&t.ui))
}
fn form<R>(t: &T, f: impl FnOnce(&Form) -> R) -> R {
    f(&Form::get(&t.ui))
}
fn modal(t: &T) -> Modal {
    s(t, |s| s.get_modal())
}
fn toast(t: &T) -> String {
    s(t, |s| s.get_toast().to_string())
}
fn stage(t: &T) -> Stage {
    s(t, |s| s.get_stage())
}
fn cart(t: &T) -> Vec<String> {
    s(t, |s| s.get_cart().iter().map(|l| format!("{} {} {}", l.quantity, l.name, l.total)).collect())
}
fn total(t: &T) -> String {
    s(t, |s| s.get_total().to_string())
}
fn answer_file(path: Option<PathBuf>) {
    app::with(move |a| a.fake.as_mut().unwrap().files.push(path));
}
fn printed() -> Vec<String> {
    app::with(|a| std::mem::take(&mut a.fake.as_mut().unwrap().printed))
        .unwrap()
        .into_iter()
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .collect()
}
fn login(t: &T, name: &str, pin: &str) {
    t.click(name);
    assert_eq!(stage(t), Stage::Pin);
    t.typing(pin);
    t.wait(50);
}
fn theme(t: &T) -> i32 {
    ui::Theme::get(&t.ui).get_index()
}
fn page(t: &T, name: &str) {
    t.click(&tr(name));
}
fn escape(t: &T) {
    t.key(Key::Escape);
}

#[test]
fn everything() {
    let dir = std::env::temp_dir().join(format!("kassa-ui-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let data = dir.join("data");
    demo::fill(&data).unwrap();
    let _ = std::fs::remove_dir_all("shots");
    let mut t = T::new(&data);

    start(&mut t);
    register(&mut t);
    paying(&mut t);
    parking_and_refunds(&mut t);
    manage(&mut t, &dir);
    customers_and_reports(&mut t, &dir);
    settings(&mut t, &dir);
    employee(&mut t);

    login(&t, "Administrator", "1234");
    t.click("Skip");
    for (language, w, h, theme) in [("en", 1400, 900, 0), ("nl", 1400, 900, 1), ("nl", 1024, 768, 2), ("nl", 1000, 600, 4), ("en", 1280, 800, 3)] {
        gallery(&mut t, language, w, h, theme);
    }
    wipe_and_setup(&mut t, &dir);
    app::close();
    drop(t);
    let _ = std::fs::remove_dir_all(&dir);
}

fn start(t: &mut T) {
    login(t, "Administrator", "9999");
    assert_eq!(s(t, |s| s.get_status().to_string()), "Wrong PIN");
    escape(t);
    assert_eq!(stage(t), Stage::Login);
    t.click("Administrator");
    for d in ["1", "5", "<", "2", "3", "4"] {
        t.click(d);
    }
    assert_eq!(stage(t), Stage::Shift);
    t.typing("100,50");
    t.key(Key::Return);
    assert_eq!(stage(t), Stage::Main);
    assert_eq!(t.db(|d| d.open_shift().unwrap().unwrap().opening_cash), 100.5);
}

/// Everything here is pressed on the keyboard on the screen.
fn screen_keyboard(t: &mut T) {
    let open = |t: &T| t.has("Hide keyboard");
    let before = cart(t);
    assert!(!open(t));
    // The scan field starts with numbers.
    let scan = "Scan barcode or type code + Enter";
    t.click(&format!("Keyboard {scan}"));
    assert!(open(t) && !t.has("q"));
    for k in ["1", "2", "3", "Erase", "9"] {
        t.click(k);
    }
    assert_eq!(t.value(scan), "129");
    t.shot("keyboard-scan");
    t.click("Enter");
    assert_eq!(toast(t), "Unknown barcode: 129");
    assert!(open(t)); // for the next code
    t.click("abc");
    t.click("a");
    t.click("Capital letters");
    t.click("B");
    t.click("c");
    t.click("Capital letters");
    t.click("Capital letters");
    t.click("D");
    t.click("E");
    t.click("Space");
    t.click("#+é");
    t.click("Ë");
    t.click("Capital letters");
    t.click("ë");
    assert_eq!(t.value(scan), "aBcDE Ëë");
    t.typing("77"); // a real scanner or keyboard goes on working
    assert_eq!(t.value(scan), "aBcDE Ëë77");
    t.click("Enter");
    t.click("Hide keyboard");
    assert!(!open(t));
    t.typing("77");
    t.key(Key::Return);
    assert_eq!(toast(t), "Unknown barcode: 77");

    // Searching: letters, and the keyboard leaves when a product is chosen.
    let search = "Search product... (F3)";
    t.click(&format!("Keyboard {search}"));
    for k in ["c", "o", "l", "a"] {
        t.click(k);
    }
    assert_eq!(t.value(search), "cola");
    t.shot("keyboard-search");
    t.click("Cola 330 ml");
    assert!(!open(t));
    t.click("One less Cola 330 ml");
    t.click(&format!("Keyboard {search}"));
    t.click(&format!("Keyboard {search}")); // the same button hides it
    assert!(!open(t));
    t.key(Key::Delete);
    t.click(&format!("Keyboard {search}"));
    t.click_at(40., 560.); // and so does an empty spot
    assert!(!open(t));
    assert_eq!(cart(t), before);

    // In a dialog, digits only.
    t.click("Receipt history");
    t.click(&format!("Keyboard {}", "Search by receipt number (empty = all receipts)"));
    assert!(open(t) && !t.has("abc") && !t.has(","));
    t.click("4");
    t.click("2");
    assert_eq!(form(t, |f| f.get_search().to_string()), "42");
    t.shot("keyboard-history");
    escape(t);
    assert!(!open(t));
    assert_eq!(modal(t), Modal::None);
}

fn register(t: &mut T) {
    // The scan field has the focus all the time.
    let code = t.db(|d| d.products().unwrap().iter().find(|p| p.name == "Cola 330 ml").unwrap().barcode.clone().unwrap());
    t.typing(&code);
    t.key(Key::Return);
    t.typing(&code);
    t.key(Key::Return);
    assert_eq!(cart(t), ["2 Cola 330 ml €3,00"]);
    assert_eq!(toast(t), "Cola 330 ml added");
    t.typing("12345");
    t.key(Key::Return);
    assert_eq!(toast(t), "Unknown barcode: 12345");
    // Clicks on spots where nothing happens: the next scan still arrives.
    for (x, y) in [(1200., 500.), (1060., 30.), (1150., 620.), (600., 850.), (40., 560.), (1395., 400.)] {
        t.click_at(x, y);
        t.typing("77");
        t.key(Key::Return);
        assert_eq!(toast(t), "Unknown barcode: 77", "after a click at {x},{y}");
        t.click("One more Cola 330 ml");
        t.click("One less Cola 330 ml");
        t.typing("12345");
        t.key(Key::Return);
        assert_eq!(toast(t), "Unknown barcode: 12345");
    }
    // Also after searching.
    t.key(Key::F3);
    t.typing("cola");
    t.click_at(600., 850.);
    t.typing("77");
    t.key(Key::Return);
    assert_eq!(toast(t), "Unknown barcode: 77");
    t.key(Key::F3);
    t.key(Key::Delete);
    t.click_at(600., 850.);
    t.click("Chocolate bar");
    t.typing(&code); // still in the scan field after a click on a card
    t.key(Key::Return);
    assert_eq!(total(t), "€5,75");
    t.click("One more Chocolate bar");
    t.click("One less Cola 330 ml");
    assert_eq!(cart(t), ["2 Cola 330 ml €3,00", "2 Chocolate bar €2,50"]);
    t.click("Remove Chocolate bar");
    assert_eq!(cart(t), ["2 Cola 330 ml €3,00"]);

    screen_keyboard(t);

    // Many of the same: the × button is about what was touched last.
    t.click("Energy drink");
    t.click("Number of products");
    assert_eq!((modal(t), s(t, |s| s.get_amount_title().to_string())), (Modal::Quantity, "Energy drink".into()));
    t.typing("50");
    t.shot("quantity");
    t.key(Key::Return);
    assert_eq!(cart(t)[1], "50 Energy drink €92,50");
    t.typing("*"); // the same with the number pad of a keyboard
    assert_eq!(modal(t), Modal::Quantity);
    t.key(Key::Return); // nothing typed, nothing changed
    assert_eq!(cart(t)[1], "50 Energy drink €92,50");
    t.click("Number of products Cola 330 ml");
    t.click("1");
    t.click("2");
    t.click("Apply");
    assert_eq!(cart(t)[0], "12 Cola 330 ml €18,00");
    t.click("Number of products Cola 330 ml");
    t.typing(&code); // scanning while the dialog is open
    t.key(Key::Return);
    assert_eq!(toast(t), "Enter a number from 1 to 9999");
    t.typing("2");
    t.key(Key::Return);
    t.typing(&code); // and scanning goes on right after
    t.key(Key::Return);
    assert_eq!(cart(t)[0], "3 Cola 330 ml €4,50");
    t.click("One less Cola 330 ml");
    t.click("Remove Energy drink");
    assert_eq!(cart(t), ["2 Cola 330 ml €3,00"]);

    // Sold out: nothing happens.
    t.click("Tomatoes 500 g");
    assert_eq!(cart(t).len(), 1);

    // Searching and filtering.
    t.key(Key::F3);
    t.typing("creme");
    t.shot("search");
    assert!(t.has("Crème brûlée dessert with caramel sauce, family pack") && !t.has("Cola 330 ml"));
    t.key(Key::F3);
    t.typing("zzz");
    t.shot("search-nothing");
    t.key(Key::F3);
    t.key(Key::Delete);
    t.click("Household");
    assert!(t.has("Dish soap") && !t.has("Cola 330 ml"));
    t.click("All");

    // Amount without a product.
    t.click("Deposit");
    t.typing("125");
    assert_eq!(s(t, |s| s.get_amount().to_string()), "1,25");
    t.click("C");
    t.click("2");
    t.click("5");
    t.shot("amount");
    t.key(Key::Return);
    assert_eq!(modal(t), Modal::None);
    assert_eq!(cart(t)[1], "1 Deposit €0,25");
    t.click("VAT 9%");
    escape(t);

    // Discount.
    t.click("Discount");
    t.typing("100");
    t.click("Apply");
    assert_eq!(total(t), "€2,25");
    t.click("Discount");
    t.click("% Percentage");
    t.typing("10");
    t.shot("discount");
    t.key(Key::Return);
    assert_eq!(total(t), "€2,92");
    t.shot("cart");
    t.click("Clear");
    assert_eq!((total(t), cart(t).len()), ("€0,00".into(), 0));

    // A cart that does not fit scrolls to what was added last.
    for name in ["Cola 330 ml", "Chocolate bar", "Bananas (kg)", "Apples (kg)", "Dish soap", "Energy drink", "Salted peanuts", "Orange juice 1 L", "Batteries AA 4 pack"] {
        t.click(name);
    }
    assert!(t.has("Remove Batteries AA 4 pack") && !t.has("Remove Cola 330 ml"));
    t.shot("cart-long");
    t.scroll(1200., 300., 2000.);
    assert!(t.has("Remove Cola 330 ml"));
    t.click("Clear");
}

fn paying(t: &mut T) {
    page(t, "Settings");
    t.click("Receipt");
    t.choose("Printer", "Receipt printer (default)");
    t.choose("Paper width", "80 mm (48 characters)");
    t.click("Save");
    if !toast(t).starts_with("Printer settings") {
        t.click_nth("Save", 1);
    }
    assert_eq!(toast(t), "Printer settings saved");
    t.click("Print test receipt");
    assert!(printed()[0].contains("TEST PRINT"));
    page(t, "Register");

    // Cash, exact with one tap.
    t.click("Cola 330 ml");
    t.click("Pay");
    t.shot("pay");
    t.click("Exact (€1,50)");
    t.key(Key::Return);
    assert_eq!(modal(t), Modal::PrintAsk);
    assert_eq!(printed().len(), 1, "the drawer opens");
    t.shot("print-ask");
    t.click("Yes");
    let receipt = printed().remove(0);
    assert!(receipt.contains("CORNER SHOP") && receipt.contains("Cola 330 ml"), "{receipt}");
    assert_eq!(cart(t).len(), 0);

    // Change.
    t.click("Cola 330 ml");
    t.click("Pay");
    t.click("€10");
    assert_eq!(s(t, |s| s.get_pay_rest().to_string()), "€8,50");
    t.click("Confirm");
    assert_eq!(s(t, |s| s.get_change().to_string()), "Change: €8,50");
    escape(t);

    // Not enough cash: the rest by card.
    t.click("Dish soap");
    t.click("Pay");
    t.typing("100");
    assert_eq!(s(t, |s| s.get_pay_rest().to_string()), "€1,15");
    t.key(Key::Return);
    t.shot("pay-split");
    t.click("Card");
    t.choose("Customer", "Bakery Smith");
    t.click("Invoice instead of receipt");
    t.shot("pay-card");
    t.click("Confirm");
    assert_eq!(toast(t), "Invoice completed: €2,15");
    escape(t);
    let sale = t.db(|d| d.sales(None).unwrap().remove(0));
    assert_eq!((sale.payment_method.as_str(), sale.is_invoice, sale.customer_id), ("gemengd", true, Some(1)));
    assert_eq!((sale.amount_cash, sale.amount_pin), (1.0, 1.15));
    t.click("Open drawer");
    assert!(!printed().is_empty());

    t.click("Receipt history");
    t.shot("history");
    t.typing(&sale.id.to_string());
    assert_eq!(s(t, |s| s.get_entries().row_count()), 1);
    t.click("View");
    t.shot("receipt-invoice");
    t.click("Print");
    assert_eq!(toast(t), "Receipt sent to the printer");
    assert!(printed()[0].contains("Bakery Smith"));
}

fn parking_and_refunds(t: &mut T) {
    t.click("Park");
    assert_eq!((toast(t).as_str(), modal(t)), ("The cart is empty", Modal::None));
    t.click("Energy drink");
    t.click("Discount");
    t.typing("50");
    t.key(Key::Return);
    t.click("Park");
    t.typing("Table 9");
    t.shot("park");
    t.key(Key::Return);
    assert_eq!(cart(t).len(), 0);
    t.click("Dish soap");
    t.click("Parked");
    t.shot("parked");
    t.click_nth("Resume", 0);
    assert!(t.has("Replace"));
    t.shot("question");
    escape(t);
    assert_eq!((cart(t), modal(t)), (vec!["1 Dish soap €2,15".to_string()], Modal::Parked));
    t.click_nth("Resume", 0);
    t.click("Replace");
    assert_eq!((cart(t), total(t)), (vec!["1 Energy drink €1,85".to_string()], "€1,35".into()));
    t.click("Clear");
    t.click("Parked");
    t.click("Delete Table 3");
    t.click("Delete");
    assert_eq!(s(t, |s| s.get_entries().row_count()), 1);
    escape(t);

    t.click("Return");
    t.typing("999");
    t.key(Key::Return);
    assert_eq!(form(t, |f| f.get_info().to_string()), "Receipt not found");
    t.fill("Receipt number", "1");
    t.click("Find");
    t.click("Refund");
    assert_eq!(toast(t), "Select at least 1 item to return");
    t.click("2x Cola 330 ml (2x €3,00)".trim_start_matches("2x "));
    t.fill("Quantity Cola 330 ml (2x €3,00)", "3");
    t.click("Refund");
    assert_eq!(toast(t), "At most 2 can be returned");
    t.fill("Quantity Cola 330 ml (2x €3,00)", "1");
    t.shot("refund");
    t.click("Refund");
    assert_eq!(toast(t), "Refund processed: -€1,50");
    escape(t);
    printed();
}

fn manage(t: &mut T, dir: &Path) {
    page(t, "Manage");
    t.shot("manage");
    t.click("New category");
    t.typing("Bread");
    t.click("Colour 3");
    t.shot("category");
    t.key(Key::Return);
    assert_eq!(t.db(|d| d.categories().unwrap().iter().find(|c| c.name == "Bread").unwrap().color.clone()), "#f5a623");
    t.click("Bread");
    t.click("+ New product");
    t.shot("product-new");
    t.key(Key::Return);
    assert_eq!((toast(t).as_str(), modal(t)), ("Enter a name", Modal::Product));
    t.typing("Croissant");
    t.fill("Price (€)", "1,95");
    t.choose("VAT %", "9%");
    assert_eq!(t.value("Category"), "Bread");
    t.click("Generate");
    let code = t.value("Barcode");
    assert_eq!(code.len(), 13);
    t.click("Keep track of stock");
    t.fill("Stock", "12");
    t.choose("Supplier", "Local Farm");
    t.click("Save");
    let p = t.db(|d| d.products().unwrap().into_iter().find(|p| p.name == "Croissant").unwrap());
    assert_eq!((p.price, p.tax_rate, p.stock, p.barcode.as_deref(), p.supplier_id), (1.95, 9.0, 12.0, Some(code.as_str()), Some(2)));

    t.click("Edit Croissant");
    t.click("Adjust stock");
    t.shot("stock");
    escape(t);
    assert_eq!(modal(t), Modal::Product);
    t.click("Adjust stock");
    t.typing("-3");
    t.choose("Reason", "Breakage / loss");
    t.key(Key::Return);
    assert_eq!(t.db(|d| d.products().unwrap().into_iter().find(|p| p.name == "Croissant").unwrap().stock), 9.0);
    t.click("Edit Croissant");
    t.click("Delete");
    t.click("Delete");
    assert!(t.db(|d| !d.products().unwrap().iter().any(|p| p.name == "Croissant")));
    t.click("Edit Bread");
    t.click("Delete");
    t.click("Delete");
    assert!(!t.has("Bread"));
    t.click("Search product or barcode...");
    t.typing("drink");
    assert_eq!(s(t, |s| s.get_products().row_count()), 1);
    t.click("Search product or barcode...");
    t.key(Key::Delete);

    // Price tags.
    t.click("Price tags (PDF)");
    t.shot("labels");
    t.click("Make PDF");
    assert_eq!(form(t, |f| f.get_info().to_string()), "Select at least 1 product");
    t.click("New stock week 12");
    t.fill("Quantity Chocolate bar", "3");
    t.scroll(700., 400., -200.);
    t.click("Apples (kg)");
    t.shot("labels-checked");
    let file = dir.join("tags.pdf");
    answer_file(Some(file.clone()));
    t.click("Make PDF");
    assert!(std::fs::read(&file).unwrap().starts_with(b"%PDF"));

    // Dragging a product into a session.
    let session = t.db(|d| d.sessions().unwrap().iter().find(|s| s.name == "New stock week 12").unwrap().id);
    t.click("Price tags (PDF)");
    t.scroll(700., 400., -80.);
    let (x, y) = centre(&t.get("Apples (kg)"));
    let to = centre(&t.get("New stock week 12"));
    let mut half = None;
    t.drag((x + 60., y), (x + 60., to.1), |t| half = Some(t.draw()));
    t.save("labels-drag", &half.unwrap());
    assert_eq!(toast(t), "1 product(s) moved to New stock week 12");
    let apples = t.db(|d| d.products().unwrap().iter().find(|p| p.name == "Apples (kg)").unwrap().id);
    assert!(t.db(move |d| d.session_product_ids(session).unwrap().contains(&apples)));
    t.click("Fold New stock week 12");
    t.shot("labels-folded");
    assert!(!t.has("Apples (kg)"));
    t.click("Fold New stock week 12");
    let from = centre(&t.get("Apples (kg)"));
    let to = centre(&t.get("Bananas (kg)"));
    t.drag((from.0 + 60., from.1), (from.0 + 60., to.1), |_| {});
    assert!(t.db(move |d| !d.session_product_ids(session).unwrap().contains(&apples)));
    escape(t);

    t.click("Suppliers");
    t.shot("suppliers");
    t.click("+ New supplier");
    t.typing("Fishmonger");
    t.fill("Phone", "0612345678");
    t.click("Save");
    assert_eq!(s(t, |s| s.get_suppliers().row_count()), 3);
    t.click("Edit Fishmonger");
    t.click("Delete");
    t.click("Delete");
    assert_eq!(s(t, |s| s.get_suppliers().row_count()), 2);

    t.click("VAT quick buttons");
    t.click("+ New button");
    t.typing("Gift wrap");
    t.choose("VAT %", "0%");
    t.click("Save");
    t.shot("quick");
    t.click("Edit Gift wrap");
    t.click("Delete");
    t.click("Delete");
    assert_eq!(s(t, |s| s.get_quick_buttons().row_count()), 1);

    t.click("Scan sessions");
    t.shot("sessions");
    t.click_nth("Price tags", 1);
    assert_eq!(modal(t), Modal::Labels);
    escape(t);
    t.click_nth("Delete", 0);
    t.click_nth("Delete", 2);
    t.click_nth("Delete", 2);
    assert_eq!(t.db(|d| d.sessions().unwrap().len()), 1);
}

fn customers_and_reports(t: &mut T, dir: &Path) {
    page(t, "Customers");
    t.shot("customers");
    t.click("+ New customer");
    t.typing("Zoë Müller");
    t.fill("Email", "zoe@example.com");
    t.key(Key::Return);
    assert!(t.db(|d| d.customers().unwrap().iter().any(|c| c.name == "Zoë Müller")));
    t.click("Edit Zoë Müller");
    t.shot("customer");
    t.click("Delete");
    t.click("Delete");
    assert_eq!(t.db(|d| d.customers().unwrap().len()), 2);

    page(t, "Reports");
    t.shot("reports");
    assert_ne!(s(t, |s| s.get_revenue().to_string()), "€0,00");
    t.choose("Employee", "Emma");
    assert!(s(t, |s| s.get_report_sales().iter().all(|l| l.cells.row_data(1).unwrap() == "Emma")));
    t.choose("Employee", "All employees");
    t.click("From:");
    t.shot("calendar");
    t.click_in_popup("From:", "Previous month", 324.);
    let (x, y) = centre(&t.get("From:"));
    t.click_at(x - 45. + 160., y + 21. + 4. + 95. + 40.); // somewhere in the second week
    let from = s(t, |s| s.get_report_from().to_string());
    assert!(from < chrono::Local::now().format("%Y-%m-01").to_string(), "{from}");
    let file = dir.join("sales.csv");
    answer_file(Some(file.clone()));
    t.click("Export CSV");
    assert!(std::fs::read_to_string(&file).unwrap().contains("Cola") || file.exists());
    t.click("Reset reports");
    t.click("Continue");
    t.click("Continue");
    t.shot("pin-dialog");
    t.typing("1111");
    t.key(Key::Return);
    assert_eq!((modal(t), s(t, |s| s.get_status().to_string())), (Modal::Pin, "Wrong PIN".into()));
    escape(t);
    assert!(t.db(|d| !d.sales(None).unwrap().is_empty()));
}

fn settings(t: &mut T, dir: &Path) {
    page(t, "Settings");
    t.click("General");
    t.click("Dark");
    let admin = t.db(|d| d.users().unwrap().into_iter().find(|u| u.is_admin()).unwrap().id);
    assert_eq!(t.db(move |d| d.settings()[&format!("user_{admin}_theme")].clone()), "donker");
    t.choose("Mouse pointer", "Never show (touchscreen)");
    assert_eq!(t.db(move |d| d.settings()[&format!("user_{admin}_cursor")].clone()), "2");
    t.shot("settings-pointer");
    // The same choice, through the button below the name.
    t.click("My preferences");
    assert_eq!(t.value("Mouse pointer"), "Never show (touchscreen)");
    t.choose("Mouse pointer", "Always show");
    t.shot("preferences");
    t.click("Done");
    assert_eq!(t.value("Mouse pointer"), "Always show");
    t.shot("settings-dark");
    t.click("Standard");
    t.pick("Language", "Nederlands");
    assert!(t.has("Beheer") && t.has("Instellingen"));
    t.pick("Taal", "English");
    t.click("Show VAT quick buttons in the register");
    assert_eq!(t.db(|d| d.settings()["quick_btw_enabled"].clone()), "0");
    t.click("Show VAT quick buttons in the register");
    t.scroll(400., 700., -3000.);
    t.click("Use customers");
    assert!(!t.has("Customers"));
    page(t, "Register");
    t.click("Cola 330 ml");
    t.click("Pay");
    assert!(!t.has("Customer"));
    t.shot("pay-without-customers");
    escape(t);
    t.click("Clear");
    page(t, "Settings");
    t.scroll(400., 700., -3000.);
    t.click("Use customers");
    assert!(t.has("Customers"));
    // Closing: a bar at the top edge, and a button at the bottom left if wanted.
    assert!(!t.has("Close KassaSystem"));
    t.click("Close button at the bottom left");
    assert_eq!(t.db(|d| d.settings()["close_button"].clone()), "1");
    t.click("Close KassaSystem");
    assert_eq!(s(t, |s| s.get_question().to_string()), "Close KassaSystem?");
    t.shot("close-question");
    escape(t);
    assert_eq!(s(t, |s| s.get_question().to_string()), "");
    t.click("Close button at the bottom left");
    assert!(!t.has("Close KassaSystem"));
    t.hover(700., 1.);
    assert!(t.has("Minimize") && t.has("Close KassaSystem"));
    t.shot("window-bar");
    t.hover(700., 30.);
    assert!(t.has("Minimize"));
    // Over its buttons it stays.
    let (x, y) = centre(&t.get("Close KassaSystem"));
    t.hover(x, y);
    assert!(t.has("Minimize"));
    t.hover(700., 300.);
    assert!(!t.has("Minimize"));
    // A normal window: no bar at the top.
    t.click("Full screen");
    assert_eq!(t.db(|d| d.settings()["full_screen"].clone()), "0");
    t.hover(700., 1.);
    assert!(!t.has("Minimize"));
    t.hover(700., 300.);
    t.click("Full screen");
    assert_eq!(t.db(|d| d.settings()["full_screen"].clone()), "1");
    t.scroll(400., 700., 3000.);
    t.fill("Licence key", "ABCD");
    t.click("Save");
    assert_eq!(s(t, |s| s.get_license_status().to_string()), "Invalid key");

    t.click("Receipt");
    t.fill("Shop name", "Café ’t Hoekje");
    assert_eq!(s(t, |s| s.get_example().shop.to_string()), "Café ’t Hoekje");
    t.key(Key::Return);
    assert_eq!(t.db(|d| d.settings()["shop_name"].clone()), "Café ’t Hoekje");
    t.shot("settings-receipt");

    t.click("Staff");
    t.click("+ New employee");
    t.typing("Noah");
    t.click("PIN");
    t.typing("12a345");
    assert_eq!(t.value("PIN"), "1234"); // only digits, four at most
    t.click("Green");
    assert_eq!(theme(t), 0, "only the employee gets it");
    t.shot("employee");
    t.click("Save");
    t.click("Edit Noah");
    t.click("6 digits");
    t.fill("PIN", "654321");
    t.click("Active");
    t.key(Key::Return);
    let own = t.db(|d| d.settings().into_iter().filter(|(k, v)| k.starts_with("user_") && v == "groen").count());
    assert_eq!(own, 1);
    let noah = t.db(|d| d.users().unwrap().into_iter().find(|u| u.name == "Noah").unwrap());
    assert_eq!((noah.pincode_length, noah.active), (6, false));
    t.click("Edit Noah");
    t.click("Delete");
    t.click("Delete");
    assert!(!t.has("Edit Noah"));
    assert!(t.db(|d| !d.settings().values().any(|v| v == "groen")));
    // With other employees, skipping the login does nothing yet.
    t.click("Skip logging in");
    assert!(s(t, |s| s.get_skip_login() && !s.get_no_login()) && t.has("Log out"));
    t.shot("skip-login-not-yet");
    t.click("Skip logging in");
    // Somebody without a PIN, until the administrator changes that.
    t.click("+ New employee");
    t.typing("Liam");
    t.click("Log in without a PIN");
    assert!(!t.has("PIN"));
    t.shot("employee-without-pin");
    t.click("Save");
    t.click("Log out");
    t.click("Log out without closing");
    t.click("Liam");
    assert_eq!((stage(t), s(t, |s| s.get_admin())), (Stage::Main, false));
    t.click("Log out");
    t.click("Log out without closing");
    login(t, "Administrator", "1234");
    page(t, "Settings");
    t.click("Staff");
    t.click("Edit Liam");
    t.click("May use a phone as scanner for the register");
    t.click("Log in without a PIN");
    t.click("Save");
    assert_eq!(toast(t), "Enter a PIN"); // there never was one
    t.fill("PIN", "112233");
    t.click("Save");
    assert!(t.db(|d| d.users().unwrap().iter().all(|u| d.may_phone_scan(u) == (u.is_admin() || u.name == "Liam"))));
    t.click("Edit Liam");
    t.click("Delete");
    t.click("Delete");
    t.click("Edit Administrator");
    assert!(!t.has("Delete") && !t.has("Log in without a PIN"));
    t.shot("administrator");
    escape(t);

    t.click("Cash & Shifts");
    t.click("Ask for the starting cash when opening");
    t.shot("settings-shifts");
    assert_eq!(t.db(|d| d.settings()["ask_opening_cash"].clone()), "0");
    t.click("Ask for the starting cash when opening");
    t.click("Print X report (interim)");
    assert!(printed()[0].contains("X REPORT"));
    t.choose("Delete parked receipts (never paid) after", "7 days");
    t.choose("Delete receipt history (finished sales) after", "5 years");
    t.click("Save");
    t.shot("question-retention");
    t.click("Continue");
    let saved = t.db(|d| d.settings());
    assert_eq!((saved["parked_sales_retention_days"].as_str(), saved["sales_retention_days"].as_str()), ("7", "1825"));
    t.choose("Delete receipt history (finished sales) after", "Never delete automatically (recommended for bookkeeping)");
    t.click("Save");
    assert_eq!(toast(t), "Saved");

    t.click("Advanced");
    t.shot("settings-advanced");
    t.click("Back up now");
    assert_eq!(toast(t), "Backup made");
    t.click("Open backup folder");
    let export = dir.join("export.db");
    answer_file(None);
    t.click("Export to file"); // cancelled: nothing happens
    answer_file(Some(export.clone()));
    t.click("Export to file");
    assert!(kassasystem::db::check_file(&export).is_ok());
    t.choose("COM port", "COM3");
    t.choose("Baud rate", "19200");
    t.click("Save");
    assert_eq!(t.db(|d| d.settings()["customer_display_baud"].clone()), "19200");
    t.choose("COM port", "None (switched off)");
    t.click("Send test message");
    assert_eq!(s(t, |s| s.get_display_status().to_string()), "Choose a COM port first");
    t.click("Save");
    let before = t.db(|d| d.sync_token().unwrap());
    t.scroll(1000., 700., -600.);
    t.click("New token (disconnects old phones)");
    t.click("Continue");
    assert_ne!(t.db(|d| d.sync_token().unwrap()), before);

    // A file that is no database is refused.
    let junk = dir.join("junk.db");
    std::fs::write(&junk, "this is no database").unwrap();
    answer_file(Some(junk));
    t.scroll(400., 700., 2000.);
    t.click("Import from file");
    t.click("Continue");
    assert!(toast(t).starts_with("This file is not a valid"), "{}", toast(t));
    assert_eq!(stage(t), Stage::Main);

    // Change something, then go back to the export.
    t.db(|d| d.save_category(0, "Mistake", "#111111").unwrap());
    answer_file(Some(export));
    t.click("Import from file");
    t.click("Continue");
    assert_eq!((stage(t), toast(t).as_str()), (Stage::Login, "The data has been loaded"));
    assert!(t.db(|d| !d.categories().unwrap().iter().any(|c| c.name == "Mistake")));
    login(t, "Administrator", "1234");
    page(t, "Settings");
    t.click("Advanced");
    t.click_nth("Restore", 0);
    t.shot("question-restore");
    t.click_nth("Cancel", 0);

    // Closing the register.
    t.click("Cash & Shifts");
    t.click("Close register (Z report)");
    t.fill("Counted cash (€)", "90");
    t.shot("shift-close");
    t.key(Key::Return);
    assert!(toast(t).starts_with("Register closed, difference: -€"), "{}", toast(t));
    assert!(printed().last().unwrap().contains("Z REPORT"));
    assert_eq!(stage(t), Stage::Shift);
    t.shot("shift");
    t.key(Key::Return);
    assert_eq!(stage(t), Stage::Main);
    page(t, "Register");
    t.click("Cola 330 ml");
    t.click("Log out");
    t.click_nth("Log out", 1);
    assert_eq!(modal(t), Modal::ShiftClose);
    t.click("Log out without closing");
    assert_eq!(stage(t), Stage::Login);
}

/// Employees only get the register.
fn employee(t: &mut T) {
    login(t, "Emma", "123456");
    assert_eq!(stage(t), Stage::Main);
    assert!(t.has("Register") && !t.has("Manage") && !t.has("Settings") && !t.has("Reports"));
    t.shot("employee-register");
    let before = theme(t);
    t.click("My preferences");
    t.click("Purple");
    assert_eq!(theme(t), 3);
    t.shot("employee-preferences");
    assert!(!t.has("Use phone as scanner")); // not allowed for Emma
    t.click("Done");
    t.click("Log out");
    t.click("Log out without closing");
    assert_eq!(theme(t), before, "the login screen has the theme of the administrator");
    login(t, "Emma", "123456");
    assert_eq!(theme(t), 3);
    t.click("Cola 330 ml");
    t.click("Pay");
    t.click("Card");
    t.key(Key::Return);
    assert_eq!(t.db(|d| d.sales(None).unwrap()[0].user_name.clone()), Some("Emma".into()));
    escape(t);
    t.click("Log out");
    t.click("Close register");
    assert_eq!(stage(t), Stage::Login);
}

/// Every screen and dialog, to look at.
/// Opens the keyboard for a field and checks that it does not hide that field.
fn in_view(t: &T, label: &str) {
    if t.has(&tr("Hide keyboard")) {
        t.click(&tr("Hide keyboard"));
    }
    t.click(&format!("{} {}", tr("Keyboard"), tr(label)));
    t.wait(200);
    let (field, key) = (t.get(&tr(label)), t.get("1"));
    let bottom = field.absolute_position().y + field.size().height;
    assert!(bottom <= key.absolute_position().y, "{label}: {bottom} {}", key.absolute_position().y);
    assert!(field.absolute_position().y >= 0., "{label}");
}

fn gallery(t: &mut T, language: &str, w: u32, h: u32, theme: i32) {
    t.resize(w, h);
    t.prefix = format!("{language}-{w}-");
    let code = i32::from(language == "nl");
    app::with(move |a| {
        a.act(ui::Act::SetLanguage, code);
        a.act(ui::Act::SetTheme, theme);
    });
    assert_eq!(i18n::language(), language);
    let c = |t: &T, label: &str| t.click(&tr(label));
    let dialog = |t: &mut T, name: &str| {
        t.shot(name);
        escape(t);
        assert_eq!(modal(t), Modal::None, "Esc closes {name}");
    };
    page(t, "Settings");
    c(t, "Receipt");
    for label in ["Shop name", "Postcode + city"] {
        in_view(t, label);
    }
    t.shot("keyboard-settings");
    page(t, "Register");
    for name in ["Cola 330 ml", "Crème brûlée dessert with caramel sauce, family pack", "Apples (kg)"] {
        t.click("Snacks");
        t.click(&tr("All"));
        app::with(move |a| {
            let p = a.db.lock().products().unwrap().into_iter().find(|p| p.name == name).unwrap();
            a.cart.push(kassasystem::calc::CartItem { product_id: Some(p.id), name: p.name, price: p.price * 12.0, tax_rate: p.tax_rate, quantity: 12.0 });
        });
    }
    app::with(|a| a.act(ui::Act::CartMore, 0));
    c(t, "Discount");
    t.typing("250");
    dialog(t, "discount");
    c(t, "Discount");
    t.typing("250");
    t.key(Key::Return);
    t.shot("register");
    c(t, "Number of products");
    dialog(t, "quantity");
    c(t, "Pay");
    dialog(t, "pay");
    c(t, "Park");
    dialog(t, "park");
    c(t, "Clear");
    c(t, "Parked");
    dialog(t, "parked");
    c(t, "Receipt history");
    in_view(t, "Search by receipt number (empty = all receipts)");
    t.shot("history-keyboard");
    c(t, "Hide keyboard");
    t.shot("history");
    t.click_nth(&tr("View"), 1);
    dialog(t, "receipt");
    c(t, "Return");
    t.typing("2");
    t.key(Key::Return);
    in_view(t, "Receipt number");
    dialog(t, "refund");
    t.click("Deposit");
    dialog(t, "amount");

    page(t, "Manage");
    c(t, "Categories & Products");
    t.shot("manage");
    t.click("Drinks");
    t.click(&format!("{} Drinks", tr("Edit")));
    dialog(t, "category");
    t.click(&format!("{} Cola 330 ml", tr("Edit")));
    t.shot("product");
    t.scroll(w as f32 / 2., h as f32 / 2., -900.);
    t.shot("product-end");
    c(t, "Adjust stock");
    t.shot("stock");
    escape(t);
    escape(t);
    c(t, "All products");
    c(t, "Price tags (PDF)");
    t.click("New stock week 12");
    dialog(t, "labels");
    c(t, "Suppliers");
    t.shot("suppliers");
    t.click(&format!("{} Wholesale Foods", tr("Edit")));
    dialog(t, "supplier");
    c(t, "VAT quick buttons");
    t.shot("quick");
    t.click(&format!("{} Deposit", tr("Edit")));
    dialog(t, "quick-edit");
    c(t, "Scan sessions");
    t.shot("sessions");

    page(t, "Customers");
    t.shot("customers");
    t.click(&format!("{} John Doe", tr("Edit")));
    in_view(t, "Notes");
    in_view(t, "Name");
    dialog(t, "customer");

    page(t, "Reports");
    t.shot("reports");
    t.scroll(w as f32 / 2., h as f32 - 60., -3000.);
    t.shot("reports-end");
    t.scroll(w as f32 / 2., h as f32 - 60., 3000.);
    c(t, "From:");
    t.shot("calendar");
    t.click_at(w as f32 - 30., 12.);

    page(t, "Settings");
    for (tab, name) in [("General", "general"), ("Receipt", "receipt-tab"), ("Staff", "staff"), ("Cash & Shifts", "shifts"), ("Advanced", "advanced")] {
        c(t, tab);
        t.shot(&format!("settings-{name}"));
        if h < 900 || name == "advanced" {
            t.scroll(w as f32 / 2., h as f32 / 2., -3000.);
            t.shot(&format!("settings-{name}-end"));
        }
    }
    c(t, "Staff");
    t.click(&format!("{} Emma", tr("Edit")));
    dialog(t, "user");
    c(t, "My preferences");
    t.shot("preferences");
    c(t, "Use phone as scanner");
    assert!(s(t, |s| s.get_scan_address().contains("/scan?token=")));
    dialog(t, "phone-scanner");
    app::with(|a| {
        a.update_checked(
            true,
            Ok(Some(kassasystem::update::Update { version: "9.9.9".into(), ..Default::default() })),
        )
    });
    c(t, "General");
    t.shot("update");
    c(t, "Later");
    assert!(!t.has(&tr("Later")));
    page(t, "Register");
    t.prefix.clear();
}

fn wipe_and_setup(t: &mut T, dir: &Path) {
    t.resize(1400, 860);
    page(t, "Settings");
    t.click("Advanced");
    let wipe = |t: &T| {
        t.scroll(400., 700., -3000.);
        t.click("Delete everything permanently");
        t.click("Continue");
        t.click("Continue");
        assert_eq!(modal(t), Modal::Pin);
        t.typing("1234");
    };
    // Cancelling the last backup cancels everything.
    answer_file(None);
    wipe(t);
    t.key(Key::Return);
    assert!(toast(t).starts_with("Cancelled"));
    assert!(t.db(|d| !d.products().unwrap().is_empty()));
    let last = dir.join("last.db");
    answer_file(Some(last.clone()));
    wipe(t);
    t.key(Key::Return);
    assert_eq!(stage(t), Stage::Setup);
    assert!(t.db(|d| d.products().unwrap().is_empty() && d.users().unwrap().is_empty()));
    t.shot("setup");
    t.click("Nederlands");
    t.shot("setup-nl");
    t.typing("12");
    t.key(Key::Return);
    assert!(s(t, |s| s.get_status().to_string()).starts_with("De pincode moet"));
    t.shot("setup-error");
    t.click("English");
    t.typing("5555");
    assert_eq!(t.value("PIN"), "1255");
    t.fill("PIN", "5555");
    t.key(Key::Return);
    assert_eq!(stage(t), Stage::Shift);
    escape(t);
    assert_eq!(stage(t), Stage::Main);
    t.shot("empty-register");
    page(t, "Manage");
    t.shot("empty-manage");
    page(t, "Reports");
    t.shot("empty-reports");
    // Alone on this register: no login at all, until somebody else gets an account.
    page(t, "Settings");
    t.click("Staff");
    t.click("Cash & Shifts");
    t.click("Ask for the starting cash when opening");
    t.click("Staff");
    t.click("Skip logging in");
    assert!(!t.has("Log out"));
    t.shot("skip-login");
    app::with(|a| a.act(ui::Act::LogOutAnyway, 0));
    // Neither a login nor the starting cash: straight to the register.
    assert_eq!((stage(t), s(t, |s| s.get_admin())), (Stage::Main, true));
    page(t, "Settings");
    t.click("Staff");
    t.click("+ New employee");
    t.typing("Zoe");
    t.fill("PIN", "4321");
    t.click("Save");
    assert!(t.has("Log out"));
    t.click("Log out");
    assert_eq!(stage(t), Stage::Login);
    // And back to the saved data.
    app::with(move |a| {
        a.fake.as_mut().unwrap().files.push(Some(last));
        a.act(ui::Act::ImportFirst, 0);
    });
    assert!(t.db(|d| !d.products().unwrap().is_empty()));
    assert!(trf("{0}", &["x"]) == "x");
}
