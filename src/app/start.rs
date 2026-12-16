//! Start-up, first-time setup, login, opening and closing the register.
use super::*;
use crate::calc::parse_amount;
use crate::format::{date_time, euro, user_name};
use crate::i18n::trf;
use crate::ui::Entry;

impl App {
    pub(super) fn begin(&mut self) -> Res<()> {
        apply_language(if self.setting("language") == "nl" { "nl" } else { "en" });
        self.apply_preferences();
        let headless = self.fake.is_some();
        self.set(|s| {
            s.set_version(text(crate::update::VERSION));
            s.set_intro(!headless);
        });
        self.tick();
        let db = self.db.lock();
        if let Err(e) = db.cleanup().and_then(|_| db.backup()) {
            eprintln!("start: {e}");
        }
        drop(db);
        self.timers.push(repeat(Duration::from_secs(5), App::tick));
        self.timers.push(repeat(Duration::from_secs(3600), |a| {
            let _ = a.db.lock().cleanup();
        }));
        if !headless {
            let intro = Timer::default();
            intro.start(TimerMode::SingleShot, Duration::from_millis(1500), || {
                with(|a| {
                    a.set(|s| s.set_intro(false));
                    if std::env::args().any(|x| x == "--after-update") {
                        a.toast(trf("Updated to version {0}", &[crate::update::VERSION]));
                    }
                });
            });
            self.timers.push(intro);
            match crate::server::start(self.db.clone(), self.hub.clone()) {
                Ok(port) => self.port = Some(port),
                Err(e) => eprintln!("phone server: {e}"),
            }
            let first = Timer::default();
            first.start(TimerMode::SingleShot, Duration::from_secs(4), || {
                with(|a| a.check_update(false));
            });
            self.timers.push(first);
            self.timers.push(repeat(Duration::from_secs(6 * 3600), |a| a.check_update(false)));
        }
        self.restart()
    }

    /// Everything as if the app was just started, without a new process.
    pub(super) fn restart(&mut self) -> Res<()> {
        self.settings = self.db.lock().settings();
        apply_language(if self.setting("language") == "nl" { "nl" } else { "en" });
        self.person = 0;
        self.apply_preferences();
        self.user = None;
        self.shift = None;
        self.last = None;
        self.refund = None;
        self.category = -1;
        self.manage_category = -1;
        self.search.clear();
        self.cart.clear();
        self.discount = 0;
        self.labels = Labels::default();
        self.logging_out = false;
        let customers = self.uses_customers();
        let close_button = self.setting("close_button") == "1";
        self.set(|s| {
            s.set_close_button(close_button);
            s.set_modal(Modal::None);
            s.set_customers_enabled(customers);
            s.set_question("".into());
            s.set_page(0);
            s.set_chip(-1);
            s.set_manage_tab(0);
            s.set_settings_tab(0);
        });
        self.refresh_all()?;
        if self.db.lock().users()?.is_empty() {
            self.form(|f| {
                f.set_pin("".into());
                f.set_pin_length(0);
            });
            let old_app = crate::db::electron_database().is_some() && self.fake.is_none();
            self.set(|s| {
                s.set_language((i18n::language() == "nl") as i32);
                s.set_status("".into());
                s.set_electron_found(old_app);
                s.set_stage(Stage::Setup);
            });
            return Ok(());
        }
        self.show_login()
    }

    pub(super) fn tick(&mut self) {
        let now = chrono::Local::now();
        self.set(|s| {
            s.set_clock(text(now.format("%H:%M").to_string()));
            s.set_date(text(now.format("%d-%m").to_string()));
        });
    }

    pub(super) fn show_user(&self) {
        self.set(|s| {
            s.set_user(text(self.user.as_ref().map(|u| user_name(&u.name)).unwrap_or_default()));
            s.set_admin(self.user.as_ref().is_none_or(User::is_admin));
        });
        self.show_skip_login();
        let may = self.user.as_ref().is_some_and(|u| self.db.lock().may_phone_scan(u));
        self.set(|s| s.set_may_phone_scan(may));
    }

    // ---------- setup ----------

    pub(super) fn create_admin(&mut self) -> Res<()> {
        let mut entry = (String::new(), 0);
        self.form(|f| entry = (f.get_pin().to_string(), if f.get_pin_length() == 1 { 6 } else { 4 }));
        let result = self.db.lock().create_admin(entry.0.trim(), entry.1);
        match result {
            Ok(user) => {
                self.user = Some(user);
                self.after_login()
            }
            Err(e) => {
                self.status(&e);
                Ok(())
            }
        }
    }

