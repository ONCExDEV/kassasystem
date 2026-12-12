//! Price tags as an A4 PDF: name, price and a Code 128 barcode per tag.
//! Written directly as PDF with the built-in Helvetica font, so there is no
//! PDF library or browser involved.
use crate::format::{euro, strip_accents};
use crate::i18n::tr;
use std::fmt::Write;

#[derive(Debug, Clone)]
pub struct Label {
    pub name: String,
    pub price: f64,
    pub barcode: Option<String>,
    pub copies: usize,
}

struct Format {
    cols: usize,
    w: f64,
    h: f64,
    name: f64,
    price: f64,
    code_w: f64,
    code_h: f64,
}

/// Same five sizes as the original, in mm (text in pt).
const FORMATS: [Format; 5] = [
    Format { cols: 4, w: 46.0, h: 26.0, name: 8.5, price: 13.0, code_w: 40.0, code_h: 9.0 },
    Format { cols: 3, w: 62.0, h: 34.0, name: 10.0, price: 16.0, code_w: 54.0, code_h: 12.0 },
    Format { cols: 2, w: 90.0, h: 50.0, name: 12.0, price: 20.0, code_w: 75.0, code_h: 16.0 },
    Format { cols: 1, w: 180.0, h: 90.0, name: 18.0, price: 34.0, code_w: 140.0, code_h: 26.0 },
    Format { cols: 1, w: 194.0, h: 281.0, name: 34.0, price: 64.0, code_w: 160.0, code_h: 40.0 },
];

const MM: f64 = 72.0 / 25.4;
const GAP: f64 = 2.0;
const MARGIN: f64 = 8.0;

#[rustfmt::skip]
const BOLD: [u16; 95] = [
    278,333,474,556,556,889,722,238,333,333,389,584,278,333,278,278,556,556,556,556,556,556,556,556,556,556,333,333,
    584,584,584,611,975,722,722,722,722,667,611,778,722,278,556,722,611,833,722,778,667,778,722,667,611,722,667,944,
    667,667,611,333,278,333,584,556,333,556,611,556,611,556,333,611,611,278,278,556,278,889,611,611,611,611,389,556,
    333,611,556,778,556,556,500,389,280,389,584,
];

/// Windows-1252 bytes; other characters fall back to their plain letter.
fn encode(s: &str) -> Vec<u8> {
    s.chars()
        .flat_map(|c| match c {
            '€' => vec![0x80],
            '’' => vec![0x92],
            '–' => vec![0x96],
            ' '..='~' | '\u{a0}'..='\u{ff}' => vec![c as u32 as u8],
            c => strip_accents(&c.to_string()).bytes().map(|b| if (32..127).contains(&b) { b } else { b'?' }).collect(),
        })
        .collect()
}

fn text_width(s: &str, size: f64) -> f64 {
    s.chars()
        .map(|c| {
            let base = strip_accents(&c.to_string()).chars().next().unwrap_or('?');
            if (' '..='~').contains(&base) { BOLD[base as usize - 32] } else { 611 }
        })
        .map(f64::from)
        .sum::<f64>()
        / 1000.0
        * size
}

/// At most two lines; what does not fit ends in "...".
fn wrap(name: &str, size: f64, width: f64) -> Vec<String> {
    let mut lines: Vec<String> = vec![String::new()];
    for word in name.split_whitespace() {
        let last = lines.last_mut().unwrap();
        let candidate = if last.is_empty() { word.to_string() } else { format!("{last} {word}") };
        if last.is_empty() || text_width(&candidate, size) <= width {
            *last = candidate;
        } else {
            lines.push(word.to_string());
        }
    }
    if lines.len() > 2 {
        let rest = lines.split_off(1).join(" ");
        lines.push(rest);
    }
    for l in &mut lines {
        if text_width(l, size) > width {
            while !l.is_empty() && text_width(&format!("{l}..."), size) > width {
                l.pop();
            }
            l.push_str("...");
        }
    }
    lines
}

