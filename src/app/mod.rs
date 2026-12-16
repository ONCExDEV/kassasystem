//! Connects the interface (`ui/`) to the data. Runs on the interface thread;
//! slow work (printing, network, file dialogs) runs on other threads that
//! report back through `on_ui`.
mod manage;
mod register;
mod settings;
mod start;

use crate::calc::{CartItem, PayMethod, Payment};
use crate::catalog::{Category, Customer, Product, QuickButton, Supplier};
use crate::db::{Res, SharedDb};
use crate::devices::Display;
use crate::i18n::{self, tr};
use crate::sales::{Sale, SaleItem, Shift, User};
use crate::server::Hub;
use crate::ui::{self, Act, Form, Line, Logic, Modal, Stage, State};
use crate::update::Update;
use slint::{Color, ComponentHandle, Global, Model, ModelRc, SharedString, Timer, TimerMode, VecModel, Weak};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

pub const THEMES: [&str; 5] = ["standaard", "donker", "groen", "paars", "zonsondergang"];

type Task = Box<dyn FnOnce(&mut App) -> Res<()>>;
type PinTask = Box<dyn Fn(&mut App, &str) -> Res<()>>;
type FileTask = Box<dyn FnOnce(&mut App, Option<PathBuf>) -> Res<()>>;

/// Replaces hardware and file dialogs in the automated tests.
#[derive(Default)]
pub struct Fake {
    pub files: Vec<Option<PathBuf>>,
    pub printed: Vec<Vec<u8>>,
}

pub struct FileDialog {
    pub title: String,
    pub name: String,
    pub kind: (String, &'static str),
    pub save: bool,
}

#[derive(Default)]
struct Labels {
    /// (session or 0, product) -> number of tags
    checked: HashMap<(i64, i64), String>,
    folded: HashSet<i64>,
    /// kind, session, product; parallel to the lines on screen
    lines: Vec<(i32, i64, i64)>,
}

pub struct App {
    ui: Weak<ui::App>,
    pub db: SharedDb,
    hub: Hub,
    display: Display,
    port: Option<u16>,
    pub fake: Option<Fake>,

    settings: HashMap<String, String>,
    categories: Vec<Category>,
    products: Vec<Product>,
    customers: Vec<Customer>,
    suppliers: Vec<Supplier>,
    quick: Vec<QuickButton>,

    user: Option<User>,
    people: Vec<User>,
    /// Whose theme and mouse pointer are used; at the login screens the administrator's.
    person: i64,
    shift: Option<Shift>,
    pin: String,
    pin_task: Option<PinTask>,
    asked: Option<Task>,
    file_task: Option<FileTask>,
    logging_out: bool,

    category: i64,
    search: String,
    cards: Vec<register::CardKind>,
    pub cart: Vec<CartItem>,
    discount: i64,
    /// The cart line that was touched last; the × button is about this one.
    line: usize,
    entered: i64,
    quick_sale: (String, f64),
    payment: Payment,
    last: Option<(Sale, Vec<SaleItem>, Option<Customer>)>,
    refund: Option<(i64, Vec<(bool, f64, String)>)>,

    manage_category: i64,
    product_search: String,
    customer_search: String,
    session_search: String,
    labels: Labels,
    editing: i64,
    editing_tax: f64,

    printers: Vec<String>,
    ports: Vec<String>,
    update: Option<Update>,
    /// The parts of the screen that tell the time or disappear by themselves.
    timers: Vec<Timer>,
    toast_timer: Timer,
    status_timer: Timer,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs something on the app. Only on the interface thread.
pub fn with<T: 'static>(f: impl FnOnce(&mut App) -> T + 'static) -> Option<T> {
    APP.with(|a| match a.try_borrow_mut() {
        Ok(mut a) => a.as_mut().map(f),
        // Called from inside another call: do it right after that one.
        Err(_) => {
            crate::crash::note("busy, doing it a moment later");
            slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                with(f);
            });
            None
        }
    })
}

/// Same, from any thread.
pub fn on_ui(f: impl FnOnce(&mut App) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        with(f);
    });
}

/// Frees everything; needed between tests.
pub fn close() {
    crate::cursor::set(crate::cursor::ALWAYS);
    APP.with(|a| a.borrow_mut().take());
}

