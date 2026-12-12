//! Shows or hides the mouse pointer above our own window, for touchscreens.
use slint::{Timer, TimerMode};
use std::cell::{Cell, RefCell};
use std::time::Duration;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, SetWindowsHookExW, ShowCursor, UnhookWindowsHookEx, HC_ACTION, HHOOK, WH_MOUSE, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_RBUTTONDOWN, WM_RBUTTONUP,
};

pub const ALWAYS: i32 = 0;
pub const ON_CLICK: i32 = 1;
pub const NEVER: i32 = 2;

thread_local! {
    static HIDDEN: Cell<bool> = const { Cell::new(false) };
    static HOOK: Cell<HHOOK> = const { Cell::new(std::ptr::null_mut()) };
    static TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
}

/// Windows counts shows and hides, so this must only be called on a change.
fn hide(yes: bool) {
    if HIDDEN.replace(yes) != yes {
        unsafe { ShowCursor(!yes as i32) };
    }
}

/// Sees the mouse messages of this thread only, before the interface does.
unsafe extern "system" fn mouse(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        match message as u32 {
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                TIMER.take();
                hide(false);
            }
            WM_LBUTTONUP | WM_RBUTTONUP => {
                let timer = Timer::default();
                timer.start(TimerMode::SingleShot, Duration::from_millis(800), || hide(true));
                TIMER.replace(Some(timer));
            }
            _ => {}
        }
    }
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, message, data) }
}

pub fn set(mode: i32) {
    TIMER.take();
    let old = HOOK.replace(std::ptr::null_mut());
    if !old.is_null() {
        unsafe { UnhookWindowsHookEx(old) };
    }
    if mode == ON_CLICK {
        HOOK.set(unsafe { SetWindowsHookExW(WH_MOUSE, Some(mouse), std::ptr::null_mut(), GetCurrentThreadId()) });
    }
    // Without the hook the pointer would never come back, so then it stays.
    hide(mode == NEVER || (mode == ON_CLICK && !HOOK.get().is_null()));
}
