//! Database file: opening, migrating, settings, backups, import and export.
//!
//! The file is interchangeable with the Electron app, so tables, columns and
//! stored values must not change, and the journal mode must never be WAL.
use crate::i18n::{tr, trf};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Row};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

pub type Res<T> = Result<T, String>;

pub fn e2s<E: std::fmt::Display>(e: E) -> String {
    let s = e.to_string();
    if s.contains("UNIQUE") && s.contains("barcode") {
        return tr("Another product already uses this barcode");
    }
    s
}

pub struct Db {
    conn: Option<Connection>,
    pub dir: PathBuf,
}

/// Shared by the interface and the phone server.
#[derive(Clone)]
pub struct SharedDb(Arc<Mutex<Db>>);

impl SharedDb {
    pub fn new(db: Db) -> Self {
        SharedDb(Arc::new(Mutex::new(db)))
    }
    pub fn lock(&self) -> MutexGuard<'_, Db> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

const SCHEMA: &str = include_str!("schema.sql");
const KEEP_BACKUPS: usize = 3;

/// Columns added to the original app over time.
const COLUMNS: &[(&str, &str, &str)] = &[
    ("sales", "amount_cash", "REAL"),
    ("sales", "amount_pin", "REAL"),
    ("sales", "user_name", "TEXT"),
    ("sales", "shift_id", "INTEGER"),
    ("sales", "customer_id", "INTEGER"),
    ("sales", "discount_total", "REAL NOT NULL DEFAULT 0"),
    ("sales", "refund_of_sale_id", "INTEGER"),
    ("sales", "voided", "INTEGER NOT NULL DEFAULT 0"),
    ("sales", "is_invoice", "INTEGER NOT NULL DEFAULT 0"),
    ("sales", "doc_number", "TEXT"),
    ("sale_items", "discount_amount", "REAL NOT NULL DEFAULT 0"),
    ("products", "supplier_id", "INTEGER"),
    ("products", "low_stock_threshold", "REAL"),
    ("users", "pincode_length", "INTEGER NOT NULL DEFAULT 4"),
];

fn prepare(path: &Path) -> Res<Connection> {
    let conn = Connection::open(path).map_err(e2s)?;
    // Foreign keys stay off, exactly like the original: old databases contain
    // references to deleted rows. Deletes clean up their links themselves.
    conn.execute_batch("PRAGMA busy_timeout=3000; PRAGMA foreign_keys=OFF; PRAGMA synchronous=FULL;").map_err(e2s)?;
    conn.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get::<_, String>(0)).map_err(e2s)?;
    conn.execute_batch(SCHEMA).map_err(e2s)?;
    for (table, column, definition) in COLUMNS {
        let exists = conn
            .query_row("SELECT 1 FROM pragma_table_info(?) WHERE name = ?", [table, column], |_| Ok(()))
            .optional()
            .map_err(e2s)?
            .is_some();
        if !exists {
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {definition}")).map_err(e2s)?;
        }
    }
    // Accounts from before this column existed may have another PIN length.
    conn.execute("UPDATE users SET pincode_length = LENGTH(pincode) WHERE pincode_length != LENGTH(pincode)", [])
        .map_err(e2s)?;
    Ok(conn)
}

impl Db {
    pub fn open(dir: &Path) -> Res<Db> {
        fs::create_dir_all(dir).map_err(e2s)?;
        let conn = prepare(&dir.join("kassa.db"))?;
        Ok(Db { conn: Some(conn), dir: dir.to_path_buf() })
    }

    pub fn conn(&self) -> &Connection {
        self.conn.as_ref().expect("database is open")
    }

    pub fn file(&self) -> PathBuf {
        self.dir.join("kassa.db")
    }

    pub fn transaction<T>(&self, f: impl FnOnce(&Connection) -> Res<T>) -> Res<T> {
        let tx = self.conn().unchecked_transaction().map_err(e2s)?;
        let out = f(&tx)?;
        tx.commit().map_err(e2s)?;
        Ok(out)
    }

    pub fn all<T>(&self, sql: &str, p: impl rusqlite::Params, f: impl FnMut(&Row) -> rusqlite::Result<T>) -> Res<Vec<T>> {
        let mut stmt = self.conn().prepare(sql).map_err(e2s)?;
        let rows = stmt.query_map(p, f).map_err(e2s)?;
        rows.collect::<Result<_, _>>().map_err(e2s)
    }

    pub fn one<T>(&self, sql: &str, p: impl rusqlite::Params, f: impl FnOnce(&Row) -> rusqlite::Result<T>) -> Res<Option<T>> {
        self.conn().query_row(sql, p, f).optional().map_err(e2s)
    }

    // ---------- settings ----------