pub fn text(s: impl AsRef<str>) -> SharedString {
    SharedString::from(s.as_ref())
}

pub fn list<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

pub fn texts(v: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    list(v.into_iter().map(SharedString::from).collect())
}

fn line(id: i64, cells: Vec<String>) -> Line {
    Line { id: id as i32, cells: texts(cells), alert: -1 }
}

pub fn color(hex: &str) -> Color {
    let v = u32::from_str_radix(hex.trim_start_matches('#').get(..6).unwrap_or(""), 16).unwrap_or(0x3763f4);
    Color::from_rgb_u8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Empty stays empty, so "no value" is stored instead of an empty text.
fn filled(s: SharedString) -> Option<String> {
    Some(s.trim().to_string()).filter(|s| !s.is_empty())
}

fn dash(v: &Option<String>) -> String {
    v.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "-".into())
}

/// One thread prints everything, so jobs never overtake each other.
fn printer_thread(job: impl FnOnce() + Send + 'static) {
    use std::sync::{mpsc, Mutex, OnceLock};
    type Job = Box<dyn FnOnce() + Send>;
    static QUEUE: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::spawn(move || rx.into_iter().for_each(|job| job()));
        Mutex::new(tx)
    });
    let _ = queue.lock().unwrap_or_else(|e| e.into_inner()).send(Box::new(job));
}

impl App {
    pub fn ui(&self) -> ui::App {
        self.ui.upgrade().expect("the window lives as long as the app")
    }

    /// Changes the shared state of the interface.
    fn set(&self, f: impl FnOnce(&State)) {
        f(&State::get(&self.ui()));
    }

    fn form(&self, f: impl FnOnce(&Form)) {
        f(&Form::get(&self.ui()));
    }

    fn setting(&self, key: &str) -> &str {
        self.settings.get(key).map(String::as_str).unwrap_or("")
    }

    fn save_settings(&mut self, values: &[(&str, &str)]) -> Res<()> {
        self.db.lock().save_settings(values)?;
        self.settings = self.db.lock().settings();
        Ok(())
    }

    fn user_name(&self) -> Option<String> {
        self.user.as_ref().map(|u| u.name.clone())
    }

    pub fn toast(&mut self, message: impl AsRef<str>) {
        let message = message.as_ref();
        self.set(|s| s.set_toast(text(message)));
        let time = 2200 + message.chars().count() as u64 * 25;
        self.toast_timer.start(TimerMode::SingleShot, Duration::from_millis(time), || {
            with(|a| a.set(|s| s.set_toast("".into())));
        });
    }

    fn open(&mut self, modal: Modal) {
        self.set(|s| {
            s.set_status("".into());
            s.set_modal(modal);
        });
    }

    fn close_modal(&mut self) {
        let mut next = Modal::None;
        self.set(|s| {
            // The stock dialog lies on top of the product dialog.
            if s.get_modal() == Modal::Stock {
                next = Modal::Product;
            }
            s.set_status("".into());
            s.set_modal(next);
        });
        self.pin_task = None;
        self.refocus();
    }

    /// Back to the scan field, so scanning can go on without a click.
    fn refocus(&self) {
        self.set(|s| s.set_focus_scan(s.get_focus_scan() + 1));
    }

    /// Asks a question inside the app; `then` runs on yes.
    fn ask(&mut self, question: &str, yes: &str, danger: bool, then: impl FnOnce(&mut App) -> Res<()> + 'static) {
        self.asked = Some(Box::new(then));
        self.set(|s| {
            s.set_question_yes(text(yes));
            s.set_question_danger(danger);
            s.set_question(text(question));
        });
    }

    fn answer(&mut self, yes: bool) -> Res<()> {
        self.set(|s| s.set_question("".into()));
        let task = self.asked.take();
        self.refocus();
        match task {
            Some(task) if yes => task(self),
            _ => Ok(()),
        }
    }

