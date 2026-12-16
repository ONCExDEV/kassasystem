//! The settings page, backups, phone pairing and updates.
use super::*;
use crate::format::{date_time, euro, user_name};
use crate::i18n::trf;
use std::path::Path;

const PARKED_DAYS: [&str; 7] = ["0", "1", "3", "7", "14", "30", "90"];
const SALES_DAYS: [&str; 7] = ["0", "30", "90", "180", "365", "730", "1825"];
const BAUDS: [&str; 4] = ["2400", "4800", "9600", "19200"];

fn index_in(options: &[&str], value: &str, default: usize) -> i32 {
    options.iter().position(|o| *o == value).unwrap_or(default) as i32
}

impl App {
    pub(super) fn show_settings(&mut self, tab: i32) -> Res<()> {
        let s = self.settings.clone();
        let get = |k: &str| s.get(k).cloned().unwrap_or_default();
        match tab {
            0 => {
                let key = get("license_key");
                self.set(|s| {
                    s.set_language((i18n::language() == "nl") as i32);
                    s.set_quick_enabled(get("quick_btw_enabled") != "0");
                    s.set_customers_enabled(get("customers_enabled") != "0");
                    s.set_close_button(get("close_button") == "1");
                    s.set_full_screen(get("full_screen") != "0");
                    s.set_license(text(&key));
                });
                self.show_license(&key);
            }
            1 => {
                self.set(|s| {
                    s.set_shop_name(text(get("shop_name")));
                    s.set_shop_address(text(get("shop_address")));
                    s.set_shop_city(text(get("shop_city")));
                    s.set_paper_width((get("paper_width") == "48") as i32);
                    s.set_printer_status("".into());
                });
                self.load_printers();
                self.show_example();
            }
            2 => self.show_staff()?,
            3 => {
                self.show_shift()?;
                self.set(|s| {
                    s.set_opening_cash(get("ask_opening_cash") != "0");
                    s.set_keep_parked(index_in(&PARKED_DAYS, &get("parked_sales_retention_days"), 0));
                    s.set_keep_sales(index_in(&SALES_DAYS, &get("sales_retention_days"), 0));
                });
            }
            _ => {
                self.show_backups();
                self.set(|s| {
                    s.set_baud(index_in(&BAUDS, &get("customer_display_baud"), 2));
                    s.set_display_status("".into());
                    s.set_phone_category(get("phone_show_category") != "0");
                    s.set_phone_stock(get("phone_show_stock") != "0");
                    s.set_phone_low_stock(get("phone_show_low_stock") != "0");
                    s.set_phone_supplier(get("phone_show_supplier") != "0");
                });
                self.load_ports();
                self.show_phone()?;
            }
        }
        Ok(())
    }

    // ---------- general ----------

    /// Theme and mouse pointer of somebody. Who never chose a theme gets the
    /// one that earlier versions had for everybody.
    fn preferences(&self, person: i64) -> (i32, i32) {
        let own = self.setting(&format!("user_{person}_theme"));
        let theme = index_in(&THEMES, if own.is_empty() { self.setting("theme") } else { own }, 0);
        (theme, self.setting(&format!("user_{person}_cursor")).parse().unwrap_or(0).clamp(0, 2))
    }

    pub(super) fn apply_preferences(&self) {
        let (theme, cursor) = self.preferences(self.person);
        ui::Theme::get(&self.ui()).set_index(theme);
        self.set(|s| s.set_cursor(cursor));
        if self.fake.is_none() {
            crate::cursor::set(cursor);
        }
    }

    pub(super) fn set_theme(&mut self, index: usize) -> Res<()> {
        self.save_settings(&[(&format!("user_{}_theme", self.person), THEMES[index.min(4)])])?;
        self.apply_preferences();
        self.show_cards();
        Ok(())
    }