    pub fn settings(&self) -> HashMap<String, String> {
        self.all("SELECT key, COALESCE(value, '') FROM settings", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap_or_default()
            .into_iter()
            .collect()
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.one("SELECT value FROM settings WHERE key = ?", [key], |r| r.get::<_, Option<String>>(0)).ok().flatten().flatten()
    }

    pub fn save_settings(&self, values: &[(&str, &str)]) -> Res<()> {
        self.transaction(|c| {
            for (k, v) in values {
                c.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
                    [k, v],
                )
                .map_err(e2s)?;
            }
            Ok(())
        })
    }

    pub fn audit(&self, user: Option<&str>, action: &str, details: Value) {
        let details = if details.is_null() { None } else { Some(details.to_string()) };
        let r = self
            .conn()
            .execute("INSERT INTO audit_log (user_name, action, details) VALUES (?, ?, ?)", params![user, action, details]);
        if let Err(e) = r {
            eprintln!("audit log: {e}");
        }
    }

    // ---------- backups ----------

    pub fn backups_dir(&self) -> PathBuf {
        let d = self.dir.join("backups");
        let _ = fs::create_dir_all(&d);
        d
    }

    pub fn backup(&self) -> Res<PathBuf> {
        let dir = self.backups_dir();
        let stamp = chrono::Utc::now().format("%Y-%m-%dT%H-%M-%S-%3fZ");
        let dest = dir.join(format!("kassa-{stamp}.db"));
        fs::copy(self.file(), &dest).map_err(e2s)?;
        let mut files = self.backups().into_iter().map(|b| b.path).collect::<Vec<_>>();
        while files.len() > KEEP_BACKUPS {
            if let Some(oldest) = files.pop() {
                let _ = fs::remove_file(oldest);
            }
        }
        Ok(dest)
    }

    /// Newest first.
    pub fn backups(&self) -> Vec<Backup> {
        let mut list: Vec<Backup> = fs::read_dir(self.backups_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                (name.starts_with("kassa-") && name.ends_with(".db")).then(|| Backup {
                    size: e.metadata().map(|m| m.len()).unwrap_or(0),
                    path: e.path(),
                    name,
                })
            })
            .collect();
        list.sort_by(|a, b| b.name.cmp(&a.name));
        list
    }

    pub fn export_to(&self, dest: &Path) -> Res<()> {
        if fs::canonicalize(dest).ok().is_some_and(|d| Some(d) == fs::canonicalize(self.file()).ok()) {
            return Err(tr("This is the database the app is using. Choose another file."));
        }
        fs::copy(self.file(), dest).map_err(e2s)?;
        self.audit(None, "data_geexporteerd", json!({ "file": dest.to_string_lossy() }));
        Ok(())
    }

    /// Replaces everything by the given file. The current data is kept aside
    /// and put back if the new file turns out to be unusable.
    pub fn replace_with(&mut self, source: &Path, action: &str) -> Res<()> {
        crate::crash::note(&format!("import: checking {} ({} bytes)", source.display(), fs::metadata(source).map_or(0, |m| m.len())));
        check_file(source)?;
        crate::crash::note("import: file is fine, copying");
        let language = self.setting("language");
        self.audit(None, action, json!({ "file": source.to_string_lossy() }));
        let file = self.file();
        let incoming = self.dir.join("kassa-incoming.db");
        let previous = self.dir.join("kassa-before-import.db");
        fs::copy(source, &incoming).map_err(e2s)?;
        self.conn = None;
        let _ = fs::remove_file(&previous);
        let result = fs::rename(&file, &previous)
            .map_err(e2s)
            .and_then(|_| fs::rename(&incoming, &file).map_err(e2s))
            .and_then(|_| prepare(&file));
        crate::crash::note(&format!("import: replaced, {}", if result.is_ok() { "ok" } else { "failed" }));
        match result {
            Ok(conn) => {
                self.conn = Some(conn);
                // A file from the Electron app has no language: keep ours.
                if let (None, Some(l)) = (self.setting("language"), language) {
                    let _ = self.save_settings(&[("language", &l)]);
                }
                Ok(())
            }
            Err(e) => {
                if previous.exists() {
                    let _ = fs::remove_file(&file);
                    let _ = fs::rename(&previous, &file);
                }
                let _ = fs::remove_file(&incoming);
                self.conn = Some(prepare(&file)?);
                Err(e)
            }
        }
    }

    /// Factory reset. The caller has already saved a last export.
    pub fn wipe(&mut self) -> Res<()> {
        self.conn = None;
        let result = (|| {
            for f in ["kassa.db", "kassa-before-import.db", "kassa-incoming.db"] {
                let p = self.dir.join(f);
                if p.exists() {
                    fs::remove_file(p).map_err(e2s)?;
                }
            }
            for d in ["backups", "mobile-cert"] {
                let p = self.dir.join(d);
                if p.exists() {
                    fs::remove_dir_all(p).map_err(e2s)?;
                }
            }
            Ok(())
        })();
        self.conn = Some(prepare(&self.file())?);
        result
    }

    /// Removes expired parked receipts and (only if configured) old sales.
    pub fn cleanup(&self) -> Res<(usize, usize)> {
        let days = |key| self.setting(key).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        const OLD: &str = "created_at < datetime('now', 'localtime', '-' || ? || ' days')";
        let (parked, sales) = (days("parked_sales_retention_days"), days("sales_retention_days"));
        self.transaction(|c| {
            let mut n = (0, 0);
            if parked > 0 {
                n.0 = c.execute(&format!("DELETE FROM parked_sales WHERE {OLD}"), [parked]).map_err(e2s)?;
            }
            if sales > 0 {
                c.execute(&format!("DELETE FROM sale_items WHERE sale_id IN (SELECT id FROM sales WHERE {OLD})"), [sales])
                    .map_err(e2s)?;
                n.1 = c.execute(&format!("DELETE FROM sales WHERE {OLD}"), [sales]).map_err(e2s)?;
            }
            Ok(n)
        })
    }

    // ---------- phone pairing ----------

    pub fn sync_token(&self) -> Res<String> {
        match self.setting("mobile_sync_token").filter(|t| !t.is_empty()) {
            Some(t) => Ok(t),
            None => {
                let token = random_token()?;
                self.save_settings(&[("mobile_sync_token", &token)])?;
                Ok(token)
            }
        }
    }

    pub fn new_sync_token(&self) -> Res<String> {
        let token = random_token()?;
        self.save_settings(&[("mobile_sync_token", &token)])?;
        // Phones that only scan are disconnected too.
        self.conn().execute("DELETE FROM settings WHERE key LIKE 'user\\_%\\_scan\\_token' ESCAPE '\\'", []).map_err(e2s)?;
        Ok(token)
    }

    /// What a phone of this person uses to scan for the register.
    pub fn scan_token(&self, user: i64) -> Res<String> {
        let key = format!("user_{user}_scan_token");
        if let Some(t) = self.setting(&key).filter(|t| !t.is_empty()) {
            return Ok(t);
        }
        let token = random_token()?;
        self.save_settings(&[(&key, &token)])?;
        Ok(token)
    }

    /// The administrator always; others when the administrator allows it.
    pub fn may_phone_scan(&self, user: &crate::sales::User) -> bool {
        user.active && (user.is_admin() || self.setting(&format!("user_{}_phone_scan", user.id)).as_deref() == Some("1"))
    }

    pub fn is_scan_token(&self, token: &str) -> bool {
        !token.is_empty()
            && self.users().unwrap_or_default().iter().any(|u| {
                self.setting(&format!("user_{}_scan_token", u.id)).as_deref() == Some(token) && self.may_phone_scan(u)
            })
    }
}

