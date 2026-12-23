//! То, чего нет в библиотеке окон: «Свернуть» убирает окно в трей, Ctrl с колесом мыши меняет масштаб, Ctrl+K и Ctrl+F — поиск.
use super::engine;
use std::cell::Cell;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{SC_MINIMIZE, WM_KEYDOWN, WM_MOUSEWHEEL, WM_SYSCOMMAND};

thread_local! {
    static MINIMIZED: Cell<bool> = const { Cell::new(false) };
}

pub fn attach(window: isize) {
    MINIMIZED.set(false);
    if window != 0 {
        unsafe { SetWindowSubclass(window as HWND, Some(proc), 1, 0) };
    }
}

/// Окно убрано кнопкой «Свернуть», а не крестиком.
pub fn take_minimized() -> bool {
    MINIMIZED.take()
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    const CTRL: usize = 8;
    match msg {
        WM_MOUSEWHEEL if wp & CTRL != 0 => {
            engine::with(|c| c.zoom((wp >> 16) as i16 > 0));
            0
        }
        // коды клавиш, а не буквы: работает и в русской раскладке
        WM_KEYDOWN if (wp == 0x4B || wp == 0x46) && unsafe { GetKeyState(i32::from(VK_CONTROL)) } < 0 && engine::start_search() => 0,
        // открыт вопрос или правка списка — сворачивается как обычно, чтобы ничего не потерять
        WM_SYSCOMMAND if wp as u32 & 0xFFF0 == SC_MINIMIZE && engine::minimize() => {
            MINIMIZED.set(true);
            let _ = slint::quit_event_loop();
            0
        }
        _ => unsafe { DefSubclassProc(h, msg, wp, lp) },
    }
}
