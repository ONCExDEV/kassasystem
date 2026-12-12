//! Every text in the interface and the code has a Dutch translation.
use std::collections::HashSet;
use std::path::Path;

fn sources(dir: &Path, out: &mut Vec<(String, String)>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs" || x == "slint") {
            let text = std::fs::read_to_string(&p).unwrap();
            let text = text.split("#[cfg(test)]").next().unwrap().to_string();
            out.push((p.display().to_string(), text));
        }
    }
}

/// The texts directly after `start`, up to the closing quote.
fn texts_after<'a>(source: &'a str, start: &str) -> Vec<&'a str> {
    let mut found = vec![];
    for (at, _) in source.match_indices(start) {
        let before = source[..at].chars().last().unwrap_or(' ');
        let Some(rest) = source[at + start.len()..].trim_start().strip_prefix('"') else { continue };
        if before.is_alphanumeric() || before == '_' {
            continue;
        }
        let mut escaped = false;
        let end = rest.find(|c| {
            let stop = c == '"' && !escaped;
            escaped = c == '\\' && !escaped;
            stop
        });
        found.push(&rest[..end.unwrap()]);
    }
    found
}

fn holes(s: &str) -> Vec<String> {
    let mut v: Vec<String> = s.split('{').skip(1).map(|p| p.split('}').next().unwrap().to_string()).collect();
    v.sort();
    v
}

#[test]
fn every_text_is_translated() {
    let mut files = vec![];
    sources(Path::new("src"), &mut files);
    sources(Path::new("ui"), &mut files);
    let dictionary = kassasystem::i18n::dictionary();
    let mut missing = HashSet::new();
    let mut count = 0;
    for (file, source) in &files {
        for start in ["@tr(", "tr(", "trf("] {
            for text in texts_after(source, start) {
                count += 1;
                let key = text.replace("\\n", "\n").replace("\\\"", "\"");
                match dictionary.get(&key) {
                    Some(t) if !t.is_empty() => assert_eq!(holes(&key), holes(t), "{key}"),
                    _ => {
                        missing.insert(format!("{file}: {text}"));
                    }
                }
            }
        }
    }
    assert!(count > 400, "only {count} texts found; is the search broken?");
    assert!(missing.is_empty(), "no Dutch for: {missing:#?}");
}

#[test]
fn the_phone_page_is_translated() {
    let read = |f: &str| std::fs::read_to_string(format!("mobile/{f}")).unwrap();
    let dutch = read("js/i18n.js");
    let script = read("js/mobile.js");
    let mut count = 0;
    for part in script.split(" t('").skip(1).chain(script.split("(t('").skip(1)) {
        let text = part.split("')").next().unwrap();
        count += 1;
        assert!(dutch.contains(&format!("\"{text}\":")), "no Dutch for: {text}");
    }
    assert!(count > 25, "only {count} texts found; is the search broken?");
}
