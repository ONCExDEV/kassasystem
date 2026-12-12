//! Display formatting (same notation as the original: comma as decimal sign).
use crate::i18n::tr;
use chrono::NaiveDateTime;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

pub fn amount(v: f64) -> String {
    let c = crate::calc::cents(v);
    format!("{}{},{:02}", if c < 0 { "-" } else { "" }, c.abs() / 100, c.abs() % 100)
}

pub fn euro(v: f64) -> String {
    let a = amount(v);
    match a.strip_prefix('-') {
        Some(rest) => format!("-€{rest}"),
        None => format!("€{a}"),
    }
}

pub fn euro_cents(c: i64) -> String {
    euro(crate::calc::euros(c))
}

pub fn number(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.3}");
        s.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
    }
}

pub fn quantity(v: f64) -> String {
    format!("{}x", number(v))
}

pub fn percent(v: f64) -> String {
    format!("{}%", number(v))
}

pub fn parse_datetime(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(&s.replace('T', " "), "%Y-%m-%d %H:%M:%S").ok()
}

pub fn date_time(s: &str) -> String {
    parse_datetime(s).map(|d| d.format("%d-%m-%Y %H:%M").to_string()).unwrap_or_else(|| s.to_string())
}

pub fn short_date_time(s: &str) -> String {
    parse_datetime(s).map(|d| d.format("%d-%m %H:%M").to_string()).unwrap_or_else(|| s.to_string())
}

pub fn payment_method(stored: &str) -> String {
    match stored {
        "contant" => tr("Cash"),
        "pin" => tr("Card"),
        "gemengd" => tr("Split"),
        other => other.to_string(),
    }
}

/// The administrator is stored as "Beheerder" (shared with the Electron app).
pub fn user_name(stored: &str) -> String {
    match stored {
        "Beheerder" => tr("Administrator"),
        "Onbekend" => tr("Unknown"),
        other => other.to_string(),
    }
}

pub fn session_status(stored: &str) -> String {
    match stored {
        "active" => tr("active"),
        "paused" => tr("paused"),
        _ => tr("stopped"),
    }
}

/// Removes accents: receipt printers only understand plain ASCII.
pub fn strip_accents(s: &str) -> String {
    s.nfd().filter(|c| !is_combining_mark(*c)).map(|c| match c {
        'ı' => 'i',
        'ø' => 'o',
        'Ø' => 'O',
        'ł' => 'l',
        'Ł' => 'L',
        'đ' => 'd',
        'Đ' => 'D',
        '’' | '‘' => '\'',
        '“' | '”' => '"',
        '–' | '—' => '-',
        c => c,
    }).collect()
}

pub fn ascii(s: &str) -> String {
    strip_accents(&s.replace('€', "EUR ").replace('ß', "ss"))
        .chars()
        .map(|c| if c == '\n' || (' '..='~').contains(&c) { c } else { '?' })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn amounts() {
        assert_eq!(euro(1234.5), "€1234,50");
        assert_eq!(euro(-0.05), "-€0,05");
        assert_eq!(euro(1.005), "€1,01");
        assert_eq!(quantity(2.0), "2x");
        assert_eq!(quantity(0.5), "0,5x");
        assert_eq!(ascii("Café ş €5"), "Cafe s EUR 5");
        assert_eq!(date_time("2026-01-02 03:04:05"), "02-01-2026 03:04");
    }
}
