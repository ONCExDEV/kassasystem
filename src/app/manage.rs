//! Products, categories, price tags, suppliers, quick buttons, customers and reports.
use super::*;
use crate::calc::parse_amount;
use crate::format::{amount, date_time, euro, number, payment_method, percent, session_status, user_name};
use crate::i18n::trf;
use crate::labels::Label;
use crate::ui::LabelLine;
use serde_json::json;

pub const CATEGORY_COLORS: [&str; 10] =
    ["#2f6fed", "#e5484d", "#f5a623", "#1a9e6e", "#8e5cf6", "#ec4899", "#0ea5b7", "#6b7280", "#d97706", "#16a34a"];

const RATES: [f64; 3] = [21.0, 9.0, 0.0];

fn rate_index(rate: f64) -> i32 {
    RATES.iter().position(|r| *r == rate).map_or(-1, |i| i as i32)
}

/// A number from a form: empty is `None`, nonsense is an error.
fn entered(value: SharedString, problem: &str) -> Res<Option<f64>> {
    match value.trim() {
        "" => Ok(None),
        t => parse_amount(t).map(Some).ok_or_else(|| tr(problem)),
    }
}

impl App {
    pub(super) fn show_manage(&mut self) {
        self.show_products();
        let suppliers =
            self.suppliers.iter().map(|s| line(s.id, vec![s.name.clone(), dash(&s.contact), dash(&s.phone), dash(&s.email)])).collect();
        let quick = self.quick.iter().map(|q| line(q.id, vec![q.label.clone(), percent(q.tax_rate)])).collect();
        self.set(|s| {
            s.set_suppliers(list(suppliers));
            s.set_quick_buttons(list(quick));
        });
    }

    pub(super) fn show_products(&mut self) {
        if !self.categories.iter().any(|c| c.id == self.manage_category) {
            self.manage_category = -1;
        }
        let lines = self
            .products
            .iter()
            .filter(|p| (self.manage_category == -1 || p.category_id == Some(self.manage_category)) && p.matches(&self.product_search))
            .map(|p| {
                let category = self.categories.iter().find(|c| Some(c.id) == p.category_id).map_or("-".into(), |c| c.name.clone());
                let low = p.is_low() || p.sold_out();
                let stock = match (p.track_stock != 0, low) {
                    (false, _) => "-".into(),
                    (true, false) => number(p.stock),
                    (true, true) => format!("{} !", number(p.stock)),
                };
                let mut l = line(p.id, vec![p.name.clone(), category, euro(p.price), percent(p.tax_rate), dash(&p.barcode), stock]);
                l.alert = if low { 5 } else { -1 };
                l
            })
            .collect();
        let category = self.manage_category as i32;
        self.set(|s| {
            s.set_category(category);
            s.set_products(list(lines));
        });
    }

    fn form_name(&self) -> Res<String> {
        let mut name = SharedString::new();
        self.form(|f| name = f.get_name());
        filled(name).ok_or_else(|| tr("Enter a name"))
    }

    // ---------- categories ----------

    pub(super) fn edit_category(&mut self, id: i64) -> Res<()> {
        self.editing = id;
        let current = self.categories.iter().find(|c| c.id == id).cloned();
        let mut colors: Vec<String> = CATEGORY_COLORS.map(String::from).to_vec();
        let chosen = match &current {
            Some(c) => c.color.to_lowercase(),
            None => colors[self.categories.len() % colors.len()].clone(),
        };
        // A colour that is not in the list (other version of the app) stays available.
        if !colors.contains(&chosen) {
            colors.pop();
            colors.push(chosen.clone());
        }
        let index = colors.iter().position(|c| *c == chosen).unwrap_or(0);
        self.form(|f| {
            f.set_existing(current.is_some());
            f.set_name(text(current.as_ref().map(|c| c.name.as_str()).unwrap_or("")));
            f.set_colors(list(colors.iter().map(|c| color(c)).collect()));
            f.set_color(index as i32);
        });
        self.open(Modal::Category);
        Ok(())
    }