    fn status(&self, message: &str) {
        self.set(|s| {
            s.set_status_bad(true);
            s.set_status(text(message));
        });
    }

    pub(super) fn import_electron(&mut self) -> Res<()> {
        let Some(file) = crate::db::electron_database() else {
            return Err(tr("No data of the old app was found"));
        };
        self.replace_data(&file, "data_geimporteerd")
    }

    // ---------- login ----------

    pub(super) fn show_login(&mut self) -> Res<()> {
        self.pin.clear();
        self.people = self.db.lock().users()?.into_iter().filter(|u| u.active).collect();
        self.person = self.people.iter().find(|u| u.is_admin()).map_or(0, |u| u.id);
        self.apply_preferences();
        if let ([only], true) = (&self.people[..], self.setting("skip_login") == "1") {
            if only.is_admin() {
                self.user = Some(only.clone());
                self.db.lock().audit(Some(&only.name), "ingelogd", serde_json::json!({ "zonder_pincode": true }));
                return self.after_login();
            }
        }
        let people = self.people.iter().map(|u| Entry { id: u.id as i32, title: text(user_name(&u.name)), sub: "".into() }).collect();
        self.set(|s| {
            s.set_people(list(people));
            s.set_status("".into());
            s.set_stage(Stage::Login);
        });
        Ok(())
    }

    pub(super) fn choose_user(&mut self, id: i64) -> Res<()> {
        let Some(user) = self.people.iter().find(|u| u.id == id).cloned() else { return self.show_login() };
        self.pin.clear();
        if !user.is_admin() && !self.setting(&format!("user_{id}_no_pin")).is_empty() {
            self.db.lock().audit(Some(&user.name), "ingelogd", serde_json::json!({ "zonder_pincode": true }));
            self.user = Some(user);
            return self.after_login();
        }
        self.set(|s| {
            s.set_pin_title(text(trf("PIN for {0}", &[&user_name(&user.name)])));
            s.set_pin_filled(0);
            s.set_pin_count(user.pincode_length as i32);
            s.set_status("".into());
            s.set_stage(Stage::Pin);
        });
        self.user = Some(user);
        Ok(())
    }

    pub(super) fn login_key(&mut self, key: &str) -> Res<()> {
        let length = self.user.as_ref().map_or(4, |u| u.pincode_length) as usize;
        self.change_pin(key, length);
        // Logs in by itself when the last digit is there.
        if self.pin.len() == length && key.parse::<u8>().is_ok() { self.login() } else { Ok(()) }
    }

    /// Also used by the dialog that asks for a PIN.
    pub(super) fn change_pin(&mut self, key: &str, max: usize) {
        match key {
            "C" => self.pin.clear(),
            "<" => {
                self.pin.pop();
            }
            _ if self.pin.len() < max => self.pin.push_str(key),
            _ => {}
        }
        self.set(|s| s.set_pin_filled(self.pin.len() as i32));
    }

    pub(super) fn login(&mut self) -> Res<()> {
        let Some(chosen) = self.user.clone() else { return self.show_login() };
        if self.pin.len() != chosen.pincode_length as usize {
            return Ok(());
        }
        let found = self.db.lock().login(chosen.id, &self.pin)?;
        self.pin.clear();
        self.set(|s| s.set_pin_filled(0));
        match found {
            Some(user) => {
                self.user = Some(user);
                self.after_login()
            }
            None => {
                self.status(&tr("Wrong PIN"));
                self.status_timer.start(TimerMode::SingleShot, Duration::from_millis(1800), || {
                    with(|a| a.set(|s| s.set_status("".into())));
                });
                Ok(())
            }
        }
    }

    fn after_login(&mut self) -> Res<()> {
        self.person = self.user.as_ref().map_or(0, |u| u.id);
        self.apply_preferences();
        self.show_user();
        self.shift = self.db.lock().open_shift()?;
        self.refresh_all()?;
        self.set(|s| s.set_status("".into()));
        if self.shift.is_some() { self.enter_main() } else { self.ask_opening_cash() }
    }

    // ---------- shift ----------

    fn ask_opening_cash(&mut self) -> Res<()> {
        if self.setting("ask_opening_cash") == "0" {
            return self.enter_main();
        }
        self.form(|f| f.set_amount("0,00".into()));
        self.set(|s| s.set_stage(Stage::Shift));
        Ok(())
    }

    /// The amount in the form; empty counts as zero.
    pub(super) fn form_amount(&self) -> Res<f64> {
        let mut t = SharedString::new();
        self.form(|f| t = f.get_amount());
        if t.trim().is_empty() {
            return Ok(0.0);
        }
        parse_amount(&t).ok_or_else(|| tr("Enter a valid amount"))
    }