    pub(super) fn set_cursor(&mut self, mode: i32) -> Res<()> {
        self.save_settings(&[(&format!("user_{}_cursor", self.person), &mode.to_string())])?;
        self.apply_preferences();
        Ok(())
    }

    pub(super) fn set_language(&mut self, index: i64) -> Res<()> {
        let code = if index == 1 { "nl" } else { "en" };
        self.save_settings(&[("language", code)])?;
        apply_language(code);
        let mut status = (Stage::Main, false);
        self.set(|s| {
            s.set_language(index as i32);
            s.set_update_status("".into());
            status = (s.get_stage(), s.get_status_bad());
            if status.0 == Stage::Setup {
                s.set_status("".into());
            }
        });
        self.refresh_all()
    }

    fn show_license(&self, key: &str) {
        let valid = crate::db::is_valid_license(key);
        let status = match (valid, key.trim().is_empty()) {
            (true, _) => tr("Active"),
            (_, true) => tr("No licence entered"),
            _ => tr("Invalid key"),
        };
        self.set(|s| {
            s.set_license_ok(valid);
            s.set_license_status(text(status));
        });
    }

    pub(super) fn save_license(&mut self) -> Res<()> {
        let mut key = SharedString::new();
        self.set(|s| key = s.get_license());
        self.save_settings(&[("license_key", key.trim())])?;
        self.show_license(key.trim());
        let valid = crate::db::is_valid_license(&key);
        self.toast(if valid { tr("Licence activated") } else { tr("Key saved (invalid)") });
        Ok(())
    }

    pub(super) fn save_quick_setting(&mut self) -> Res<()> {
        let mut on = true;
        self.set(|s| on = s.get_quick_enabled());
        self.save_settings(&[("quick_btw_enabled", if on { "1" } else { "0" })])?;
        self.show_cards();
        self.toast(tr("Saved"));
        Ok(())
    }

    pub(super) fn uses_customers(&self) -> bool {
        self.setting("customers_enabled") != "0"
    }

    pub(super) fn save_customers_setting(&mut self) -> Res<()> {
        let mut on = true;
        self.set(|s| on = s.get_customers_enabled());
        self.save_settings(&[("customers_enabled", if on { "1" } else { "0" })])?;
        self.toast(tr("Saved"));
        Ok(())
    }

    pub(super) fn save_close_button(&mut self) -> Res<()> {
        let mut on = false;
        self.set(|s| on = s.get_close_button());
        self.save_settings(&[("close_button", if on { "1" } else { "0" })])?;
        self.toast(tr("Saved"));
        Ok(())
    }

    pub(super) fn save_full_screen(&mut self) -> Res<()> {
        let mut on = true;
        self.set(|s| on = s.get_full_screen());
        self.save_settings(&[("full_screen", if on { "1" } else { "0" })])?;
        self.apply_window();
        self.toast(tr("Saved"));
        Ok(())
    }