    /// File dialog on its own thread; the window behind it stays alive.
    fn choose_file(&mut self, dialog: FileDialog, then: impl FnOnce(&mut App, Option<PathBuf>) -> Res<()> + 'static) -> Res<()> {
        if let Some(fake) = &mut self.fake {
            let answer = if fake.files.is_empty() { None } else { fake.files.remove(0) };
            return then(self, answer);
        }
        self.file_task = Some(Box::new(then));
        self.set(|s| s.set_busy(text(tr("Choose a file..."))));
        crate::cursor::set(crate::cursor::ALWAYS); // the dialog of Windows is made for a mouse
        let owner = Owner::of(&self.ui());
        crate::crash::note(&format!("file dialog: {}", dialog.title));
        std::thread::spawn(move || {
            let mut d = rfd::FileDialog::new().set_title(&dialog.title).add_filter(&dialog.kind.0, &[dialog.kind.1]);
            if !dialog.name.is_empty() {
                d = d.set_file_name(&dialog.name);
            }
            if let Some(owner) = &owner {
                d = d.set_parent(owner);
            }
            let path = if dialog.save { d.save_file() } else { d.pick_file() };
            crate::crash::note(&format!("file dialog closed: {}", if path.is_some() { "file chosen" } else { "nothing chosen" }));
            on_ui(move |a| {
                a.set(|s| s.set_busy("".into()));
                a.apply_preferences();
                if let Some(task) = a.file_task.take() {
                    let r = task(a, path);
                    a.report(r);
                }
                a.refocus();
            });
        });
        Ok(())
    }

    /// Sends bytes to the receipt printer and tells how it went.
    fn print(&mut self, data: Vec<u8>, done: impl FnOnce(&mut App, Res<()>) + Send + 'static) {
        let printer = self.setting("printer_name").to_string();
        self.print_on(printer, data, done);
    }

    fn print_on(&mut self, printer: String, data: Vec<u8>, done: impl FnOnce(&mut App, Res<()>) + Send + 'static) {
        if printer.is_empty() {
            return done(self, Err(tr("Choose a printer in Settings first")));
        }
        if let Some(fake) = &mut self.fake {
            fake.printed.push(data);
            return done(self, Ok(()));
        }
        printer_thread(move || {
            let r = crate::devices::print_raw(&printer, &data);
            on_ui(move |a| done(a, r));
        });
    }

    fn paper_width(&self) -> usize {
        self.setting("paper_width").parse().unwrap_or(32)
    }

    pub fn report(&mut self, r: Res<()>) {
        if let Err(e) = r {
            self.toast(e);
        }
    }

    pub fn act(&mut self, act: Act, id: i32) {
        let r = self.run(act, id as i64);
        self.report(r);
    }

