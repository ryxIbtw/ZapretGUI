//! То, чего нет в библиотеке окон: заголовок и кнопки окна в стиле программы, «Свернуть» убирает окно в трей,
//! Ctrl с колесом мыши меняет масштаб, Ctrl+K и Ctrl+F — поиск.
//!
//! Окно остаётся обычным окном Windows (тень, прилипание к краям, анимация), но верхней рамки у него нет: её место
//! занимает страница. Чем служит точка вверху окна, решает `zone` в ui/main.slint.
use super::engine;
use crate::{Frame, MainWindow, Theme};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent, VK_CONTROL};
use windows_sys::Win32::UI::Shell::{ABM_GETAUTOHIDEBAREX, APPBARDATA, DefSubclassProc, SHAppBarMessage, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const NC_MOUSE_LEAVE: u32 = 0x02A2;

thread_local! {
    static MINIMIZED: Cell<bool> = const { Cell::new(false) };
    static UI: RefCell<Option<slint::Weak<MainWindow>>> = const { RefCell::new(None) };
    static PRESSED: Cell<bool> = const { Cell::new(false) };
    static EXTRA: Cell<i32> = const { Cell::new(0) };
}

fn ui() -> Option<MainWindow> {
    UI.with(|u| u.try_borrow().ok()?.as_ref()?.upgrade())
}

/// До показа окна.
pub fn connect(ui: &MainWindow) {
    MINIMIZED.set(false);
    UI.set(Some(ui.as_weak()));
    let weak = ui.as_weak();
    ui.global::<Theme>().on_tab(move |back| if let Some(ui) = weak.upgrade() { super::look::tab(ui.window(), back) });
    ui.global::<Frame>().on_command(|n| {
        let h = super::tray::window_handle() as HWND;
        if h.is_null() {
            return;
        }
        let what = match n {
            0 => SC_MINIMIZE,
            1 if unsafe { IsZoomed(h) } != 0 => SC_RESTORE,
            1 => SC_MAXIMIZE,
            _ => SC_CLOSE,
        };
        unsafe { PostMessageW(h, WM_SYSCOMMAND, what as WPARAM, 0) };
    });
}

/// Окно создано, но ещё не показано. Мини-панели это не касается: у неё своего MainWindow нет.
pub fn attach(window: isize) {
    if window != 0 && ui().is_some() {
        let h = window as HWND;
        unsafe {
            SetWindowSubclass(h, Some(proc), 1, 0);
            // размеры без верхней рамки пересчитываются
            SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// Развёрнуто ли окно — для значка на кнопке.
pub fn sync() {
    let h = super::tray::window_handle() as HWND;
    if let Some(ui) = ui().filter(|_| !h.is_null()) {
        ui.global::<Frame>().set_maximized(unsafe { IsZoomed(h) } != 0);
    }
}

/// Окно убрано кнопкой «Свернуть», а не крестиком.
pub fn take_minimized() -> bool {
    MINIMIZED.take()
}

fn border(dpi: u32) -> i32 {
    unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) }
}

/// Высота верхней рамки, которую Windows дала бы обычному окну.
pub fn title_height(dpi: u32) -> i32 {
    border(dpi) + unsafe { GetSystemMetricsForDpi(SM_CYCAPTION, dpi) }
}

/// Развёрнутое окно не должно закрывать панель задач, которая прячется сама: иначе её не вызвать мышью.
fn leave_edge(h: HWND, r: &mut RECT) {
    unsafe {
        let mut m: MONITORINFO = std::mem::zeroed();
        m.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
        for edge in 0..4 {
            let mut bar: APPBARDATA = std::mem::zeroed();
            bar.cbSize = size_of::<APPBARDATA>() as u32;
            bar.uEdge = edge;
            bar.rc = m.rcMonitor;
            if SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut bar) != 0 {
                match edge {
                    0 => r.left += 2,
                    1 => r.top += 2,
                    2 => r.right -= 2,
                    _ => r.bottom -= 2,
                }
            }
        }
    }
}

/// Чем для Windows служит точка внутри окна.
fn hit(h: HWND, lp: LPARAM) -> u32 {
    let mut p = POINT { x: i32::from(lp as i16), y: i32::from((lp >> 16) as i16) };
    let mut r: RECT = unsafe { std::mem::zeroed() };
    let (dpi, zoomed) = unsafe {
        ScreenToClient(h, &mut p);
        GetClientRect(h, &mut r);
        (GetDpiForWindow(h), IsZoomed(h) != 0)
    };
    let edge = border(dpi);
    if !zoomed && p.y < edge * 3 / 4 {
        return if p.x < edge * 2 { HTTOPLEFT } else if p.x >= r.right - edge * 2 { HTTOPRIGHT } else { HTTOP };
    }
    let Some(ui) = ui() else { return HTCLIENT };
    let k = ui.window().scale_factor();
    match ui.invoke_zone(p.x as f32 / k, p.y as f32 / k) {
        1 => HTCAPTION,
        2 => HTMAXBUTTON,
        _ => HTCLIENT,
    }
}

fn hot(on: bool) {
    if let Some(ui) = ui() {
        let f = ui.global::<Frame>();
        if f.get_hot() != on {
            f.set_hot(on);
        }
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    const CTRL: usize = 8;
    let usual = || unsafe { DefSubclassProc(h, msg, wp, lp) };
    let on_max = wp as u32 == HTMAXBUTTON;
    match msg {
        WM_NCCALCSIZE if wp != 0 => {
            // первый прямоугольник в NCCALCSIZE_PARAMS: на входе всё окно, на выходе — место для страницы
            let r = unsafe { &mut *(lp as *mut RECT) };
            let top = r.top;
            let done = usual();
            if done == 0 {
                r.top = top;
                if unsafe { IsZoomed(h) } != 0 {
                    r.top += border(unsafe { GetDpiForWindow(h) }); // развёрнутое окно выходит за край экрана на толщину рамки
                    leave_edge(h, r);
                }
            }
            done
        }
        // масштаб экрана сменился: библиотека окон прибавит к высоте верхнюю рамку, которой у нас нет
        WM_DPICHANGED => {
            let dpi = unsafe { GetDpiForWindow(h) };
            EXTRA.set(title_height(dpi) - if unsafe { IsZoomed(h) } != 0 { border(dpi) } else { 0 });
            let r = usual();
            EXTRA.set(0);
            r
        }
        WM_WINDOWPOSCHANGING if EXTRA.get() != 0 => {
            let p = unsafe { &mut *(lp as *mut WINDOWPOS) };
            if p.flags & SWP_NOSIZE == 0 {
                p.cy -= EXTRA.take();
            }
            usual()
        }
        WM_NCHITTEST => match usual() {
            r if r == HTCLIENT as LRESULT => hit(h, lp) as LRESULT,
            r => r,
        },
        // «Развернуть» ведёт Windows: так при наведении появляются раскладки окон
        WM_NCMOUSEMOVE => {
            hot(on_max);
            if !on_max {
                return usual();
            }
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 };
            unsafe { TrackMouseEvent(&mut t) };
            0
        }
        NC_MOUSE_LEAVE => {
            hot(false);
            PRESSED.set(false);
            usual()
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if on_max => {
            PRESSED.set(true);
            0
        }
        WM_NCLBUTTONUP if on_max => {
            if PRESSED.take() && let Some(ui) = ui() {
                ui.global::<Frame>().invoke_command(1);
            }
            0
        }
        // щелчок по шапке закрывает открытый список, как щелчок мимо него
        WM_NCLBUTTONDOWN if wp as u32 == HTCAPTION => {
            let mut p = POINT { x: i32::from(lp as i16), y: i32::from((lp >> 16) as i16) };
            unsafe {
                ScreenToClient(h, &mut p);
                let at = ((p.y << 16) | (p.x & 0xFFFF)) as LPARAM;
                DefSubclassProc(h, WM_LBUTTONDOWN, 1, at);
                DefSubclassProc(h, WM_LBUTTONUP, 0, at);
            }
            usual()
        }
        WM_SIZE => {
            let r = usual();
            slint::Timer::single_shot(Duration::ZERO, sync);
            r
        }
        WM_MOUSEWHEEL if wp & CTRL != 0 => {
            engine::with(|c| c.zoom((wp >> 16) as i16 > 0));
            0
        }
        // щелчок мышью убирает рамку вокруг кнопки, выбранной клавишей Tab
        WM_LBUTTONDOWN => {
            if let Some(ui) = ui() {
                ui.global::<Theme>().set_ring(false);
            }
            usual()
        }
        // коды клавиш, а не буквы: работает и в русской раскладке
        WM_KEYDOWN if (wp == 0x4B || wp == 0x46) && unsafe { GetKeyState(i32::from(VK_CONTROL)) } < 0 && engine::start_search() => 0,
        // открыт вопрос или правка списка — сворачивается как обычно, чтобы ничего не потерять
        WM_SYSCOMMAND if wp as u32 & 0xFFF0 == SC_MINIMIZE && engine::minimize() => {
            MINIMIZED.set(true);
            let _ = slint::quit_event_loop();
            0
        }
        _ => usual(),
    }
}
