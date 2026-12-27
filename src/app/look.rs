//! Как выглядит окно: цвета, масштаб, размер.
use super::tray;
use super::panel::work_area;
use crate::{Home, MainWindow, Theme};
use slint::platform::WindowEvent;
use slint::ComponentHandle;
use zcore::prefs::Prefs;
use zcore::sys;
use zcore::theme::{Accent, Colors, Mode, Rgb, Scheme, colors};

pub fn palette(prefs: &Prefs) -> Colors {
    let name = prefs.get_or("Theme", "system");
    if name == "custom" && let Some(s) = Scheme::parse(&prefs.get_or("Scheme", "")) {
        return s.colors();
    }
    let known = matches!(name.as_str(), "dark" | "light" | "amoled" | "warm" | "contrast");
    // «Как в Windows» при высокой контрастности Windows — тоже контрастная тема
    let mode = if !known && sys::high_contrast() { Mode::Contrast } else { Mode::from_pref(&name, sys::windows_light()) };
    colors(mode, accent(prefs))
}

fn accent(prefs: &Prefs) -> Accent {
    match prefs.get_or("Accent", "auto").as_str() {
        "green" => Accent::Green,
        "blue" => Accent::Blue,
        "purple" => Accent::Purple,
        "orange" => Accent::Orange,
        "pink" => Accent::Pink,
        "windows" => sys::windows_accent().map_or(Accent::Auto, Accent::Free),
        "custom" => Accent::Free(Rgb(u32::from_str_radix(&prefs.get_or("AccentCustom", ""), 16).map_or(0x34D399, |c| c & 0xFF_FFFF))),
        _ => Accent::Auto,
    }
}

pub fn set_theme(t: &Theme, c: &Colors) {
    let rgb = |c: Rgb| slint::Color::from_argb_encoded(0xFF00_0000 | c.0);
    t.set_bg(rgb(c.bg));
    t.set_surface(rgb(c.surface));
    t.set_hover(rgb(c.surface_hover));
    t.set_line(rgb(c.line));
    t.set_knob(rgb(c.knob));
    t.set_knob_on(rgb(c.knob_on));
    t.set_knob_off(rgb(c.knob_off));
    t.set_text(rgb(c.text));
    t.set_muted(rgb(c.muted));
    t.set_dim(rgb(c.dim));
    t.set_accent(rgb(c.accent));
    t.set_accent_deep(rgb(c.accent_deep));
    t.set_on_accent(rgb(c.on_accent));
    t.set_good(rgb(c.good));
    t.set_warn(rgb(c.warn));
    t.set_danger(rgb(c.danger));
}

/// Масштаб программы вместе с размером текста, выбранным в Windows.
pub fn full_scale(percent: u32) -> u32 {
    let text = if cfg!(feature = "demo") { std::env::var("ZG_TEXT").ok().and_then(|v| v.parse().ok()) } else { None };
    percent * text.unwrap_or_else(sys::text_scale) / 100
}

/// Больше этого не поставить: самое маленькое окно перестанет помещаться на экране.
fn fits(h: isize, simple: bool) -> f32 {
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    let (area, _) = work_area(unsafe { MonitorFromWindow(h as _, MONITOR_DEFAULTTONEAREST) });
    let (w, t) = if simple { (440.0, 560.0) } else { (760.0, 580.0) };
    ((area.right - area.left) as f32 / w).min((area.bottom - area.top) as f32 / t)
}

/// Tab в открытом окне: к следующей кнопке или полю этого окна, а после последней — снова к первой.
/// Окно — самая внешняя область, которая ловит клавиши: содержимое Modal лежит внутри неё.
pub fn tab(w: &slint::Window, back: bool) {
    use i_slint_core::item_tree::{ItemRc, ParentItemTraversalMode::StopAtPopups};
    use i_slint_core::items::{FocusReason, FocusScope, TextInput};
    let w = i_slint_core::window::WindowInner::from_pub(w);
    let Some(now) = w.focus_item.borrow().upgrade() else { return };
    let up = |i: &ItemRc| std::iter::successors(Some(i.clone()), |i| i.parent_item(StopAtPopups));
    let Some(modal) = up(&now).filter(|i| i.downcast::<FocusScope>().is_some()).last() else { return };
    let stops = |i: &ItemRc| {
        let button = i.downcast::<FocusScope>().is_some_and(|f| f.as_pin_ref().enabled() && f.as_pin_ref().focus_on_tab_navigation());
        button || i.downcast::<TextInput>().is_some_and(|t| t.as_pin_ref().enabled())
    };
    let inside = std::iter::successors(Some(modal.next_focus_item()), |i| Some(i.next_focus_item())).take_while(|i| *i != modal && up(i).any(|p| p == modal));
    let all: Vec<ItemRc> = inside.filter(stops).collect();
    let (at, n) = (all.iter().position(|i| *i == now), all.len());
    let to = if back { at.map_or(n.wrapping_sub(1), |a| (a + n - 1) % n) } else { at.map_or(0, |a| (a + 1) % n) };
    if let Some(i) = all.get(to) {
        w.set_focus_item(i, true, FocusReason::TabNavigation);
    }
}