    fn run(&mut self, act: Act, id: i64) -> Res<()> {
        match act {
            Act::ConfirmYes => self.answer(true),
            Act::ConfirmNo => self.answer(false),
            Act::CloseModal => {
                self.close_modal();
                Ok(())
            }
            Act::Primary => self.primary(),
            Act::ShowPage => self.show_page(id),
            Act::ShowTab => self.refresh_page(),

            Act::CreateAdmin => self.create_admin(),
            Act::ImportFirst => self.import_file(true),
            Act::ImportElectron => self.import_electron(),
            Act::ChooseUser => self.choose_user(id),
            Act::LoginBack => self.show_login(),
            Act::Login => self.login(),
            Act::OpenShift => self.open_shift(),
            Act::SkipShift => self.enter_main(),
            Act::LogOut => self.log_out(),
            Act::LogOutAnyway => self.log_out_now(),

            Act::ChooseCategory => {
                self.category = id;
                self.set(|s| s.set_chip(id as i32));
                self.show_cards();
                self.refocus();
                Ok(())
            }
            Act::PressCard => self.press_card(id as usize),
            Act::CartLess => self.change_quantity(id as usize, -1.0),
            Act::CartMore => self.change_quantity(id as usize, 1.0),
            Act::CartRemove => self.change_quantity(id as usize, f64::NEG_INFINITY),
            Act::ClearCart => {
                self.clear_cart();
                self.refocus();
                Ok(())
            }
            Act::OpenQuantity => self.open_quantity(id),
            Act::OpenPay => self.open_pay(),
            Act::PayMethod => {
                self.payment.select(if id == 1 { PayMethod::Card } else { PayMethod::Cash });
                self.show_payment();
                Ok(())
            }
            Act::PayExact => {
                self.payment.entered = self.payment.remaining();
                self.show_payment();
                Ok(())
            }
            Act::PayAmount => {
                self.payment.entered = id * 100;
                self.show_payment();
                Ok(())
            }
            Act::OpenDrawer => {
                self.open_drawer(true);
                self.refocus();
                Ok(())
            }
            Act::OpenDiscount => self.open_discount(),
            Act::DiscountMode => {
                self.show_discount();
                Ok(())
            }
            Act::OpenPark => self.open_park(),
            Act::OpenParked => self.open_parked(),
            Act::ResumeParked => self.resume_parked(id),
            Act::DeleteParked => self.delete_parked(id),
            Act::OpenRefund => self.open_refund(),
            Act::FindRefund => self.find_refund(),
            Act::RefundCheck => self.check_refund(id as usize),
            Act::ConfirmRefund => self.confirm_refund(),
            Act::OpenHistory => self.open_history(),
            Act::ViewReceipt => self.view_receipt(id),
            Act::PrintReceipt => self.print_receipt(),

            Act::FilterCategory => {
                self.manage_category = id;
                self.show_products();
                Ok(())
            }
            Act::EditCategory => self.edit_category(id),
            Act::DeleteCategory => self.delete_category(),
            Act::EditProduct => self.edit_product(id),
            Act::DeleteProduct => self.delete_product(),
            Act::GenerateBarcode => self.generate_barcode(),
            Act::OpenStock => self.open_stock(),
            Act::OpenLabels => self.open_labels(0),
            Act::LabelsAll => self.check_labels(true),
            Act::LabelsNone => self.check_labels(false),
            Act::LabelClick => self.click_label(id as usize),
            Act::LabelFold => self.fold_label(id as usize),
            Act::EditSupplier => self.edit_supplier(id),
            Act::DeleteSupplier => self.delete_supplier(),
            Act::EditQuick => self.edit_quick(id),
            Act::DeleteQuick => self.delete_quick(),
            Act::SessionLabels => self.open_labels(id),
            Act::DeleteSession => self.delete_session(id),
            Act::EditCustomer => self.edit_customer(id),
            Act::DeleteCustomer => self.delete_customer(),
            Act::LoadReport => self.load_report(),
            Act::ExportCsv => self.export_csv(),
            Act::ResetReports => self.reset_reports(),

            Act::OpenPreferences => {
                self.open(Modal::Preferences);
                Ok(())
            }
            Act::OpenPhoneScanner => self.open_phone_scanner(),
            Act::SetCursor => self.set_cursor(id as i32),
            Act::SaveSkipLogin => self.save_skip_login(),
            Act::SaveCustomersSetting => self.save_customers_setting(),
            Act::SaveCloseButton => self.save_close_button(),
            Act::SaveFullScreen => self.save_full_screen(),
            Act::CloseApp => self.close_app(),
            Act::MinimizeApp => self.minimize_app(),
            Act::SaveOpeningCash => self.save_opening_cash(),
            Act::SavePhoneFields => self.save_phone_fields(),
            Act::SetTheme => self.set_theme(id as usize),
            Act::SetLanguage => self.set_language(id),
            Act::SaveLicense => self.save_license(),
            Act::SaveQuickSetting => self.save_quick_setting(),
            Act::SaveShop => self.save_shop(),
            Act::ShopEdited => {
                self.show_example();
                Ok(())
            }
            Act::RefreshPrinters => {
                self.load_printers();
                Ok(())
            }
            Act::SavePrinter => self.save_printer(),
            Act::TestPrint => self.test_print(),
            Act::TestDrawer => self.test_drawer(),
            Act::EditUser => self.edit_user(id),
            Act::DeleteUser => self.delete_user(),
            Act::PrintX => self.print_x(),
            Act::CloseShift => self.open_close_shift(false),
            Act::SaveRetention => self.save_retention(),
            Act::BackupNow => self.backup_now(),
            Act::OpenBackups => self.open_backups(),
            Act::RestoreBackup => self.restore_backup(id as usize),
            Act::ExportData => self.export_data(),
            Act::ImportData => self.import_file(false),
            Act::RefreshPorts => {
                self.load_ports();
                Ok(())
            }
            Act::SaveDisplay => self.save_display(),
            Act::TestDisplay => self.test_display(),
            Act::NewToken => self.new_token(),
            Act::Wipe => self.wipe(),
            Act::CheckUpdate => {
                self.check_update(true);
                Ok(())
            }
            Act::InstallUpdate => self.install_update(),
            Act::HideUpdate => {
                self.set(|s| s.set_update_version("".into()));
                Ok(())
            }
            // These carry a text and arrive through `say`.
            Act::LoginKey | Act::Typed | Act::Search | Act::Scan | Act::RefundQty | Act::SearchHistory | Act::SearchProducts
            | Act::SearchLabels | Act::LabelQty | Act::LabelDrop | Act::SearchSessions | Act::SearchCustomers => Ok(()),
        }
    }