    /// The whole screen, or a normal window with its own buttons at the top right.
    pub fn apply_window(&self) {
        let on = self.setting("full_screen") != "0";
        self.set(|s| s.set_full_screen(on));
        if let Some(ui) = self.ui.upgrade() {
            ui.window().set_fullscreen(on);
        }
        if !on {
            // Only once the window is on the screen; before that Windows ignores it.
            let ui = self.ui.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(50), move || {
                if let Some(ui) = ui.upgrade() {
                    ui.window().set_maximized(true);
                }
            });
        }
    }

    /// Asks first, so a tap by mistake does not stop the register.
    pub(super) fn close_app(&mut self) -> Res<()> {
        let question = if self.cart.is_empty() { tr("Close KassaSystem?") } else { tr("There are still products in the cart. Close KassaSystem anyway?") };
        self.ask(&question, &tr("Close"), !self.cart.is_empty(), |_| {
            let _ = slint::quit_event_loop();
            Ok(())
        });
        Ok(())
    }

    pub(super) fn minimize_app(&mut self) -> Res<()> {
        if let Some(ui) = self.ui.upgrade() {
            ui.window().set_minimized(true);
        }
        Ok(())
    }

    // ---------- receipt and printer ----------

    fn shop_fields(&self) -> [(&'static str, String); 3] {
        let mut v = [("shop_name", String::new()), ("shop_address", String::new()), ("shop_city", String::new())];
        self.set(|s| {
            v[0].1 = s.get_shop_name().trim().to_string();
            v[1].1 = s.get_shop_address().trim().to_string();
            v[2].1 = s.get_shop_city().trim().to_string();
        });
        v
    }

    pub(super) fn show_example(&self) {
        let sale = Sale {
            id: 1257,
            created_at: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            subtotal: 5.87,
            tax_total: 0.53,
            total: 6.4,
            payment_method: "contant".into(),
            amount_received: 10.0,
            change_given: 3.6,
            ..Default::default()
        };
        let item = |name: &str, quantity: f64, price: f64| SaleItem {
            name: tr(name),
            quantity,
            price,
            total: price * quantity,
            tax_rate: 9.0,
            ..Default::default()
        };
        let settings = self.shop_fields().into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        let items = [item("Chocolate bar", 2.0, 1.95), item("Soft drink", 1.0, 2.5)];
        let shown = register::paper(&crate::receipt::build(&sale, &items, &settings, None));
        self.set(|s| s.set_example(shown));
    }

    pub(super) fn save_shop(&mut self) -> Res<()> {
        let v = self.shop_fields();
        self.save_settings(&[(v[0].0, &v[0].1), (v[1].0, &v[1].1), (v[2].0, &v[2].1)])?;
        self.show_example();
        self.toast(tr("Saved; used on the receipt from now on"));
        Ok(())
    }

    pub(super) fn load_printers(&mut self) {
        let found = if self.fake.is_some() { vec![("Receipt printer".to_string(), true)] } else { crate::devices::printers() };
        let saved = self.setting("printer_name").to_string();
        let mut names = vec![tr("None (no receipt printer)")];
        self.printers = vec![String::new()];
        for (name, default) in &found {
            names.push(if *default { format!("{name} ({})", tr("default")) } else { name.clone() });
            self.printers.push(name.clone());
        }
        if !saved.is_empty() && !self.printers.contains(&saved) {
            names.push(format!("{saved} ({})", tr("not found")));
            self.printers.push(saved.clone());
        }
        let index = self.printers.iter().position(|p| *p == saved).unwrap_or(0);
        self.set(|s| {
            s.set_printers(texts(names));
            s.set_printer(index as i32);
        });
    }

    /// What is chosen on screen, saved or not.
    fn chosen_printer(&self) -> (String, usize) {
        let mut v = (String::new(), 32);
        self.set(|s| {
            v.0 = self.printers.get(s.get_printer().max(0) as usize).cloned().unwrap_or_default();
            v.1 = if s.get_paper_width() == 1 { 48 } else { 32 };
        });
        v
    }

    pub(super) fn save_printer(&mut self) -> Res<()> {
        let (name, width) = self.chosen_printer();
        self.save_settings(&[("printer_name", &name), ("paper_width", &width.to_string())])?;
        self.toast(tr("Printer settings saved"));
        Ok(())
    }

    fn printer_status(&self, bad: bool, message: String) {
        self.set(|s| {
            s.set_printer_bad(bad);
            s.set_printer_status(text(message));
        });
    }

    pub(super) fn test_print(&mut self) -> Res<()> {
        let (name, width) = self.chosen_printer();
        self.printer_status(false, tr("Printing..."));
        self.print_on(name, crate::receipt::escpos_test(width), |a, r| match r {
            Ok(()) => a.printer_status(false, tr("Test receipt sent")),
            Err(e) => a.printer_status(true, trf("Failed: {0}", &[&e])),
        });
        Ok(())
    }

    pub(super) fn test_drawer(&mut self) -> Res<()> {
        let (name, _) = self.chosen_printer();
        self.printer_status(false, tr("Opening the drawer..."));
        self.print_on(name, crate::receipt::DRAWER_KICK.to_vec(), |a, r| match r {
            Ok(()) => a.printer_status(false, tr("Command sent to the drawer")),
            Err(e) => a.printer_status(true, trf("Failed: {0}", &[&e])),
        });
        Ok(())
    }

    // ---------- staff ----------

    fn show_staff(&mut self) -> Res<()> {
        self.people = self.db.lock().users()?;
        let lines = self
            .people
            .iter()
            .map(|u| {
                let role = if u.is_admin() { tr("Administrator") } else { tr("Employee") };
                line(u.id, vec![user_name(&u.name), role, if u.active { tr("Yes") } else { tr("No") }])
            })
            .collect();
        self.set(|s| s.set_staff(list(lines)));
        self.show_skip_login();
        Ok(())
    }

    /// Only possible while the administrator is the only active account;
    /// otherwise every employee would be the administrator.
    pub(super) fn show_skip_login(&self) {
        let wanted = self.setting("skip_login") == "1";
        let others = self.people.iter().any(|u| u.active && !u.is_admin());
        self.set(|s| {
            s.set_skip_login(wanted);
            s.set_has_employees(others);
            s.set_no_login(wanted && !others);
        });
    }

    pub(super) fn save_skip_login(&mut self) -> Res<()> {
        let mut on = false;
        self.set(|s| on = s.get_skip_login());
        self.save_settings(&[("skip_login", if on { "1" } else { "0" })])?;
        self.show_skip_login();
        self.toast(tr("Saved"));
        Ok(())
    }

    pub(super) fn edit_user(&mut self, id: i64) -> Res<()> {
        self.editing = id;
        let u = self.people.iter().find(|u| u.id == id).cloned();
        let existing = u.is_some();
        let u = u.unwrap_or(User { active: true, pincode_length: 4, ..Default::default() });
        let (theme, cursor) = self.preferences(id);
        let no_pin = !self.setting(&format!("user_{id}_no_pin")).is_empty();
        let phone_scan = self.setting(&format!("user_{id}_phone_scan")) == "1";
        self.form(|f| {
            f.set_no_pin(no_pin);
            f.set_phone_scan(phone_scan);
            f.set_theme(theme);
            f.set_cursor(cursor);
            f.set_existing(existing);
            f.set_admin(u.is_admin());
            f.set_name(text(if u.is_admin() { user_name(&u.name) } else { u.name.clone() }));
            f.set_pin("".into());
            f.set_pin_length((u.pincode_length == 6) as i32);
            f.set_active(u.active);
        });
        self.open(Modal::User);
        Ok(())
    }

    pub(super) fn save_user(&mut self) -> Res<()> {
        let mut v = (String::new(), String::new(), 4, true, false);
        self.form(|f| {
            v = (
                f.get_name().trim().to_string(),
                f.get_pin().trim().to_string(),
                if f.get_pin_length() == 1 { 6 } else { 4 },
                f.get_active(),
                f.get_admin(),
            )
        });
        if v.4 {
            // Stored under its Dutch name, shared with the Electron app.
            v.0 = self.people.iter().find(|u| u.id == self.editing).map(|u| u.name.clone()).unwrap_or(v.0);
        }
        if v.0.is_empty() {
            return Err(tr("Enter a name"));
        }
        // "made": got a random PIN nobody knows, because none was chosen.
        let mut no_pin = false;
        self.form(|f| no_pin = f.get_no_pin() && !v.4);
        let key = |id: i64| format!("user_{id}_no_pin");
        let before = self.setting(&key(self.editing)).to_string();
        let mut state = "";
        if no_pin {
            state = if before.is_empty() { "1" } else { &before };
            v.1.clear();
            if self.editing == 0 {
                let mut random = [0u8; 6];
                getrandom::fill(&mut random).map_err(crate::db::e2s)?;
                (v.1, v.2, state) = (random.iter().map(|b| char::from(b'0' + b % 10)).collect(), 6, "made");
            }
        } else if before == "made" && v.1.is_empty() {
            return Err(tr("Enter a PIN"));
        }
        let id = self.db.lock().save_user(self.editing, &v.0, &v.1, v.2, v.3)?;
        if state != before {
            self.save_settings(&[(&key(id), state)])?;
        }
        let mut phone_scan = false;
        self.form(|f| phone_scan = f.get_phone_scan() && !v.4);
        let key = format!("user_{id}_phone_scan");
        if phone_scan != (self.setting(&key) == "1") {
            self.save_settings(&[(&key, if phone_scan { "1" } else { "0" })])?;
        }
        // A phone that may no longer scan loses its connection.
        self.hub.tell_phones("access", serde_json::Value::Null);
        let mut own = (0, 0);
        self.form(|f| own = (f.get_theme(), f.get_cursor()));
        if own != self.preferences(id) {
            let theme = THEMES[own.0.clamp(0, 4) as usize];
            self.save_settings(&[(&format!("user_{id}_theme"), theme), (&format!("user_{id}_cursor"), &own.1.to_string())])?;
            self.apply_preferences();
            self.show_cards();
        }
        self.close_modal();
        self.show_staff()
    }

    pub(super) fn delete_user(&mut self) -> Res<()> {
        let id = self.editing;
        self.ask(&tr("Delete this employee?"), &tr("Delete"), true, move |a| {
            a.db.lock().delete_user(id)?;
            a.hub.tell_phones("access", serde_json::Value::Null);
            a.close_modal();
            a.show_staff()
        });
        Ok(())
    }

    // ---------- shifts and retention ----------

    fn show_shift(&mut self) -> Res<()> {
        self.shift = self.db.lock().open_shift()?;
        let status = match &self.shift {
            None => tr("No active shift"),
            Some(s) => {
                let (when, cash) = (date_time(&s.opened_at), euro(s.opening_cash));
                match s.opened_by.as_deref().filter(|b| !b.is_empty()) {
                    Some(by) => trf("Shift opened on {0} by {1}, starting cash {2}", &[&when, &user_name(by), &cash]),
                    None => trf("Shift opened on {0}, starting cash {1}", &[&when, &cash]),
                }
            }
        };
        self.set(|s| s.set_shift_status(text(status)));
        Ok(())
    }

    pub(super) fn save_opening_cash(&mut self) -> Res<()> {
        let mut on = true;
        self.set(|s| on = s.get_opening_cash());
        self.save_settings(&[("ask_opening_cash", if on { "1" } else { "0" })])?;
        self.toast(tr("Saved"));
        Ok(())
    }

    pub(super) fn save_retention(&mut self) -> Res<()> {
        let mut v = (0, 0);
        self.set(|s| v = (s.get_keep_parked() as usize, s.get_keep_sales() as usize));
        let (parked, sales) = (PARKED_DAYS[v.0.min(6)], SALES_DAYS[v.1.min(6)]);
        let save = move |a: &mut App| {
            a.save_settings(&[("parked_sales_retention_days", parked), ("sales_retention_days", sales)])?;
            a.db.lock().cleanup()?;
            a.toast(tr("Saved"));
            Ok(())
        };
        if sales == "0" || sales == self.setting("sales_retention_days") {
            return save(self);
        }
        let question = trf(
            "Are you sure you want finished sales to be deleted automatically after {0} days? This is permanent and also changes your revenue and VAT reports over that period.",
            &[sales],
        );
        self.ask(&question, &tr("Continue"), true, save);
        Ok(())
    }

    // ---------- backups, export and import ----------

    fn show_backups(&mut self) {
        let lines = self
            .db
            .lock()
            .backups()
            .iter()
            .enumerate()
            .map(|(i, b)| line(i as i64, vec![b.made(), format!("{} KB", b.size.div_ceil(1024))]))
            .collect();
        self.set(|s| s.set_backups(list(lines)));
    }

    pub(super) fn backup_now(&mut self) -> Res<()> {
        self.db.lock().backup()?;
        self.show_backups();
        self.toast(tr("Backup made"));
        Ok(())
    }

    pub(super) fn open_backups(&mut self) -> Res<()> {
        let dir = self.db.lock().backups_dir();
        if self.fake.is_none() {
            std::process::Command::new("explorer.exe").arg(dir).spawn().map_err(crate::db::e2s)?;
        }
        Ok(())
    }

    /// Takes over the data of another file; a copy of the current data is kept.
    pub(super) fn replace_data(&mut self, file: &Path, action: &str) -> Res<()> {
        self.db.lock().replace_with(file, action)?;
        crate::crash::note("import: showing the new data");
        self.restart()?;
        crate::crash::note("import: done");
        self.toast(tr("The data has been loaded"));
        Ok(())
    }

    pub(super) fn restore_backup(&mut self, index: usize) -> Res<()> {
        let Some(b) = self.db.lock().backups().get(index).cloned() else { return Ok(()) };
        let question = trf("Restore this backup?\n\n{0}\n\nEverything that was changed after this backup is lost. You then have to log in again.", &[&b.made()]);
        self.ask(&question, &tr("Restore"), true, move |a| a.replace_data(&b.path, "backup_teruggezet"));
        Ok(())
    }

    fn export_dialog(title: String, name: String) -> FileDialog {
        let today = chrono::Local::now().format("%Y-%m-%d");
        FileDialog { title, name: format!("{name}-{today}.db"), kind: (tr("KassaSystem database"), "db"), save: true }
    }

    pub(super) fn export_data(&mut self) -> Res<()> {
        self.choose_file(Self::export_dialog(tr("Export all data"), "kassasystem-export".into()), |a, path| {
            let Some(path) = path else { return Ok(()) };
            a.db.lock().export_to(&path)?;
            a.toast(tr("All data exported"));
            Ok(())
        })
    }

    pub(super) fn import_file(&mut self, first_run: bool) -> Res<()> {
        let choose = |a: &mut App| {
            let dialog =
                FileDialog { title: tr("Import data"), name: String::new(), kind: (tr("KassaSystem database"), "db"), save: false };
            a.choose_file(dialog, |a, path| match path {
                Some(path) => a.replace_data(&path, "data_geimporteerd"),
                None => Ok(()),
            })
        };
        if first_run {
            return choose(self);
        }
        let question = tr("All current data in the app is replaced by the imported file. You then have to log in again. Continue?");
        self.ask(&question, &tr("Continue"), true, choose);
        Ok(())
    }

    pub(super) fn wipe(&mut self) -> Res<()> {
        let first = tr("WARNING: this permanently deletes ALL data on this register (products, sales, customers, employees, settings and backups). Continue?");
        self.ask(&first, &tr("Continue"), true, |a| {
            let second = tr("Are you really sure? You can save one last backup now, but after that this installation is completely empty. Continue?");
            a.ask(&second, &tr("Continue"), true, |a| {
                a.ask_pin(
                    &tr("Confirm deleting everything"),
                    &tr("Enter the administrator PIN to permanently delete ALL data."),
                    |a, _| {
                        let dialog = Self::export_dialog(tr("Save a last backup before everything is deleted"), "kassasystem-last-backup".into());
                        a.close_modal();
                        a.choose_file(dialog, |a, path| {
                            let Some(path) = path else {
                                a.toast(tr("Cancelled: no backup was saved, so nothing was deleted."));
                                return Ok(());
                            };
                            let mut db = a.db.lock();
                            db.export_to(&path)?;
                            crate::db::check_file(&path)?;
                            let wiped = db.wipe();
                            drop(db);
                            a.restart()?;
                            wiped
                        })
                    },
                );
                Ok(())
            });
            Ok(())
        });
        Ok(())
    }

    // ---------- customer display ----------

    pub(super) fn load_ports(&mut self) {
        let saved = self.setting("customer_display_port").to_string();
        self.ports = vec![String::new()];
        self.ports.extend(if self.fake.is_some() { vec!["COM3".into()] } else { crate::devices::serial_ports() });
        let mut names = vec![tr("None (switched off)")];
        names.extend(self.ports.iter().skip(1).cloned());
        if !self.ports.contains(&saved) {
            names.push(format!("{saved} ({})", tr("not found")));
            self.ports.push(saved.clone());
        }
        let index = self.ports.iter().position(|p| *p == saved).unwrap_or(0);
        self.set(|s| {
            s.set_ports(texts(names));
            s.set_port(index as i32);
        });
    }

    fn chosen_display(&self) -> (String, &'static str) {
        let mut v = (String::new(), BAUDS[2]);
        self.set(|s| {
            v.0 = self.ports.get(s.get_port().max(0) as usize).cloned().unwrap_or_default();
            v.1 = BAUDS[s.get_baud().clamp(0, 3) as usize];
        });
        v
    }

    pub(super) fn save_display(&mut self) -> Res<()> {
        let (port, baud) = self.chosen_display();
        self.save_settings(&[("customer_display_port", &port), ("customer_display_baud", baud)])?;
        self.toast(tr("Customer display settings saved"));
        Ok(())
    }

    fn display_status(&self, bad: bool, message: String) {
        self.set(|s| {
            s.set_display_bad(bad);
            s.set_display_status(text(message));
        });
    }

    pub(super) fn test_display(&mut self) -> Res<()> {
        let (port, baud) = self.chosen_display();
        if port.is_empty() {
            self.display_status(true, tr("Choose a COM port first"));
            return Ok(());
        }
        self.display_status(false, tr("Sending test message..."));
        self.display.test(&port, baud.parse().unwrap_or(9600), |r| {
            on_ui(move |a| match r {
                Ok(()) => a.display_status(false, tr("Test message sent, look at the display")),
                Err(e) => a.display_status(true, trf("Failed: {0}", &[&e])),
            });
        });
        Ok(())
    }

    // ---------- phone app ----------

    /// The address of a page for phones, and its QR code.
    fn phone_link(&self, page: &str, token: &str) -> (String, slint::Image) {
        let port = if self.fake.is_some() { Some(3939) } else { self.port };
        let ip = if self.fake.is_some() { "192.168.1.20".into() } else { crate::server::local_ip().to_string() };
        match port {
            Some(port) => {
                let address = format!("https://{ip}:{port}/{page}?token={token}");
                let qr = qr_image(&address);
                (address, qr)
            }
            None => (tr("Phone server is not running"), slint::Image::default()),
        }
    }

    pub(super) fn open_phone_scanner(&mut self) -> Res<()> {
        let Some(user) = self.user.clone() else { return Ok(()) };
        let token = {
            let db = self.db.lock();
            if !db.may_phone_scan(&user) {
                return Err(tr("The administrator has not allowed this for you"));
            }
            db.scan_token(user.id)?
        };
        let (address, qr) = self.phone_link("scan", &token);
        self.set(|s| {
            s.set_scan_address(text(address));
            s.set_scan_qr(qr);
        });
        self.open(Modal::PhoneScanner);
        Ok(())
    }

    fn show_phone(&mut self) -> Res<()> {
        let token = self.db.lock().sync_token()?;
        let (address, qr) = self.phone_link("", &token);
        self.set(|s| {
            s.set_phone_address(text(address));
            s.set_qr(qr);
        });
        Ok(())
    }

    pub(super) fn save_phone_fields(&mut self) -> Res<()> {
        let mut on = [true; 4];
        self.set(|s| on = [s.get_phone_category(), s.get_phone_stock(), s.get_phone_low_stock(), s.get_phone_supplier()]);
        let keys = ["phone_show_category", "phone_show_stock", "phone_show_low_stock", "phone_show_supplier"];
        let values: Vec<_> = keys.into_iter().zip(on.map(|o| if o { "1" } else { "0" })).collect();
        self.save_settings(&values)?;
        self.hub.tell_phones("fields", serde_json::Value::Null);
        self.toast(tr("Saved"));
        Ok(())
    }

    pub(super) fn new_token(&mut self) -> Res<()> {
        let question = tr("Make a new token? Phones that are already connected have to scan the QR code again.");
        self.ask(&question, &tr("Continue"), false, |a| {
            a.db.lock().new_sync_token()?;
            a.settings = a.db.lock().settings();
            a.hub.tell_phones("access", serde_json::Value::Null);
            a.show_phone()?;
            a.toast(tr("New token made; connect your phones again"));
            Ok(())
        });
        Ok(())
    }

    // ---------- updates ----------

    /// `asked`: somebody pressed the button, so every answer is shown.
    pub(super) fn check_update(&mut self, asked: bool) {
        if asked {
            self.set(|s| s.set_update_status(text(tr("Checking..."))));
        }
        std::thread::spawn(move || {
            let r = crate::update::check();
            on_ui(move |a| a.update_checked(asked, r));
        });
    }

    pub fn update_checked(&mut self, asked: bool, r: Res<Option<Update>>) {
        let status = match &r {
            Ok(Some(u)) => trf("Version {0} is available.", &[&u.version]),
            Ok(None) => tr("You have the latest version."),
            Err(e) => e.clone(),
        };
        if let Ok(Some(u)) = r {
            self.set(|s| s.set_update_version(text(&u.version)));
            self.update = Some(u);
        }
        if asked {
            self.set(|s| s.set_update_status(text(status)));
        }
    }

    pub(super) fn install_update(&mut self) -> Res<()> {
        if !self.cart.is_empty() {
            return Err(tr("Finish or park the current sale first"));
        }
        let Some(update) = self.update.clone() else { return Ok(()) };
        self.set(|s| s.set_busy(text(trf("Downloading version {0}...", &[&update.version]))));
        std::thread::spawn(move || {
            let r = crate::update::install(&update);
            on_ui(move |a| {
                a.set(|s| s.set_busy("".into()));
                let started = r.and_then(|exe| std::process::Command::new(exe).arg("--after-update").spawn().map_err(crate::db::e2s));
                match started {
                    Ok(_) => {
                        let _ = slint::quit_event_loop();
                    }
                    Err(e) => {
                        a.toast(e);
                        a.refocus();
                    }
                }
            });
        });
        Ok(())
    }
}

/// Black on white with whole pixels per module, so every phone can read it.
fn qr_image(content: &str) -> slint::Image {
    const SIZE: usize = 360;
    let Ok(code) = qrcode::QrCode::with_error_correction_level(content, qrcode::EcLevel::M) else { return Default::default() };
    let n = code.width();
    let modules = code.to_colors();
    let scale = SIZE / (n + 4);
    let margin = (SIZE - n * scale) / 2;
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(SIZE as u32, SIZE as u32);
    for (i, p) in buffer.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = ((i % SIZE).wrapping_sub(margin) / scale, (i / SIZE).wrapping_sub(margin) / scale);
        let dark = x < n && y < n && modules[y * n + x] == qrcode::Color::Dark;
        *p = if dark { slint::Rgb8Pixel::new(0, 0, 0) } else { slint::Rgb8Pixel::new(255, 255, 255) };
    }
    slint::Image::from_rgb8(buffer)
}
