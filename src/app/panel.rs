//! Мини-панель у значка в трее: включить, сменить стратегию, проверить сайты — без большого окна.
//! Создаётся по щелчку и убирается из памяти, как только щёлкнули мимо.
use super::{engine, tray};
use crate::Flyout;
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize, Timer, TimerMode};
use std::cell::Cell;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WIDTH: f32 = 300.0;
const HEIGHT: f32 = 384.0;
const MARGIN: i32 = 12;

thread_local! {
    static OPEN: Cell<bool> = const { Cell::new(false) };
    static CLOSED: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Панель только что закрылась — от этого же щелчка по значку. Открывать её снова не нужно.
pub fn just_closed() -> bool {
    CLOSED.get().is_some_and(|at| at.elapsed() < Duration::from_millis(400))
}

/// Показывает панель и ждёт, пока она закроется. true — просили открыть большое окно.
pub fn show() -> Result<bool, slint::PlatformError> {
    OPEN.set(false);
    let p = Flyout::new()?;
    p.on_open(|| {
        OPEN.set(true);
        quit();
    });
    p.on_leave(quit);
    engine::attach_panel(&p);
    let mut at = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut at) };
    // сначала за краем экрана: место и вид окна можно задать, только когда оно уже создано
    p.window().set_position(PhysicalPosition::new(-10_000, -10_000));
    p.show()?;
    let weak = p.as_weak();
    Timer::single_shot(Duration::from_millis(10), move || if let Some(p) = weak.upgrade() { place(&p, at) });
    // другое окно стало главным — панель закрывается
    let (watch, born, seen) = (Timer::default(), Instant::now(), Cell::new(false));
    watch.start(TimerMode::Repeated, Duration::from_millis(80), move || {
        if unsafe { GetForegroundWindow() } as isize == tray::window_handle() {
            seen.set(true);
        } else if seen.get() || born.elapsed() > Duration::from_secs(3) {
            quit();
        }
    });
    let r = slint::run_event_loop();
    drop(watch);
    let hidden = p.hide();
    engine::detach_panel();
    CLOSED.set(Some(Instant::now()));
    r.and(hidden).map(|()| OPEN.get())
}

fn quit() {
    let _ = slint::quit_event_loop();
}

/// Команды значка, пока панель открыта: щелчок по нему её закрывает, остальное выполнится после.
pub fn while_open(cmd: usize) {
    if cmd == tray::CMD_PANEL {
        tray::forget_command();
    }
    quit();
}

/// Рабочая часть экрана (без панели задач) и его масштаб.
pub fn work_area(m: HMONITOR) -> (RECT, f32) {
    unsafe {
        let mut i: MONITORINFO = std::mem::zeroed();
        i.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(m, &mut i);
        let (mut x, mut y) = (96, 96);
        GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        (i.rcWork, x as f32 / 96.0)
    }
}

/// Ставит панель над значком; если панель задач сбоку или сверху — рядом с ней.
fn place(p: &Flyout, at: POINT) {
    let h = tray::window_handle() as HWND;
    if h.is_null() {
        return;
    }
    let (area, dpi) = work_area(unsafe { MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST) });
    let scale = dpi * engine::scale() as f32 / 100.0;
    let (w, t) = ((WIDTH * scale).round() as i32, (HEIGHT * scale).round() as i32);
    let fit = |v: i32, from: i32, to: i32| v.min(to).max(from);
    let mut x = fit(at.x - w / 2, area.left + MARGIN, area.right - w - MARGIN);
    let mut y = if at.y > (area.top + area.bottom) / 2 { area.bottom - t - MARGIN } else { area.top + MARGIN };
    if at.x < area.left || at.x >= area.right {
        x = if at.x < area.left { area.left + MARGIN } else { area.right - w - MARGIN };
        y = fit(at.y - t / 2, area.top + MARGIN, area.bottom - t - MARGIN);
    }
    unsafe {
        // окно-инструмент не попадает на панель задач; Windows замечает это, только когда окно показывают
        ShowWindow(h, SW_HIDE);
        SetWindowLongPtrW(h, GWL_EXSTYLE, GetWindowLongPtrW(h, GWL_EXSTYLE) & !(WS_EX_APPWINDOW as isize) | WS_EX_TOOLWINDOW as isize);
        let round = 2i32; // скруглённые углы Windows 11
        DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&raw const round).cast(), 4);
        ShowWindow(h, SW_SHOW);
    }
    p.window().set_position(PhysicalPosition::new(x, y));
    engine::with(|_| {}); // масштаб этого экрана
    p.window().set_size(PhysicalSize::new(w as u32, t as u32));
    unsafe { SetForegroundWindow(h) };
    for ms in [30, 200] {
        Timer::single_shot(Duration::from_millis(ms), tray::Tray::repaint_window);
    }
}