/// Масштаб поверх масштаба экрана. На другом экране Windows ставит свой — тогда он применяется заново.
pub fn set_scale(w: &slint::Window, percent: u32, simple: Option<bool>) {
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    let h = tray::window_handle();
    let dpi = if h == 0 { 0 } else { unsafe { GetDpiForWindow(h as _) } };
    if dpi == 0 {
        return; // окно ещё не показано
    }
    let scale = dpi as f32 / 96.0 * full_scale(percent) as f32 / 100.0;
    let scale = simple.map_or(scale, |s| scale.min(fits(h, s).max(dpi as f32 / 96.0 * 0.75)));
    if (w.scale_factor() - scale).abs() > 0.01 {
        let size = w.size();
        w.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        w.dispatch_event(WindowEvent::Resized { size: size.to_logical(scale) });
        w.request_redraw();
    }
}

/// Размер и место окна — как в прошлый раз. Если того экрана больше нет или окно открывают впервые — посередине.
pub fn restore_size(ui: &MainWindow, prefs: &Prefs) {
    use windows_sys::Win32::Foundation::{POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint, MonitorFromRect};
    let w = ui.window();
    let simple = prefs.flag("Simple", false);
    let number = |name: &str| prefs.get(name).and_then(|v| v.parse::<f32>().ok());
    let get = |name: &str, min: f32, def: f32| number(name).filter(|v| (min..10_000.0).contains(v)).unwrap_or(def);
    let (mut wide, mut tall) = (get("WinW", 760.0, 1200.0), get("WinH", 580.0, 800.0));
    if simple {
        // тут важно, чтобы всё поместилось, поэтому окно растёт вместе с масштабом программы
        let k = percent(prefs) / 100.0;
        (wide, tall) = (480.0 * k, 660.0 * k);
    }
    // место хранится, как у версии на C#: без масштаба главного экрана; виден ли там заголовок окна
    let k = system_scale();
    let at = number("WinLeft").zip(number("WinTop")).map(|(x, y)| ((x * k).round() as i32, (y * k).round() as i32));
    let there = at.and_then(|(x, y)| {
        let title = RECT { left: x + 40, top: y + 4, right: x + 240, bottom: y + 30 };
        let m = unsafe { MonitorFromRect(&title, MONITOR_DEFAULTTONULL) };
        (!m.is_null()).then_some((m, x, y))
    });
    let m = there.map_or_else(|| unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }, |t| t.0);
    let (area, dpi) = work_area(m);
    let width = ((wide * dpi) as i32).min(area.right - area.left);
    let height = ((tall * dpi) as i32).min(area.bottom - area.top);
    // set_maximized у ещё не показанного окна сбрасывает ширину к наименьшей — поэтому он до размера
    let (shown, max) = (w.is_visible(), prefs.flag("WinMax", false) && !simple);
    if w.is_maximized() != (max && !shown) {
        w.set_maximized(max && !shown);
    }
    // библиотека окон прибавит высоту заголовка, которого у нас нет
    let title = super::hooks::title_height((dpi * 96.0) as u32);
    w.set_size(slint::PhysicalSize::new(width as u32, (height - title) as u32));
    if shown && max {
        w.set_maximized(true); // у показанного наоборот: новый размер отменяет развёрнутость
    }
    if !shown {
        let (x, y) = there.map_or(((area.left + area.right - width) / 2, (area.top + area.bottom - height) / 2), |(_, x, y)| (x, y));
        w.set_position(slint::PhysicalPosition::new(x, y));
    }
}

fn system_scale() -> f32 {
    (unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForSystem() } as f32 / 96.0).max(1.0)
}

fn percent(prefs: &Prefs) -> f32 {
    full_scale(prefs.get_or("Scale", "100").parse().unwrap_or(100).clamp(75, 150)) as f32
}

pub fn save_size(ui: &MainWindow, prefs: &mut Prefs) {
    let w = ui.window();
    if w.is_minimized() {
        return;
    }
    let simple = ui.global::<Home>().get_simple();
    if !simple {
        let _ = prefs.set("WinMax", if w.is_maximized() { "1" } else { "0" });
    }
    if w.is_maximized() {
        return;
    }
    let at = w.position();
    let k = system_scale();
    let _ = prefs.set("WinLeft", &(at.x as f32 / k).to_string());
    let _ = prefs.set("WinTop", &(at.y as f32 / k).to_string());
    if simple {
        return; // у простого режима размер свой
    }
    // размер хранится без масштаба программы: только с масштабом экрана
    let s = w.size().to_logical(w.scale_factor() * 100.0 / percent(prefs));
    let _ = prefs.set("WinW", &format!("{:.0}", s.width));
    let _ = prefs.set("WinH", &format!("{:.0}", s.height));
}