    pub(super) fn open_shift(&mut self) -> Res<()> {
        let amount = self.form_amount()?;
        if amount < 0.0 {
            return Err(tr("Enter a valid amount"));
        }
        let shift = self.db.lock().start_shift(amount, self.user_name().as_deref())?;
        self.shift = Some(shift);
        self.enter_main()
    }

    pub(super) fn enter_main(&mut self) -> Res<()> {
        self.set(|s| s.set_stage(Stage::Main));
        self.refocus();
        self.refresh_page()
    }

    pub(super) fn log_out(&mut self) -> Res<()> {
        if self.cart.is_empty() {
            return self.leave();
        }
        self.ask(&tr("There are still products in the cart. They are removed when you log out. Continue?"), &tr("Log out"), true, |a| {
            a.leave()
        });
        Ok(())
    }

    fn leave(&mut self) -> Res<()> {
        self.shift = self.db.lock().open_shift()?;
        if self.shift.is_some() { self.open_close_shift(true) } else { self.log_out_now() }
    }

    pub(super) fn log_out_now(&mut self) -> Res<()> {
        self.restart()
    }

    pub(super) fn open_close_shift(&mut self, logging_out: bool) -> Res<()> {
        self.shift = self.db.lock().open_shift()?;
        let Some(shift) = &self.shift else { return Err(tr("No active shift")) };
        let info = trf("Opened {0} with starting cash {1}", &[&date_time(&shift.opened_at), &euro(shift.opening_cash)]);
        self.logging_out = logging_out;
        self.form(|f| {
            f.set_info(text(info));
            f.set_amount("0,00".into());
            f.set_existing(logging_out);
        });
        self.open(Modal::ShiftClose);
        Ok(())
    }

    pub(super) fn close_shift(&mut self) -> Res<()> {
        let Some(shift) = self.shift.clone() else { return Err(tr("No active shift")) };
        let counted = self.form_amount()?;
        let (closed, totals) = {
            let db = self.db.lock();
            let totals = db.shift_totals(shift.id)?;
            (db.close_shift(shift.id, counted, self.user_name().as_deref())?, totals)
        };
        self.shift = None;
        if !self.setting("printer_name").is_empty() {
            let lines = crate::receipt::z_report(&closed, &totals);
            let data = crate::receipt::escpos_text(&lines, self.paper_width());
            self.print(data, |a, r| a.report(r.map_err(|e| trf("Printing failed: {0}", &[&e]))));
        }
        let message = trf("Register closed, difference: {0}", &[&euro(closed.difference)]);
        if self.logging_out {
            self.log_out_now()?;
        } else {
            self.close_modal();
            self.refresh_page()?;
            self.ask_opening_cash()?;
        }
        self.toast(message);
        Ok(())
    }

    pub(super) fn print_x(&mut self) -> Res<()> {
        self.shift = self.db.lock().open_shift()?;
        let Some(shift) = self.shift.clone() else { return Err(tr("No active shift")) };
        let totals = self.db.lock().shift_totals(shift.id)?;
        let data = crate::receipt::escpos_text(&crate::receipt::x_report(&shift, &totals), self.paper_width());
        self.print(data, |a, r| match r {
            Ok(()) => a.toast(tr("X report sent to the printer")),
            Err(e) => a.toast(trf("Printing failed: {0}", &[&e])),
        });
        Ok(())
    }

    // ---------- PIN before something irreversible ----------

    pub(super) fn ask_pin(&mut self, title: &str, warning: &str, then: impl Fn(&mut App, &str) -> Res<()> + 'static) {
        self.pin.clear();
        let length = self.user.as_ref().map_or(4, |u| u.pincode_length);
        self.set(|s| {
            s.set_pin_title(text(title));
            s.set_pin_text(text(warning));
            s.set_pin_filled(0);
            s.set_pin_count(length as i32);
        });
        self.open(Modal::Pin);
        self.pin_task = Some(Box::new(then));
    }

    pub(super) fn pin_key(&mut self, key: &str) {
        self.set(|s| s.set_status("".into()));
        self.change_pin(key, 8);
    }

    pub(super) fn confirm_pin(&mut self) -> Res<()> {
        if self.pin.len() < 4 {
            return Ok(());
        }
        let pin = std::mem::take(&mut self.pin);
        self.set(|s| s.set_pin_filled(0));
        let Some(task) = self.pin_task.take() else { return Ok(()) };
        let checked = self.db.lock().check_admin_pin(&pin);
        if let Err(e) = checked.and_then(|_| task(self, &pin)) {
            self.pin_task = Some(task);
            self.status(&e);
        }
        Ok(())
    }
}
