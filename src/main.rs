//! ZapretGUI: значок в трее и окно. Окно создаётся, только когда его открыли, и убирается из памяти, когда закрыли.
#![windows_subsystem = "windows"]

mod app {
    pub mod about_page;
    #[cfg(not(feature = "demo"))]
    pub mod bypass;
    #[cfg(feature = "demo")]
    pub mod demo;
    pub mod diag_page;
    pub mod dialog_page;
    pub mod engine;
    pub mod home_page;
    pub mod hooks;
    pub mod journal_page;
    pub mod lists_page;
    pub mod look;
    pub mod panel;
    pub mod pick_page;
    pub mod scheme;
    pub mod search;
    pub mod settings_page;
    pub mod stats_page;
    pub mod tray;
    pub mod welcome;
}

use app::{engine, hooks, look, panel, tray, welcome};
use slint::ComponentHandle;
use std::path::{Path, PathBuf};
use zcore::prefs::Prefs;
use zcore::theme::Colors;
use zcore::zapret::Zapret;
use zcore::journal::Journal;
use zcore::lang;
use zcore::{folder_acl, journal, place, shell, sys, tf, update};

slint::include_modules!();

fn main() {
    use windows_sys::Win32::UI::HiDpi::*;
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let _ = i_slint_backend_winit::WINDOW_CREATED.set(hooks::attach);
    i_slint_renderer_software::LCD_TEXT.store(sys::lcd_text(), std::sync::atomic::Ordering::Relaxed);
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    let value = |a: &str| args.iter().position(|x| x == a).and_then(|i| args.get(i + 1));
    let exe = std::env::current_exe().unwrap_or_default();
    // после обновления и переезда: дождаться, пока старая копия закроется, и убрать её
    if let Some(pid) = value("--wait-pid").and_then(|p| p.parse().ok()) {
        sys::wait_pid(pid, 15_000);
    }
    update::cleanup_app(&exe);
    let removed = value("--remove-old").map(|old| (old, place::remove_old_copy(Path::new(old), &exe)));
    let order = if has("--scheduled-pick") {
        engine::Order::Pick
    } else {
        ["--on", "--off", "--toggle"].iter().position(|a| has(a)).map_or(engine::Order::None, |i| engine::Order::Command(i + 1))
    };
    let hidden = has("--tray") || !matches!(order, engine::Order::None);
    // вторая копия (в том числе версия на C#) мешала бы первой управлять обходом
    if !cfg!(feature = "beside") && !sys::only_instance("ZapretGUI_SingleInstance") {
        return match order {
            engine::Order::None => tray::show_other_instance(),
            engine::Order::Command(n) => tray::tell_other_instance(tray::CMD_LINE + n),
            engine::Order::Pick => tray::tell_other_instance(tray::CMD_PICK),
        };
    }
    let exe_dir = exe.parent().map(PathBuf::from).unwrap_or_default();
    let mut prefs = Prefs::open(&exe_dir);
    lang::init(prefs.get("Lang").as_deref());
    let journal = Journal { path: prefs.data_dir().join("events.log") };
    write_down_crashes(exe_dir.clone());
    match removed {
        Some((old, Some(true))) => drop(journal.add(&tf!("Старая копия программы удалена: {old}", "Old copy of the app removed: {old}"))),
        Some((old, Some(false))) => drop(journal.add(&tf!("Старая копия программы оставлена на месте: {old}", "Old copy of the app left in place: {old}"))),
        _ => {}
    }
    let palette = look::palette(&prefs);
    let mut note = String::new();
    let mut root = find_root(&mut prefs, value("--root").map(Path::new), &exe_dir, &mut note);
    let mut open = !hidden || root.is_none();

    let tray = tray::Tray::new(palette.accent);
    if root.is_none() {
        // zapret не найден: человек выбирает, куда его поставить или где он уже лежит
        tray.on_command(while_open);
        let _ = show_window(&palette, Some(&note));
        tray.on_command(|_| {});
        match welcome::take_outcome() {
            None => return,
            Some(welcome::Outcome::Moved(new)) => {
                let _ = prefs.set("Root", &new.parent().unwrap_or(&new).to_string_lossy());
                journal.add(&tf!("Программа переехала: {} → {}", "The app moved: {} → {}", exe.display(), new.display()));
                return start_again(&new, &["--remove-old".as_ref(), exe.as_os_str(), "--moved".as_ref()]);
            }
            Some(welcome::Outcome::Here(dir)) => {
                let _ = prefs.set("Root", &dir.to_string_lossy());
                journal.add(&tf!("Папка zapret: {}", "zapret folder: {}", dir.display()));
                root = Some(dir);
            }
        }
    }
    if let Some(root) = root {
        engine::launch(&tray, prefs, Zapret::new(&root), order, has("--moved"));
    }
    loop {
        if open {
            tray.on_command(while_open);
            let shown = show_window(&palette, None);
            engine::detach();
            tray.on_command(|_| {});
            let minimized = hooks::take_minimized();
            if shown.is_err() || !(minimized || engine::close_to_tray()) {
                break;
            }
            if !minimized && !tray::has_command() {
                engine::with(|c| c.hidden_to_tray());
            }
        }
        match tray.wait() {
            tray::CMD_OPEN => open = true,
            tray::CMD_PANEL if panel::just_closed() => open = false,
            tray::CMD_PANEL => {
                tray.on_command(panel::while_open);
                open = panel::show().unwrap_or(true); // панель не открылась — пусть будет окно
                tray.on_command(|_| {});
            }
            _ => break,
        }
    }
    engine::close();
    if let Some(hidden) = engine::restart() {
        let tray: &[&std::ffi::OsStr] = &["--tray".as_ref()];
        start_again(&exe, if hidden { tray } else { &[] });
    }
}