    /// Enter or the main button of the dialog that is open.
    fn primary(&mut self) -> Res<()> {
        let mut modal = Modal::None;
        self.set(|s| modal = s.get_modal());
        match modal {
            Modal::None => Ok(()),
            Modal::Pay => self.confirm_payment(),
            Modal::Amount => self.confirm_amount(),
            Modal::Discount => self.confirm_discount(),
            Modal::Park => self.park(),
            Modal::Parked | Modal::History => Ok(()),
            Modal::Refund => self.confirm_refund(),
            Modal::Receipt | Modal::PrintAsk => self.print_receipt(),
            Modal::Category => self.save_category(),
            Modal::Product => self.save_product(),
            Modal::Stock => self.save_stock(),
            Modal::Labels => self.make_labels(),
            Modal::Supplier => self.save_supplier(),
            Modal::Quick => self.save_quick(),
            Modal::Customer => self.save_customer(),
            Modal::Pin => self.confirm_pin(),
            Modal::ShiftClose => self.close_shift(),
            Modal::User => self.save_user(),
            Modal::Quantity => self.confirm_quantity(),
            Modal::Preferences | Modal::PhoneScanner => {
                self.close_modal();
                Ok(())
            }
        }
    }

    pub fn say(&mut self, act: Act, id: i32, value: &str) {
        let r = self.hear(act, id as usize, value);
        self.report(r);
    }

    fn hear(&mut self, act: Act, id: usize, value: &str) -> Res<()> {
        match act {
            Act::LoginKey => self.login_key(value),
            Act::Typed => {
                self.typed(value);
                Ok(())
            }
            Act::Search => {
                self.search = value.trim().to_string();
                self.show_cards();
                Ok(())
            }
            Act::Scan => self.scan(value),
            Act::RefundQty => {
                if let Some(l) = self.refund.as_mut().and_then(|r| r.1.get_mut(id)) {
                    l.2 = value.to_string();
                }
                Ok(())
            }
            Act::SearchHistory => self.show_history(value),
            Act::SearchProducts => {
                self.product_search = value.trim().to_string();
                self.show_products();
                Ok(())
            }
            Act::SearchLabels => self.show_labels(),
            Act::LabelQty => self.label_quantity(id, value),
            Act::LabelDrop => self.drop_labels(id, value.parse().unwrap_or(0)),
            Act::SearchSessions => {
                self.session_search = value.trim().to_lowercase();
                self.show_sessions()
            }
            Act::SearchCustomers => {
                self.customer_search = value.trim().to_lowercase();
                self.show_customers();
                Ok(())
            }
            other => self.run(other, id as i64),
        }
    }

    /// Number pad or keyboard in the dialog that is open.
    fn typed(&mut self, key: &str) {
        let mut modal = Modal::None;
        self.set(|s| modal = s.get_modal());
        match modal {
            Modal::Pay if self.payment.method == PayMethod::Cash => {
                self.payment.entered = press(self.payment.entered, key);
                self.show_payment();
            }
            Modal::Amount => {
                self.entered = press(self.entered, key);
                self.set(|s| s.set_amount(text(crate::format::amount(crate::calc::euros(self.entered)))));
            }
            Modal::Quantity => {
                self.entered = press(self.entered, key);
                self.set(|s| s.set_amount(text(self.entered.to_string())));
            }
            Modal::Discount => {
                self.entered = press(self.entered, key);
                self.show_discount();
            }
            Modal::Pin => self.pin_key(key),
            _ => {}
        }
    }

