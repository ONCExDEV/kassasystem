//! When the program stops unexpectedly, it says why, and keeps that in a file.
//! A short diary of the last steps shows where it was at that moment.
use crate::i18n::{tr, trf};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);

fn file(name: &str) -> Option<PathBuf> {
    DIR.lock().ok()?.as_ref().map(|d| d.join(name))
}

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// A line in `kassa.log`. Kept small: the old half goes when it grows.
pub fn note(what: &str) {
    let Some(path) = file("kassa.log") else { return };
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 200_000) {
        if let Ok(old) = std::fs::read_to_string(&path) {
            let keep = old.len() / 2;
            let start = old[keep..].find('\n').map_or(old.len(), |i| keep + i + 1);
            let _ = std::fs::write(&path, &old[start..]);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{} {}", now(), what);
    }
}

fn windows_version() -> String {
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        // Tells the real version, unlike GetVersionEx without a manifest. Windows 7 is 6.1.
        fn RtlGetVersion(info: *mut OSVERSIONINFOW) -> i32;
    }
    let mut v: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    v.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
    if unsafe { RtlGetVersion(&mut v) } == 0 {
        format!("{}.{}.{}", v.dwMajorVersion, v.dwMinorVersion, v.dwBuildNumber)
    } else {
        "?".into()
    }
}

fn last_steps() -> String {
    let text = file("kassa.log").and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(12)..].join("\n")
}

/// Writes `crash.txt` and tells the person on the screen.
fn report(what: &str) {
    let text = format!(
        "{}\nWindows {}\n\n{}\n\n{}\n{}\n",
        trf("KassaSystem {0} stopped unexpectedly on {1}.", &[crate::update::VERSION, &now()]),
        windows_version(),
        what,
        tr("Last steps:"),
        last_steps()
    );
    note(&format!("CRASH: {what}"));
    let saved = file("crash.txt").filter(|p| std::fs::write(p, &text).is_ok());
    let place = saved.map(|p| format!("\n\n{}\n{}", tr("This text is saved in:"), p.display())).unwrap_or_default();
    let message = format!("{}{place}", text.trim_end());
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let shown = unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
            std::ptr::null_mut(),
            wide(&message).as_ptr(),
            wide("KassaSystem").as_ptr(),
            windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR | windows_sys::Win32::UI::WindowsAndMessaging::MB_TOPMOST,
        )
    };
    if shown != 0 {
        if let Some(flag) = file("crash-shown") {
            let _ = std::fs::write(flag, "");
        }
    }
}

/// Which file of the program or of Windows the address belongs to.
fn module_of(address: usize) -> String {
    use windows_sys::Win32::System::LibraryLoader::*;
    let mut module = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    if unsafe { GetModuleHandleExW(flags, address as *const u16, &mut module) } == 0 {
        return format!("{address:#x}");
    }
    let mut name = [0u16; 260];
    let n = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) } as usize;
    let name = String::from_utf16_lossy(&name[..n]);
    let short = name.rsplit('\\').next().unwrap_or(&name).to_string();
    format!("{short} + {:#x}", address - module as usize)
}

unsafe extern "system" fn native(info: *const windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS) -> i32 {
    let (code, address) = unsafe {
        let record = &*(*info).ExceptionRecord;
        (record.ExceptionCode as u32, record.ExceptionAddress as usize)
    };
    report(&format!("{} {code:#010x}: {}", tr("Windows error"), module_of(address)));
    0 // EXCEPTION_CONTINUE_SEARCH: Windows ends the program as usual.
}

/// Call once, as early as possible.
pub fn install(dir: PathBuf) {
    if let Ok(mut d) = DIR.lock() {
        *d = Some(dir);
    }
    note(&format!("start {} on Windows {}", crate::update::VERSION, windows_version()));
    std::panic::set_hook(Box::new(|info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        let place = info.location().map(|l| format!(" ({}:{})", l.file(), l.line())).unwrap_or_default();
        let thread = std::thread::current().name().unwrap_or("helper").to_string();
        report(&format!("{}: {message}{place} [{thread}]", tr("Program error")));
    }));
    unsafe { windows_sys::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter(Some(native)) };
}

/// The report of last time, once; it stays in `crash.txt` until the next one.
pub fn previous() -> Option<String> {
    let flag = file("crash-shown")?;
    let crash = file("crash.txt")?;
    let made = std::fs::metadata(&crash).and_then(|m| m.modified()).ok()?;
    if std::fs::metadata(&flag).and_then(|m| m.modified()).is_ok_and(|shown| shown >= made) {
        return None;
    }
    let _ = std::fs::write(&flag, "");
    std::fs::read_to_string(crash).ok()
}
