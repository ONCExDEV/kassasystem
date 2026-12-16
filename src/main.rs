//! KassaSystem: a light point of sale for Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kassasystem::{app, db, ui, update};
use slint::ComponentHandle;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, MessageBoxW, SetForegroundWindow, ShowWindow, MB_ICONERROR,
    SW_RESTORE,
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn error_box(message: &str) {
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(message).as_ptr(), wide("KassaSystem").as_ptr(), MB_ICONERROR) };
}

/// `KASSA_DATA_DIR` is for testing with a separate set of data.
fn data_dir() -> PathBuf {
    std::env::var_os("KASSA_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("KassaSystem"))
}

/// Two copies on one database would get in each other's way.
fn only_instance(dir: &std::path::Path) -> bool {
    let name: String = dir.to_string_lossy().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    let name = wide(&format!("Local\\KassaSystem{}", &name[name.len().saturating_sub(180)..]));
    // The handle is kept open on purpose until the process ends.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if exists && !handle.is_null() {
        unsafe { windows_sys::Win32::Foundation::CloseHandle(handle) };
    }
    !exists
}

/// The start of the linker's `DelayLoadInfo`; only `dll` is read.
#[repr(C)]
struct DelayLoadInfo {
    cb: u32,
    descriptor: *const std::ffi::c_void,
    slot: *const std::ffi::c_void,
    dll: *const u8,
}

/// Some libraries call `combase.dll`, which only exists since Windows 8; it is
/// loaded late (see `.cargo/config.toml`). `ole32.dll` has the same functions on
/// every Windows (on 8 and later it passes them on to `combase.dll`), so that one
/// is always used: Windows 7 then works the same way as the computer it is tested on.
unsafe extern "system" fn delay_load(event: u32, info: *const DelayLoadInfo) -> *mut std::ffi::c_void {
    const BEFORE_LOAD: u32 = 1;
    if event != BEFORE_LOAD || info.is_null() || unsafe { (*info).dll }.is_null() {
        return std::ptr::null_mut();
    }
    let dll = unsafe { std::ffi::CStr::from_ptr((*info).dll.cast()) };
    if !dll.to_bytes().eq_ignore_ascii_case(b"combase.dll") {
        return std::ptr::null_mut();
    }
    kassasystem::crash::note("combase.dll: using ole32.dll");
    unsafe { windows_sys::Win32::System::LibraryLoader::LoadLibraryA(c"ole32.dll".as_ptr().cast()) }
}

/// Read by the linker's late-loading code (`delayimp.lib`).
#[unsafe(no_mangle)]
#[used]
#[allow(non_upper_case_globals)]
static __pfnDliNotifyHook2: unsafe extern "system" fn(u32, *const DelayLoadInfo) -> *mut std::ffi::c_void = delay_load;

fn main() {
    let dir = data_dir();
    let _ = std::fs::create_dir_all(&dir);
    kassasystem::crash::install(dir.clone());
    let after_update = std::env::args().any(|a| a == "--after-update");
    // After an update the old version needs a moment to close.
    let mut tries = if after_update { 60 } else { 1 };
    while !only_instance(&dir) {
        tries -= 1;
        if tries <= 0 {
            unsafe {
                let w = FindWindowW(std::ptr::null(), wide("KassaSystem").as_ptr());
                if !w.is_null() {
                    if IsIconic(w) != 0 {
                        ShowWindow(w, SW_RESTORE);
                    }
                    SetForegroundWindow(w);
                }
            }
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    update::clean_up();

    let data = match db::Db::open(&dir) {
        Ok(d) => db::SharedDb::new(d),
        Err(e) => return error_box(&db::open_error_text(&dir, &e)),
    };
    kassasystem::app::apply_saved_language(&data);
    if let Some(report) = kassasystem::crash::previous() {
        error_box(&format!("{}\n\n{report}", kassasystem::i18n::tr("The program stopped unexpectedly last time:")));
    }
    if let Err(e) = run(data) {
        error_box(&e);
    }
}

fn run(data: db::SharedDb) -> Result<(), String> {
    let window = ui::App::new().map_err(|e| e.to_string())?;
    app::launch(&window, data, None)?;
    // A register uses the whole screen; the bar at the top edge closes it.
    window.window().set_fullscreen(true);
    let result = window.run().map_err(|e| e.to_string());
    app::close();
    result
}