    fn show_page(&mut self, page: i64) -> Res<()> {
        let admin = self.user.as_ref().is_none_or(User::is_admin);
        let hidden = page == 2 && !self.uses_customers();
        let page = if admin && !hidden { page } else { 0 };
        self.set(|s| s.set_page(page as i32));
        self.product_search.clear();
        self.customer_search.clear();
        self.session_search.clear();
        self.refocus();
        self.refresh_page()
    }

    /// Loads what the visible page shows.
    fn refresh_page(&mut self) -> Res<()> {
        let mut at = (0, 0, 0);
        self.set(|s| at = (s.get_page(), s.get_manage_tab(), s.get_settings_tab()));
        match at {
            (1, 3, _) => self.show_sessions(),
            (1, ..) => {
                self.load_catalog()?;
                self.show_manage();
                Ok(())
            }
            (2, ..) => {
                self.customers = self.db.lock().customers()?;
                self.show_customers();
                Ok(())
            }
            (3, ..) => self.load_report(),
            (4, _, tab) => self.show_settings(tab),
            _ => Ok(()),
        }
    }

    fn load_catalog(&mut self) -> Res<()> {
        let db = self.db.lock();
        self.categories = db.categories()?;
        self.products = db.products()?;
        self.suppliers = db.suppliers()?;
        self.quick = db.quick_buttons()?;
        self.customers = db.customers()?;
        Ok(())
    }

    /// Everything on screen again, after an import or a change of language.
    fn refresh_all(&mut self) -> Res<()> {
        self.load_catalog()?;
        self.show_chips();
        self.show_cards();
        self.show_cart();
        self.show_manage();
        self.show_user();
        self.tick();
        self.refresh_page()
    }

    /// A phone changed something.
    fn synced(&mut self, kind: &str) -> Res<()> {
        let mut now = (0, 0, Modal::None);
        self.set(|s| now = (s.get_page(), s.get_manage_tab(), s.get_modal()));
        if kind == "scanSessions" {
            if now.2 == Modal::Labels {
                self.show_labels()?;
            }
            return if (now.0, now.1) == (1, 3) { self.show_sessions() } else { Ok(()) };
        }
        self.load_catalog()?;
        self.show_chips();
        self.show_cards();
        self.show_manage();
        if now.2 == Modal::Labels { self.show_labels() } else { Ok(()) }
    }

    /// Products changed here: show it on the register and on the phones.
    fn products_changed(&mut self, payload: serde_json::Value) -> Res<()> {
        self.products = self.db.lock().products()?;
        self.show_cards();
        self.show_products();
        self.hub.tell_phones("products", payload);
        Ok(())
    }
}

/// Digits build up from right to left, like on a real register.
fn press(value: i64, key: &str) -> i64 {
    match key {
        "C" => 0,
        "<" => value / 10,
        _ => key.parse().map_or(value, |d| crate::calc::push_digit(value, d)),
    }
}

/// Window handle that may travel to the dialog thread.
struct Owner(isize);

impl Owner {
    fn of(ui: &ui::App) -> Option<Owner> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match ui.window().window_handle().window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(Owner(h.hwnd.get())),
            _ => None,
        }
    }
}

impl raw_window_handle::HasWindowHandle for Owner {
    fn window_handle(&self) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        let hwnd = std::num::NonZeroIsize::new(self.0).ok_or(raw_window_handle::HandleError::Unavailable)?;
        let raw = raw_window_handle::Win32WindowHandle::new(hwnd);
        // SAFETY: the main window outlives the dialog; the app waits for it.
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw.into()) })
    }
}

impl raw_window_handle::HasDisplayHandle for Owner {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Ok(raw_window_handle::DisplayHandle::windows())
    }
}