    pub(super) fn save_category(&mut self) -> Res<()> {
        let name = self.form_name()?;
        let mut hex = String::new();
        self.form(|f| {
            let c = f.get_colors().row_data(f.get_color().max(0) as usize).unwrap_or(color(CATEGORY_COLORS[0]));
            hex = format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue());
        });
        self.db.lock().save_category(self.editing, &name, &hex)?;
        self.categories_changed()
    }

    fn categories_changed(&mut self) -> Res<()> {
        self.load_catalog()?;
        self.show_chips();
        self.show_cards();
        self.show_manage();
        self.hub.tell_phones("categories", json!({}));
        self.close_modal();
        Ok(())
    }

    pub(super) fn delete_category(&mut self) -> Res<()> {
        let id = self.editing;
        self.ask(
            &tr("Delete this category? Its products stay, but without a category."),
            &tr("Delete"),
            true,
            move |a| {
                a.db.lock().delete_category(id)?;
                a.categories_changed()
            },
        );
        Ok(())
    }

    // ---------- products ----------

    pub(super) fn edit_product(&mut self, id: i64) -> Res<()> {
        self.editing = id;
        let p = self.products.iter().find(|p| p.id == id).cloned();
        let existing = p.is_some();
        let filter = (self.manage_category != -1).then_some(self.manage_category);
        let p = p.unwrap_or(Product { tax_rate: 21.0, category_id: filter, active: 1, ..Default::default() });
        self.editing_tax = p.tax_rate;
        let place = |id: Option<i64>, ids: Vec<i64>| ids.iter().position(|i| Some(*i) == id).map_or(0, |i| i as i32 + 1);
        let category = place(p.category_id, self.categories.iter().map(|c| c.id).collect());
        let supplier = place(p.supplier_id, self.suppliers.iter().map(|s| s.id).collect());
        let categories = texts(std::iter::once(tr("No category")).chain(self.categories.iter().map(|c| c.name.clone())));
        let suppliers = texts(std::iter::once(tr("None")).chain(self.suppliers.iter().map(|s| s.name.clone())));
        self.form(|f| {
            f.set_existing(existing);
            f.set_name(text(&p.name));
            f.set_price(text(if existing { amount(p.price) } else { String::new() }));
            f.set_tax(rate_index(p.tax_rate));
            f.set_categories(categories);
            f.set_category(category);
            f.set_barcode(text(p.barcode.as_deref().unwrap_or("")));
            f.set_track(p.track_stock != 0);
            f.set_stock(text(number(p.stock)));
            f.set_suppliers(suppliers);
            f.set_supplier(supplier);
            f.set_low(text(p.low_stock_threshold.map(number).unwrap_or_default()));
        });
        self.open(Modal::Product);
        Ok(())
    }

    pub(super) fn save_product(&mut self) -> Res<()> {
        let name = self.form_name()?;
        let old = self.products.iter().find(|p| p.id == self.editing).cloned();
        let mut made = Err(String::new());
        self.form(|f| {
            made = (|| {
                let price = entered(f.get_price(), "Enter a valid price")?.unwrap_or(0.0);
                if price < 0.0 {
                    return Err(tr("Enter a valid price"));
                }
                let pick = |i: i32, ids: Vec<i64>| (i > 0).then(|| ids.get(i as usize - 1).copied()).flatten();
                Ok(Product {
                    id: self.editing,
                    name,
                    category_id: pick(f.get_category(), self.categories.iter().map(|c| c.id).collect()),
                    price,
                    tax_rate: RATES.get(f.get_tax() as usize).copied().unwrap_or(self.editing_tax),
                    barcode: filled(f.get_barcode()),
                    stock: entered(f.get_stock(), "Enter a valid stock")?.unwrap_or(0.0),
                    track_stock: f.get_track() as i64,
                    active: 1,
                    color: old.and_then(|p| p.color),
                    supplier_id: pick(f.get_supplier(), self.suppliers.iter().map(|s| s.id).collect()),
                    low_stock_threshold: entered(f.get_low(), "Enter a valid stock")?,
                })
            })();
        });
        let saved = self.db.lock().save_product(&made?)?;
        self.close_modal();
        self.products_changed(json!(saved))
    }

    pub(super) fn delete_product(&mut self) -> Res<()> {
        let id = self.editing;
        self.ask(&tr("Delete this product?"), &tr("Delete"), true, move |a| {
            a.db.lock().delete_product(id)?;
            a.close_modal();
            a.products_changed(json!({ "deletedId": id }))
        });
        Ok(())
    }

    pub(super) fn generate_barcode(&mut self) -> Res<()> {
        loop {
            let mut random = [0u8; 10];
            getrandom::fill(&mut random).map_err(crate::db::e2s)?;
            let code = crate::calc::generate_ean13(random);
            if self.db.lock().product_by_barcode(&code)?.is_none() {
                self.form(|f| f.set_barcode(text(code)));
                return Ok(());
            }
        }
    }

    pub(super) fn open_stock(&mut self) -> Res<()> {
        let Some(p) = self.products.iter().find(|p| p.id == self.editing) else { return Ok(()) };
        let info = trf("Current stock: {0}", &[&number(p.stock)]);
        self.form(|f| {
            f.set_info(text(info));
            f.set_amount("".into());
            f.set_reason(0);
        });
        self.open(Modal::Stock);
        Ok(())
    }

    pub(super) fn save_stock(&mut self) -> Res<()> {
        let change = self.form_amount()?;
        if change == 0.0 {
            return Err(tr("Enter a change"));
        }
        let mut reason = 0;
        self.form(|f| reason = f.get_reason() as usize);
        let reason = ["inkoop", "correctie", "breuk", "anders"][reason.min(3)];
        self.db.lock().change_stock(self.editing, change, reason, self.user_name().as_deref())?;
        self.open(Modal::None);
        self.refocus();
        let id = self.editing;
        let product = self.db.lock().product(id)?;
        self.products_changed(json!(product))?;
        self.toast(tr("Stock updated"));
        Ok(())
    }

    // ---------- suppliers and quick buttons ----------

    pub(super) fn edit_supplier(&mut self, id: i64) -> Res<()> {
        self.editing = id;
        let s = self.suppliers.iter().find(|s| s.id == id).cloned();
        let existing = s.is_some();
        let s = s.unwrap_or_default();
        self.form(|f| {
            f.set_existing(existing);
            f.set_name(text(&s.name));
            f.set_contact(text(s.contact.unwrap_or_default()));
            f.set_phone(text(s.phone.unwrap_or_default()));
            f.set_email(text(s.email.unwrap_or_default()));
        });
        self.open(Modal::Supplier);
        Ok(())
    }

    pub(super) fn save_supplier(&mut self) -> Res<()> {
        let mut s = Supplier { id: self.editing, name: self.form_name()?, ..Default::default() };
        self.form(|f| {
            s.contact = filled(f.get_contact());
            s.phone = filled(f.get_phone());
            s.email = filled(f.get_email());
        });
        self.db.lock().save_supplier(&s)?;
        self.manage_changed("suppliers")
    }

    fn manage_changed(&mut self, kind: &str) -> Res<()> {
        self.load_catalog()?;
        self.show_manage();
        self.show_cards();
        self.close_modal();
        self.hub.tell_phones(kind, json!({}));
        Ok(())
    }

    pub(super) fn delete_supplier(&mut self) -> Res<()> {
        let id = self.editing;
        self.ask(&tr("Delete this supplier?"), &tr("Delete"), true, move |a| {
            a.db.lock().delete_supplier(id)?;
            a.manage_changed("suppliers")
        });
        Ok(())
    }

    pub(super) fn edit_quick(&mut self, id: i64) -> Res<()> {
        self.editing = id;
        let q = self.quick.iter().find(|q| q.id == id).cloned();
        let existing = q.is_some();
        let q = q.unwrap_or(QuickButton { tax_rate: 21.0, ..Default::default() });
        self.editing_tax = q.tax_rate;
        self.form(|f| {
            f.set_existing(existing);
            f.set_name(text(&q.label));
            f.set_tax(rate_index(q.tax_rate));
        });
        self.open(Modal::Quick);
        Ok(())
    }

    pub(super) fn save_quick(&mut self) -> Res<()> {
        let label = self.form_name().map_err(|_| tr("Enter a label"))?;
        let mut tax = 0;
        self.form(|f| tax = f.get_tax());
        let tax_rate = RATES.get(tax as usize).copied().unwrap_or(self.editing_tax);
        self.db.lock().save_quick_button(&QuickButton { id: self.editing, label, tax_rate })?;
        self.manage_changed("quickButtons")
    }

    pub(super) fn delete_quick(&mut self) -> Res<()> {
        let id = self.editing;
        self.ask(&tr("Delete this quick button?"), &tr("Delete"), true, move |a| {
            a.db.lock().delete_quick_button(id)?;
            a.manage_changed("quickButtons")
        });
        Ok(())
    }

    // ---------- scan sessions and price tags ----------

    pub(super) fn show_sessions(&mut self) -> Res<()> {
        let sessions = self.db.lock().sessions()?;
        let lines = sessions
            .iter()
            .filter(|s| s.name.to_lowercase().contains(&self.session_search))
            .map(|s| line(s.id, vec![s.name.clone(), session_status(&s.status), s.product_count.to_string(), date_time(&s.created_at)]))
            .collect();
        self.set(|s| s.set_sessions(list(lines)));
        Ok(())
    }

    pub(super) fn delete_session(&mut self, id: i64) -> Res<()> {
        let Some(s) = self.db.lock().session(id)? else { return self.show_sessions() };
        let question = trf(
            "Delete session \"{0}\"? This removes the link with {1} product(s) in this session; the products themselves stay.",
            &[&s.name, &s.product_count.to_string()],
        );
        self.ask(&question, &tr("Delete"), true, move |a| {
            a.ask(&tr("This cannot be undone. Are you sure?"), &tr("Delete"), true, move |a| {
                a.db.lock().delete_session(id)?;
                a.hub.tell_phones("scanSessions", json!({ "deletedId": id }));
                a.show_sessions()
            });
            Ok(())
        });
        Ok(())
    }

    /// `session` scrolls to that session; 0 starts at the top.
    pub(super) fn open_labels(&mut self, session: i64) -> Res<()> {
        self.labels = Labels::default();
        self.form(|f| {
            f.set_format(0);
            f.set_search("".into());
            f.set_info("".into());
        });
        self.show_labels()?;
        let target = self.labels.lines.iter().position(|l| session != 0 && l.0 == 0 && l.1 == session);
        self.set(|s| s.set_labels_scroll_to(target.map_or(-1, |i| i as i32)));
        self.open(Modal::Labels);
        Ok(())
    }

    /// Sessions with their products first, then all products in no session.
    pub(super) fn show_labels(&mut self) -> Res<()> {
        let mut search = SharedString::new();
        self.form(|f| search = f.get_search());
        let search = search.trim().to_string();
        let sessions: Vec<_> = {
            let db = self.db.lock();
            db.sessions()?.into_iter().map(|s| db.session_product_ids(s.id).map(|ids| (s, ids))).collect::<Res<_>>()?
        };
        let placed: HashSet<i64> = sessions.iter().flat_map(|(_, ids)| ids.iter().copied()).collect();
        let mut keys = vec![];
        let mut lines = vec![];
        let product_line = |labels: &Labels, group: i64, p: &Product| {
            let quantity = labels.checked.get(&(group, p.id));
            LabelLine {
                kind: 1,
                group: group as i32,
                title: text(&p.name),
                sub: text(euro(p.price)),
                checked: quantity.is_some(),
                enabled: true,
                folded: false,
                quantity: text(quantity.map_or("1", |q| q.as_str())),
            }
        };
        for (s, ids) in &sessions {
            let mut members: Vec<&Product> = self.products.iter().filter(|p| ids.contains(&p.id)).collect();
            // In the order in which they were scanned.
            members.sort_by_key(|p| ids.iter().position(|i| *i == p.id));
            let folded = self.labels.folded.contains(&s.id);
            let all = !members.is_empty() && members.iter().all(|p| self.labels.checked.contains_key(&(s.id, p.id)));
            keys.push((0, s.id, 0));
            lines.push(LabelLine {
                kind: 0,
                group: s.id as i32,
                title: text(&s.name),
                sub: text(format!("{}, {}", session_status(&s.status), members.len())),
                checked: all,
                enabled: !members.is_empty(),
                folded,
                quantity: "".into(),
            });
            if folded {
                continue;
            }
            if members.is_empty() {
                keys.push((3, s.id, 0));
                lines.push(LabelLine { kind: 3, group: s.id as i32, title: text(tr("No products in this session yet")), ..Default::default() });
            }
            for p in members.into_iter().filter(|p| p.matches(&search)) {
                keys.push((1, s.id, p.id));
                lines.push(product_line(&self.labels, s.id, p));
            }
        }
        if !sessions.is_empty() {
            keys.push((2, 0, 0));
            lines.push(LabelLine { kind: 2, title: text(tr("All products")), ..Default::default() });
        }
        for p in self.products.iter().filter(|p| p.active != 0 && !placed.contains(&p.id) && p.matches(&search)) {
            keys.push((1, 0, p.id));
            lines.push(product_line(&self.labels, 0, p));
        }
        self.labels.lines = keys;
        // Change lines in place where possible, so the scroll position stays.
        self.set(|s| {
            let old = s.get_labels();
            if old.row_count() == lines.len() {
                for (i, l) in lines.into_iter().enumerate() {
                    if old.row_data(i).as_ref() != Some(&l) {
                        old.set_row_data(i, l);
                    }
                }
            } else {
                s.set_labels(list(lines));
            }
        });
        Ok(())
    }

    pub(super) fn check_labels(&mut self, on: bool) -> Res<()> {
        self.form(|f| f.set_info("".into()));
        if on {
            for (kind, group, id) in self.labels.lines.clone() {
                if kind == 1 {
                    self.labels.checked.entry((group, id)).or_insert("1".into());
                }
            }
        } else {
            self.labels.checked.clear();
        }
        self.show_labels()
    }

    pub(super) fn click_label(&mut self, index: usize) -> Res<()> {
        self.form(|f| f.set_info("".into()));
        match self.labels.lines.get(index).copied() {
            Some((0, group, _)) => {
                let members: Vec<_> = self.db.lock().session_product_ids(group)?.into_iter().map(|id| (group, id)).collect();
                let all = members.iter().all(|k| self.labels.checked.contains_key(k));
                for k in members {
                    if all {
                        self.labels.checked.remove(&k);
                    } else {
                        self.labels.checked.entry(k).or_insert("1".into());
                    }
                }
            }
            Some((1, group, id)) => {
                if self.labels.checked.remove(&(group, id)).is_none() {
                    self.labels.checked.insert((group, id), "1".into());
                }
            }
            _ => return Ok(()),
        }
        self.show_labels()
    }

    pub(super) fn fold_label(&mut self, index: usize) -> Res<()> {
        if let Some((0, group, _)) = self.labels.lines.get(index) {
            if !self.labels.folded.remove(group) {
                self.labels.folded.insert(*group);
            }
        }
        self.show_labels()
    }

    pub(super) fn label_quantity(&mut self, index: usize, value: &str) -> Res<()> {
        if let Some((1, group, id)) = self.labels.lines.get(index) {
            if let Some(q) = self.labels.checked.get_mut(&(*group, *id)) {
                *q = value.to_string();
                self.set(|s| {
                    let lines = s.get_labels();
                    if let Some(mut l) = lines.row_data(index) {
                        l.quantity = text(value);
                        lines.set_row_data(index, l);
                    }
                });
            }
        }
        Ok(())
    }

    /// Dragged from one line to another: into a session, or out of it.
    pub(super) fn drop_labels(&mut self, from: usize, to: usize) -> Res<()> {
        let Some((1, group, id)) = self.labels.lines.get(from).copied() else { return Ok(()) };
        let target = self.labels.lines.get(to).map_or(0, |l| l.1);
        let mut moving: Vec<(i64, i64)> = if self.labels.checked.contains_key(&(group, id)) {
            let checked = &self.labels.checked;
            self.labels.lines.iter().filter(|l| l.0 == 1 && checked.contains_key(&(l.1, l.2))).map(|l| (l.1, l.2)).collect()
        } else {
            vec![(group, id)]
        };
        moving.retain(|(g, _)| *g != target);
        if moving.is_empty() {
            return Ok(());
        }
        {
            let db = self.db.lock();
            if target != 0 {
                db.session_add(target, &moving.iter().map(|m| m.1).collect::<Vec<_>>())?;
            }
            for (g, id) in moving.iter().filter(|m| m.0 != 0) {
                db.session_remove(*g, &[*id])?;
            }
        }
        // A tick moves along with its product.
        for (g, id) in &moving {
            if let Some(q) = self.labels.checked.remove(&(*g, *id)) {
                self.labels.checked.insert((target, *id), q);
            }
        }
        let count = moving.len().to_string();
        let message = match self.db.lock().session(target)? {
            Some(s) => trf("{0} product(s) moved to {1}", &[&count, &s.name]),
            None => trf("{0} product(s) removed from the session", &[&count]),
        };
        self.toast(message);
        self.hub.tell_phones("scanSessions", json!({ "touchedSessionId": target }));
        self.show_labels()
    }

    pub(super) fn make_labels(&mut self) -> Res<()> {
        // Once per product, also when it is in several sessions.
        let mut done = HashSet::new();
        let mut tags = vec![];
        for (kind, group, id) in &self.labels.lines {
            let Some(quantity) = self.labels.checked.get(&(*group, *id)).filter(|_| *kind == 1) else { continue };
            if let Some(p) = self.products.iter().find(|p| p.id == *id).filter(|_| done.insert(*id)) {
                let copies = quantity.parse().unwrap_or(1).max(1);
                tags.push(Label { name: p.name.clone(), price: p.price, barcode: p.barcode.clone(), copies });
            }
        }
        if tags.is_empty() {
            self.form(|f| f.set_info(text(tr("Select at least 1 product"))));
            return Ok(());
        }
        let mut format = 0;
        self.form(|f| {
            f.set_info("".into());
            format = f.get_format().max(0) as usize;
        });
        let dialog = FileDialog {
            title: tr("Save price tags"),
            name: format!("{}-{}.pdf", tr("price-tags"), chrono::Local::now().format("%Y-%m-%d")),
            kind: ("PDF".into(), "pdf"),
            save: true,
        };
        self.choose_file(dialog, move |a, path| {
            let Some(path) = path else { return Ok(()) };
            std::fs::write(&path, crate::labels::pdf(&tags, format)).map_err(crate::db::e2s)?;
            a.close_modal();
            a.toast(trf("Saved: {0}", &[&path.to_string_lossy()]));
            Ok(())
        })
    }

    // ---------- customers ----------

    pub(super) fn show_customers(&mut self) {
        let term = &self.customer_search;
        let has = |v: &Option<String>| v.as_deref().unwrap_or("").to_lowercase().contains(term);
        let lines = self
            .customers
            .iter()
            .filter(|c| c.name.to_lowercase().contains(term) || has(&c.email) || has(&c.phone))
            .map(|c| line(c.id, vec![c.name.clone(), dash(&c.email), dash(&c.phone), dash(&c.address)]))
            .collect();
        self.set(|s| s.set_customers(list(lines)));
    }

    pub(super) fn edit_customer(&mut self, id: i64) -> Res<()> {
        self.editing = id;
        let c = self.customers.iter().find(|c| c.id == id).cloned();
        let existing = c.is_some();
        let c = c.unwrap_or_default();
        self.form(|f| {
            f.set_existing(existing);
            f.set_name(text(&c.name));
            f.set_email(text(c.email.unwrap_or_default()));
            f.set_phone(text(c.phone.unwrap_or_default()));
            f.set_address(text(c.address.unwrap_or_default()));
            f.set_notes(text(c.notes.unwrap_or_default()));
        });
        self.open(Modal::Customer);
        Ok(())
    }

    pub(super) fn save_customer(&mut self) -> Res<()> {
        let mut c = Customer { id: self.editing, name: self.form_name()?, ..Default::default() };
        self.form(|f| {
            c.email = filled(f.get_email());
            c.phone = filled(f.get_phone());
            c.address = filled(f.get_address());
            c.notes = filled(f.get_notes());
        });
        self.db.lock().save_customer(&c)?;
        self.customers_changed()
    }

    fn customers_changed(&mut self) -> Res<()> {
        self.customers = self.db.lock().customers()?;
        self.show_customers();
        self.close_modal();
        Ok(())
    }

    pub(super) fn delete_customer(&mut self) -> Res<()> {
        let id = self.editing;
        self.ask(&tr("Delete this customer?"), &tr("Delete"), true, move |a| {
            a.db.lock().delete_customer(id)?;
            a.customers_changed()
        });
        Ok(())
    }

    // ---------- reports ----------

    /// Dates and employee chosen on the page.
    fn report_choice(&mut self) -> Res<(String, String, Option<String>)> {
        let users = self.db.lock().users()?;
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let names = texts(std::iter::once(tr("All employees")).chain(users.iter().map(|u| user_name(&u.name))));
        let mut choice = Default::default();
        self.set(|s| {
            if s.get_report_from().is_empty() {
                s.set_report_from(text(&today));
            }
            if s.get_report_to().is_empty() {
                s.set_report_to(text(&today));
            }
            s.set_report_users(names);
            if s.get_report_user() as usize > users.len() {
                s.set_report_user(0);
            }
            let user = s.get_report_user();
            let user = (user > 0).then(|| users[user as usize - 1].name.clone());
            choice = (s.get_report_from().to_string(), s.get_report_to().to_string(), user);
        });
        Ok(choice)
    }

    pub(super) fn load_report(&mut self) -> Res<()> {
        let (from, to, user) = self.report_choice()?;
        let r = self.db.lock().report(&from, &to, user.as_deref())?;
        let one_day = from == to;
        let vat = r.vat.iter().map(|(rate, revenue, vat)| line(0, vec![percent(*rate), euro(*revenue), euro(*vat)])).collect();
        let staff = r.employees.iter().map(|(name, n, v)| line(0, vec![user_name(name), n.to_string(), euro(*v)])).collect();
        let products = r.products.iter().map(|(name, n, v)| line(0, vec![name.clone(), number(*n), euro(*v)])).collect();
        let sales = r
            .sales
            .iter()
            .map(|s| {
                let time = match crate::format::parse_datetime(&s.created_at) {
                    Some(d) => d.format(if one_day { "%H:%M:%S" } else { "%d-%m %H:%M" }).to_string(),
                    None => s.created_at.clone(),
                };
                let mut method = payment_method(&s.payment_method);
                if s.refund_of_sale_id.is_some() {
                    method += &format!(" ({})", tr("refund"));
                } else if s.is_invoice {
                    method += &format!(" ({})", tr("invoice"));
                }
                line(s.id, vec![time, s.user_name.as_deref().map_or("-".into(), user_name), method, euro(s.total)])
            })
            .collect();
        self.set(|s| {
            s.set_revenue(text(euro(r.revenue)));
            s.set_sale_count(text(r.count.to_string()));
            s.set_discounts(text(euro(r.discount)));
            s.set_report_vat(list(vat));
            s.set_report_staff(list(staff));
            s.set_report_products(list(products));
            s.set_report_sales(list(sales));
        });
        Ok(())
    }

    pub(super) fn export_csv(&mut self) -> Res<()> {
        let (from, to, _) = self.report_choice()?;
        let csv = self.db.lock().report_csv(&from, &to)?;
        let dialog = FileDialog {
            title: tr("Export sales"),
            name: format!("{}-{from}-{to}.csv", tr("sales")),
            kind: ("CSV".into(), "csv"),
            save: true,
        };
        self.choose_file(dialog, move |a, path| {
            let Some(path) = path else { return Ok(()) };
            std::fs::write(&path, csv).map_err(crate::db::e2s)?;
            a.toast(tr("CSV exported"));
            Ok(())
        })
    }

    pub(super) fn reset_reports(&mut self) -> Res<()> {
        let first = tr("All receipts, invoices and report figures are permanently deleted. A backup is made first, which you can restore later. Continue?");
        self.ask(&first, &tr("Continue"), true, |a| {
            let second = tr("Are you sure? Inside the app this can only be undone by restoring that backup.");
            a.ask(&second, &tr("Continue"), true, |a| {
                a.ask_pin(
                    &tr("Confirm resetting the reports"),
                    &tr("Enter the administrator PIN to delete the whole sales history."),
                    |a, _| {
                        let user = a.user_name();
                        a.db.lock().reset_reports(user.as_deref())?;
                        a.close_modal();
                        a.load_report()?;
                        a.toast(tr("Reports reset; a backup was made first"));
                        Ok(())
                    },
                );
                Ok(())
            });
            Ok(())
        });
        Ok(())
    }
}
