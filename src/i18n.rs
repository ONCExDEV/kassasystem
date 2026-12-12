//! English is the source language. Translations live in one `.po` file that is
//! used by both the Slint interface and the Rust code.
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

static DUTCH: AtomicBool = AtomicBool::new(false);
const PO: &str = include_str!("../lang/nl/LC_MESSAGES/kassasystem.po");

pub fn set_language(code: &str) {
    DUTCH.store(code == "nl", Ordering::Relaxed);
}

pub fn language() -> &'static str {
    if DUTCH.load(Ordering::Relaxed) { "nl" } else { "en" }
}

fn unquote(s: &str) -> String {
    s.trim().trim_start_matches('"').trim_end_matches('"').replace("\\n", "\n").replace("\\\"", "\"").replace("\\\\", "\\")
}

pub fn dictionary() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| {
        let mut map = HashMap::new();
        let mut id = String::new();
        for line in PO.lines() {
            if let Some(rest) = line.strip_prefix("msgid ") {
                id = unquote(rest);
            } else if let Some(rest) = line.strip_prefix("msgstr ") {
                if !id.is_empty() {
                    map.insert(std::mem::take(&mut id), unquote(rest));
                }
            }
        }
        map
    })
}

pub fn tr(text: &str) -> String {
    if language() == "nl" {
        if let Some(t) = dictionary().get(text).filter(|t| !t.is_empty()) {
            return t.clone();
        }
    }
    text.to_string()
}

/// Translates and fills `{0}`, `{1}`, ...
pub fn trf(text: &str, args: &[&str]) -> String {
    let mut out = tr(text);
    for (i, a) in args.iter().enumerate() {
        out = out.replace(&format!("{{{i}}}"), a);
    }
    out
}