#[rustfmt::skip]
const CODE128: [&str; 107] = [
    "212222","222122","222221","121223","121322","131222","122213","122312","132212","221213","221312","231212","112232",
    "122132","122231","113222","123122","123221","223211","221132","221231","213212","223112","312131","311222","321122",
    "321221","312212","322112","322211","212123","212321","232121","111323","131123","131321","112313","132113","132311",
    "211313","231113","231311","112133","112331","132131","113123","113321","133121","313121","211331","231131","213113",
    "213311","213131","311123","311321","331121","312113","312311","332111","314111","221411","431111","111224","111422",
    "121124","121421","141122","141221","112214","112412","122114","122411","142112","142211","241211","221114","413111",
    "241112","134111","111242","121142","121241","114212","124112","124211","411212","421112","421211","212141","214121",
    "412121","111143","111341","131141","114113","114311","411113","411311","113141","114131","311141","411131","211412",
    "211214","211232","2331112",
];

/// Widths of bars and spaces, starting with a bar.
pub fn code128(text: &str) -> Option<Vec<u8>> {
    let b = text.as_bytes();
    if b.is_empty() || !b.iter().all(|c| (32..127).contains(c)) {
        return None;
    }
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut codes: Vec<usize> = vec![];
    let mut in_c = false;
    let mut i = 0;
    while i < b.len() {
        let n = digits(i);
        // Pairs of digits take half the space in set C.
        let worth = if in_c { n >= 2 } else { n >= 4 && (n % 2 == 0 || codes.is_empty()) || n >= 2 && n == b.len() && n % 2 == 0 };
        if codes.is_empty() {
            in_c = worth;
            codes.push(if in_c { 105 } else { 104 });
        } else if worth != in_c {
            in_c = worth;
            codes.push(if in_c { 99 } else { 100 });
        }
        if in_c {
            codes.push(((b[i] - b'0') * 10 + b[i + 1] - b'0') as usize);
            i += 2;
        } else {
            codes.push(b[i] as usize - 32);
            i += 1;
        }
    }
    let sum = codes.iter().enumerate().map(|(i, c)| c * i.max(1)).sum::<usize>() % 103;
    codes.push(sum);
    codes.push(106);
    Some(codes.iter().flat_map(|c| CODE128[*c].bytes().map(|d| d - b'0')).collect())
}

/// Escaped PDF string, centred on `cx`.
fn text(out: &mut Vec<u8>, s: &str, size: f64, cx: f64, y: f64, gray: f64) {
    let x = cx - text_width(s, size) / 2.0;
    out.extend(format!("BT {gray} g /F1 {size} Tf {x:.2} {y:.2} Td (").bytes());
    for b in encode(s) {
        if matches!(b, b'(' | b')' | b'\\') {
            out.push(b'\\');
        }
        out.push(b);
    }
    out.extend(b") Tj ET\n");
}

fn draw(out: &mut Vec<u8>, l: &Label, f: &Format, x: f64, top: f64) {
    let (w, h) = (f.w * MM, f.h * MM);
    let cx = x + w / 2.0;
    out.extend(format!("0.67 G 0.5 w [3 2] 0 d {x:.2} {:.2} {w:.2} {h:.2} re S\n", top - h).bytes());
    let inner = w - 4.0 * MM;
    let mut y = top - 1.5 * MM;
    let lines = wrap(&l.name, f.name, inner);
    for line in &lines {
        y -= f.name * 1.15;
        text(out, line, f.name, cx, y + f.name * 0.25, 0.0);
    }
    // Bottom block: barcode with its number, or a note that there is none.
    let bottom = top - h + 1.5 * MM;
    let code = l.barcode.as_deref().filter(|c| !c.is_empty());
    let block_top = match code.and_then(|c| code128(c).map(|bars| (c, bars))) {
        Some((c, bars)) => {
            let size = (f.code_h * MM * 0.28).min(f.name * 0.95);
            text(out, c, size, cx, bottom + size * 0.2, 0.0);
            let bar_h = f.code_h * MM - size * 1.2;
            let modules: f64 = bars.iter().map(|b| *b as f64).sum();
            // 0.5 mm per module is the largest size scanners read comfortably.
            let unit = (f.code_w * MM / modules).min(0.5 * MM);
            let mut bx = cx - modules * unit / 2.0;
            out.extend(b"0 g\n");
            for (i, b) in bars.iter().enumerate() {
                let bw = *b as f64 * unit;
                if i % 2 == 0 {
                    out.extend(format!("{bx:.3} {:.2} {bw:.3} {bar_h:.2} re\n", bottom + size * 1.2).bytes());
                }
                bx += bw;
            }
            out.extend(b"f\n");
            bottom + f.code_h * MM
        }
        None => {
            let size = (f.name * 0.6).max(7.0);
            let note = code.map(str::to_string).unwrap_or_else(|| tr("No barcode"));
            text(out, &note, size, cx, bottom + size * 0.2, 0.53);
            bottom + size * 1.2
        }
    };
    // The price sits in the middle of what is left.
    text(out, &euro(l.price), f.price, cx, (y + block_top) / 2.0 - f.price * 0.36, 0.0);
}

