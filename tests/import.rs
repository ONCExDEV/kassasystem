//! Imports old databases the way a person does and looks at every page.
//! `KASSA_IMPORT_DIR` points at a folder with more files to try.
#[allow(dead_code)]
mod harness;

use harness::T;
use kassasystem::{app, ui};
use slint::Global;

fn files() -> Vec<std::path::PathBuf> {
    let Some(dir) = std::env::var_os("KASSA_IMPORT_DIR") else { return vec![] };
    let mut v: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "db")).collect();
    v.sort();
    v
}

#[test]
fn old_databases() {
    let list = files();
    if list.is_empty() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("kassa-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let t = T::new(&dir.join("data"));
    for file in list {
        eprintln!("importing {}", file.display());
        let f = file.clone();
        app::with(move |a| a.fake.as_mut().unwrap().files.push(Some(f)));
        app::with(|a| a.act(ui::Act::ImportFirst, 0));
        t.wait(100);
        let state = ui::State::get(&t.ui);
        eprintln!("  stage {:?}, status '{}', toast '{}'", state.get_stage(), state.get_status(), state.get_toast());
        // In as the administrator, whatever the PIN is.
        let pin: Option<String> = rusqlite::Connection::open(&file).unwrap().query_row("SELECT pincode FROM users WHERE role='beheerder'", [], |r| r.get(0)).ok();
        let Some(pin) = pin else {
            eprintln!("  no administrator in this file: the register asks to make one");
            continue;
        };
        if t.has("Beheerder") || t.has("Administrator") {
            t.click(if t.has("Administrator") { "Administrator" } else { "Beheerder" });
        }
        t.typing(&pin);
        t.wait(100);
        if t.has("Skip") { t.click("Skip"); }
        if t.has("Overslaan") { t.click("Overslaan"); }
        eprintln!("  after login stage {:?}", state.get_stage());
        for page in 0..5 {
            app::with(move |a| a.act(ui::Act::ShowPage, page));
            t.wait(50);
            t.draw();
        }
        app::with(|a| a.act(ui::Act::LogOut, 0));
        t.wait(100);
    }
    app::close();
}