/// Команды значка в трее, пока открыто окно.
fn while_open(cmd: usize) {
    if matches!(cmd, tray::CMD_OPEN | tray::CMD_PANEL) {
        tray::forget_command();
        tray::Tray::bring_window_to_front();
    } else {
        let _ = slint::quit_event_loop();
    }
}

/// Программа упала — успеть записать в журнал причину.
fn write_down_crashes(exe_dir: PathBuf) {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let what = p.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.payload().downcast_ref::<String>().cloned());
        let place = p.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        // папка журнала — на сейчас: переносной режим могли переключить после запуска
        let log = Journal { path: Prefs::open(&exe_dir).data_dir().join("events.log") };
        log.add(&journal::crash_text(&what.unwrap_or_default(), &place));
        usual(p);
    }));
}

/// Запускает программу заново: она дождётся, пока закроется эта.
fn start_again(exe: &Path, args: &[&std::ffi::OsStr]) {
    let pid = std::process::id().to_string();
    let _ = std::process::Command::new(exe).current_dir(exe.parent().unwrap_or(exe)).args(["--wait-pid", &pid]).args(args).spawn();
}

/// Папка zapret: из командной строки (--root), рядом с программой или из настроек. Настройки пишет любая программа пользователя, поэтому папка оттуда
/// годится, только если её не могут менять посторонние: winws запускается с правами администратора.
fn find_root(prefs: &mut Prefs, asked: Option<&Path>, exe_dir: &Path, note: &mut String) -> Option<PathBuf> {
    if let Some(dir) = asked.into_iter().chain([exe_dir]).find(|d| Zapret::is_valid_root(d)) {
        let dir = std::path::absolute(dir).unwrap_or(dir.into());
        let _ = prefs.set("Root", &dir.to_string_lossy());
        return Some(dir);
    }
    let saved = PathBuf::from(prefs.get("Root")?);
    if !Zapret::is_valid_root(&saved) {
        return None;
    }
    if folder_acl::writable_by(&saved, None).is_some() {
        *note = tf!("Папку {} из настроек могут менять программы без прав администратора, поэтому её нужно выбрать заново.", "Programs without administrator rights can change the folder {} from the settings, so it has to be chosen again.", saved.display());
        return None;
    }
    Some(saved)
}

/// Показывает окно и ждёт, пока его закроют. first — zapret ещё не найден; в нём пояснение, если есть что сказать.
fn show_window(palette: &Colors, first: Option<&str>) -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    look::set_theme(&ui.global::<Theme>(), palette);
    ui.global::<L>().set_en(lang::is_en());
    engine::attach(&ui);
    hooks::connect(&ui);
    engine::with_prefs(|p| look::restore_size(&ui, p));
    if let Some(note) = first {
        welcome::connect(&ui, note);
    }
    let weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        if let Some(ui) = weak.upgrade() {
            engine::with_prefs(|p| look::save_size(&ui, p));
        }
        slint::CloseRequestResponse::HideWindow
    });
    ui.show()?;
    // само окно появляется, только когда заработает цикл событий
    slint::Timer::single_shot(std::time::Duration::from_millis(10), || {
        shell::window_icon(tray::window_handle());
        hooks::sync();
    });
    // первый кадр изредка теряется, пока Windows показывает окно, и оно остаётся белым — рисуем ещё раз
    for ms in [30, 200] {
        slint::Timer::single_shot(std::time::Duration::from_millis(ms), tray::Tray::repaint_window);
    }
    slint::run_event_loop()?;
    if ui.window().is_visible() {
        engine::with_prefs(|p| look::save_size(&ui, p)); // закрыли не крестиком, а выходом из трея
    }
    ui.hide()
}