/// `format` is the index in the size list of the interface.
pub fn pdf(labels: &[Label], format: usize) -> Vec<u8> {
    let f = &FORMATS[format.min(FORMATS.len() - 1)];
    let rows = ((297.0 - 2.0 * MARGIN + GAP) / (f.h + GAP)) as usize;
    let left = (210.0 - (f.cols as f64 * (f.w + GAP) - GAP)) / 2.0;
    let all: Vec<&Label> = labels.iter().flat_map(|l| std::iter::repeat_n(l, l.copies.max(1))).collect();
    let pages: Vec<Vec<u8>> = all
        .chunks(rows * f.cols)
        .map(|page| {
            let mut out = vec![];
            for (i, l) in page.iter().enumerate() {
                let x = left + (i % f.cols) as f64 * (f.w + GAP);
                let y = 297.0 - MARGIN - (i / f.cols) as f64 * (f.h + GAP);
                draw(&mut out, l, f, x * MM, y * MM);
            }
            out
        })
        .collect();

    let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut offsets = vec![];
    let mut object = |out: &mut Vec<u8>, body: &[u8]| {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", offsets.len()).bytes());
        out.extend(body);
        out.extend(b"\nendobj\n");
    };
    let kids: String = (0..pages.len()).fold(String::new(), |mut s, i| {
        let _ = write!(s, "{} 0 R ", 4 + i * 2);
        s
    });
    object(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
    object(&mut out, format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", pages.len()).as_bytes());
    object(&mut out, b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>");
    for (i, p) in pages.iter().enumerate() {
        object(
            &mut out,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595.28 841.89] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
                5 + i * 2
            )
            .as_bytes(),
        );
        let mut stream = format!("<< /Length {} >>\nstream\n", p.len()).into_bytes();
        stream.extend(p);
        stream.extend(b"\nendstream");
        object(&mut out, &stream);
    }
    let start = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
    for o in &offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n", offsets.len() + 1).bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code128_known_value() {
        // "Wikipedia" example: checksum 88
        let bars = code128("Wikipedia").unwrap();
        let sum = &bars[bars.len() - 13..bars.len() - 7];
        assert_eq!(sum.iter().map(|d| (d + b'0') as char).collect::<String>(), CODE128[88]);
        assert!(code128("").is_none());
        assert!(code128("é").is_none());
    }

    #[test]
    fn digits_are_compressed() {
        let w = |s: &str| code128(s).unwrap().iter().map(|b| *b as u32).sum::<u32>();
        assert_eq!(w("12345678"), 11 * 6 + 13);
        assert!(w("2012345678901") < 11 * 14);
    }

    #[test]
    fn long_names_stay_inside() {
        for l in wrap("An extraordinarily long product name which will never fit on a small tag", 8.5, 42.0 * MM) {
            assert!(text_width(&l, 8.5) <= 42.0 * MM);
        }
    }

    #[test]
    fn page_count() {
        let l = |n| [Label { name: "x".into(), price: 1.0, barcode: None, copies: n }];
        let pages = |b: Vec<u8>| String::from_utf8_lossy(&b).matches("/Type /Page ").count();
        assert_eq!(pages(pdf(&l(40), 0)), 1);
        assert_eq!(pages(pdf(&l(41), 0)), 2);
        assert_eq!(pages(pdf(&l(3), 4)), 3);
    }
}