/// Small helpers the interface itself needs.
fn connect_helpers(ui: &ui::App) {
    use chrono::Datelike;
    let logic = Logic::get(ui);
    logic.on_act(|act, id| {
        with(move |a| a.act(act, id));
    });
    logic.on_say(|act, id, value| {
        with(move |a| a.say(act, id, &value));
    });
    let window = ui.as_weak();
    logic.on_key(move |text| {
        if let Some(ui) = window.upgrade() {
            ui.window().dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
            ui.window().dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
        }
    });
    logic.on_digits(|s, max| {
        let max = if max > 0 { max as usize } else { usize::MAX };
        s.chars().filter(char::is_ascii_digit).take(max).collect::<String>().into()
    });
    logic.on_is_digit(|s| s.len() == 1 && s.as_bytes()[0].is_ascii_digit());
    logic.on_show_date(|s| chrono::NaiveDate::parse_from_str(&s, "%Y-%m-%d").map(|d| text(d.format("%d-%m-%Y").to_string())).unwrap_or(s));
    logic.on_date_part(|s, part| {
        let d = chrono::NaiveDate::parse_from_str(&s, "%Y-%m-%d").unwrap_or_else(|_| chrono::Local::now().date_naive());
        if part == 0 { d.year() } else { d.month() as i32 }
    });
    logic.on_iso_date(|y, m, d| text(format!("{y:04}-{m:02}-{d:02}")));
    logic.on_month_days(|y, m| {
        let first = chrono::NaiveDate::from_ymd_opt(y, m as u32, 1).unwrap_or_default();
        let blank = first.weekday().num_days_from_monday() as usize;
        let count = first.iter_days().take_while(|d| d.month() == first.month()).count();
        let mut days = vec![0; blank];
        days.extend(1..=count as i32);
        days.resize(42, 0);
        list(days)
    });
    logic.on_month_name(|m| {
        const NAMES: [&str; 12] = [
            "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December",
        ];
        text(tr(NAMES[(m - 1).clamp(0, 11) as usize]))
    });
    logic.on_weekday(|d| {
        const NAMES: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
        text(tr(NAMES[d.clamp(0, 6) as usize]))
    });
}

/// Builds the app around an opened database. `fake` is only set by tests.
pub fn launch(ui: &ui::App, db: SharedDb, fake: Option<Fake>) -> Res<()> {
    connect_helpers(ui);
    let hub = Hub::new(|kind| {
        on_ui(move |a| {
            let r = a.synced(kind);
            a.report(r);
        })
    }, |code, answer| {
        on_ui(move |a| {
            let _ = answer.send(a.phone_scan(&code));
        })
    });
    let settings = db.lock().settings();
    let app = App {
        ui: ui.as_weak(),
        db,
        hub,
        display: Display::default(),
        port: None,
        fake,
        settings,
        categories: vec![],
        products: vec![],
        customers: vec![],
        suppliers: vec![],
        quick: vec![],
        user: None,
        people: vec![],
        person: 0,
        shift: None,
        pin: String::new(),
        pin_task: None,
        asked: None,
        file_task: None,
        logging_out: false,
        category: -1,
        search: String::new(),
        cards: vec![],
        cart: vec![],
        discount: 0,
        line: 0,
        entered: 0,
        quick_sale: Default::default(),
        payment: Payment::default(),
        last: None,
        refund: None,
        manage_category: -1,
        product_search: String::new(),
        customer_search: String::new(),
        session_search: String::new(),
        labels: Labels::default(),
        editing: 0,
        editing_tax: 21.0,
        printers: vec![],
        ports: vec![],
        update: None,
        timers: vec![],
        toast_timer: Timer::default(),
        status_timer: Timer::default(),
    };
    APP.with(|a| *a.borrow_mut() = Some(app));
    with(|a| a.begin()).unwrap_or(Ok(()))
}

/// Before the window exists, for messages at start.
pub fn apply_saved_language(db: &SharedDb) {
    apply_language(if db.lock().setting("language").as_deref() == Some("nl") { "nl" } else { "en" });
}

pub(crate) fn apply_language(code: &str) {
    i18n::set_language(code);
    let _ = slint::select_bundled_translation(if code == "nl" { "nl" } else { "" });
}

fn repeat(every: Duration, f: fn(&mut App)) -> Timer {
    let t = Timer::default();
    t.start(TimerMode::Repeated, every, move || {
        with(f);
    });
    t
}