fn random_token() -> Res<String> {
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).map_err(e2s)?;
    Ok(raw.iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Debug, Clone)]
pub struct Backup {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
}

impl Backup {
    /// Local date and time, from the UTC time in the file name.
    pub fn made(&self) -> String {
        chrono::NaiveDateTime::parse_from_str(&self.name, "kassa-%Y-%m-%dT%H-%M-%S-%3fZ.db")
            .map(|d| d.and_utc().with_timezone(&chrono::Local).format("%d-%m-%Y %H:%M:%S").to_string())
            .unwrap_or_else(|_| self.name.clone())
    }
}

/// Makes sure a file really is an intact register database.
pub fn check_file(path: &Path) -> Res<()> {
    let bad = || tr("This file is not a valid KASSA database. Nothing was changed.");
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| bad())?;
    let ok: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0)).map_err(|_| bad())?;
    let tables: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('products','sales','sale_items','settings','categories')",
            [],
            |r| r.get(0),
        )
        .map_err(|_| bad())?;
    if ok == "ok" && tables == 5 {
        Ok(())
    } else {
        Err(bad())
    }
}

/// Simple offline check, not real copy protection (same as the original).
pub fn is_valid_license(key: &str) -> bool {
    let clean: Vec<u8> = key.bytes().filter(u8::is_ascii_alphanumeric).map(|b| b.to_ascii_uppercase()).collect();
    if clean.len() != 16 {
        return false;
    }
    let sum: u32 = clean[..12].iter().enumerate().map(|(i, b)| *b as u32 * (i as u32 + 1)).sum();
    format!("{:04X}", sum % 65536).as_bytes() == &clean[12..]
}

/// Data of the Electron app on this computer, if there is any.
pub fn electron_database() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("APPDATA")?).join("kassasysteem").join("kassa.db");
    (p.exists() && check_file(&p).is_ok()).then_some(p)
}

pub fn open_error_text(dir: &Path, e: &str) -> String {
    trf(
        "The database could not be opened.\n\nFile: {0}\nReason: {1}\n\nBackups are in the folder \"backups\" next to it.",
        &[&dir.join("kassa.db").to_string_lossy(), e],
    )
}
