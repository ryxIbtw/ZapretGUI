//! Первый запуск: zapret не найден. Установить его в выбранную папку или указать, где он лежит; программа переезжает туда же.
#[cfg(not(feature = "demo"))]
use super::bypass;
#[cfg(feature = "demo")]
use super::demo as bypass;
use super::stats_page::model;
use super::tray;
use crate::{MainWindow, Welcome};
use slint::ComponentHandle;
use zcore::{lang::t, tf};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use zcore::{folder_acl, place, shell};

#[derive(Clone)]
enum Step {
    Choose,
    /// Скачать сюда zapret; true — согласны без контрольной суммы.
    Install(PathBuf, bool),
    /// zapret здесь уже есть.
    Use(PathBuf),
    Protect(PathBuf),
    Working,
}

/// Чем закончился первый запуск.
pub enum Outcome {
    /// Работать с этой папкой, не переезжая.
    Here(PathBuf),
    /// Программа скопирована — запустить её оттуда.
    Moved(PathBuf),
}

thread_local! {
    static STEP: RefCell<Step> = const { RefCell::new(Step::Choose) };
    static OUTCOME: RefCell<Option<Outcome>> = const { RefCell::new(None) };
}

fn hello() -> &'static str {
    t("Программе нужен zapret-discord-youtube, а на этом компьютере он не найден.\n\n\
    «Установить» — выберите папку, и программа скачает туда zapret от Flowseal с GitHub.\n\
    «Уже есть» — укажите папку, где лежит service.bat.\n\nПрограмма переедет в эту же папку.", "The app needs zapret-discord-youtube, and it was not found on this PC.\n\n“Install” — pick a folder, and the app downloads zapret by Flowseal from GitHub there.\n“I have it” — pick the folder with service.bat.\n\nThe app moves to the same folder.")
}

pub fn take_outcome() -> Option<Outcome> {
    OUTCOME.take()
}

fn show(ui: &MainWindow, step: Step, title: &str, text: &str, buttons: &[&str]) {
    let w = ui.global::<Welcome>();
    w.set_title(title.into());
    w.set_text(text.into());
    w.set_buttons(model(buttons.iter().map(|b| (*b).into())));
    w.set_busy(matches!(step, Step::Working));
    w.set_open(true);
    STEP.set(step);
}

fn choose(ui: &MainWindow, error: &str) {
    let text = if error.is_empty() { hello().into() } else { tf!("{error}\n\nВыберите ещё раз.", "{error}\n\nChoose again.") };
    show(ui, Step::Choose, t("Нужна папка zapret", "The zapret folder is needed"), &text, &[t("Выйти", "Quit"), t("Уже есть", "I have it"), t("Установить", "Install")]);
}

pub fn connect(ui: &MainWindow, note: &str) {
    let weak = ui.as_weak();
    ui.global::<Welcome>().on_press(move |i| {
        if let Some(ui) = weak.upgrade() {
            press(&ui, i);
        }
    });
    choose(ui, note);
}

/// Делает работу в фоне и возвращается с ответом в главный поток.
fn work<T: Send + 'static>(ui: &MainWindow, f: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&MainWindow, T) + Send + 'static) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let r = f();
        let _ = weak.upgrade_in_event_loop(move |ui| then(&ui, r));
    });
}

fn press(ui: &MainWindow, i: i32) {
    match (STEP.with_borrow(Step::clone), i) {
        (Step::Working, _) => {}
        (Step::Choose, 0) => drop(slint::quit_event_loop()),
        (Step::Choose, _) => pick(ui, i == 2),
        (Step::Protect(dir), 0) => use_root(ui, dir),
        (Step::Protect(dir), _) => {
            show(ui, Step::Working, t("Защищаю папку…", "Protecting the folder…"), &dir.to_string_lossy(), &[]);
            let to = dir.clone();
            work(ui, move || bypass::protect(&to), |ui, r| match r {
                Ok(()) => use_root(ui, dir),
                Err(e) => choose(ui, &tf!("Не удалось защитить папку: {e}", "Could not protect the folder: {e}")),
            });
        }
        (_, 0) => choose(ui, ""),
        (Step::Use(dir), _) => check_rights(ui, dir),
        (Step::Install(dir, blind), _) => {
            show(ui, Step::Working, t("Скачиваю zapret…", "Downloading zapret…"), &dir.to_string_lossy(), &[]);
            let to = dir.clone();
            work(ui, move || bypass::install(&to, blind), move |ui, r| match r {
                Ok(false) => use_root(ui, dir),
                Ok(true) => show(
                    ui,
                    Step::Install(dir, true),
                    t("Скачать без проверки?", "Download without a check?"),
                    t("На GitHub нет контрольной суммы zapret, поэтому проверить, что он скачался без подмены, не получится.", "GitHub has no checksum for zapret, so there is no way to check that the download was not tampered with."),
                    &[t("Назад", "Back"), t("Всё равно скачать", "Download anyway")],
                ),
                Err(e) => choose(ui, &tf!("Не удалось установить zapret: {e}", "Could not install zapret: {e}")),
            });
        }
    }
}

fn pick(ui: &MainWindow, install: bool) {
    STEP.set(Step::Working); // второе окно выбора не открывать
    let owner = tray::window_handle();
    let title = if install { t("Куда установить zapret: на диске C: получится C:\\zapret", "Where to install zapret: drive C: gives C:\\zapret") } else { t("Папка zapret, где лежит service.bat", "The zapret folder with service.bat") };
    work(ui, move || shell::pick_folder(owner, title), move |ui, r| {
        match r {
            Some(dir) => picked(ui, &dir, install),
            None => choose(ui, ""),
        }
    });
}

fn picked(ui: &MainWindow, dir: &Path, install: bool) {
    if let Some(root) = place::existing_root(dir) {
        let text = tf!("{}\n\nПрограмма будет работать с этой папкой и переедет в неё.", "{}\n\nThe app will use this folder and move into it.", root.display());
        return show(ui, Step::Use(root), t("Здесь есть zapret", "zapret is here"), &text, &[t("Назад", "Back"), t("Продолжить", "Continue")]);
    }
    if !install {
        return choose(ui, t("В этой папке нет service.bat и папки bin.", "This folder has no service.bat and bin folder."));
    }
    match place::install_target(dir) {
        Ok(to) => {
            let warn = place::path_warning(&to).map(|w| tf!("\n\nВнимание: {w}", "\n\nWarning: {w}")).unwrap_or_default();
            let text = tf!("zapret скачается с GitHub в папку\n{}\n\nПрограмма переедет туда же.{warn}", "zapret will be downloaded from GitHub to\n{}\n\nThe app moves there too.{warn}", to.display());
            show(ui, Step::Install(to, false), t("Установить zapret?", "Install zapret?"), &text, &[t("Назад", "Back"), t("Установить", "Install")]);
        }
        Err(e) => choose(ui, &e),
    }
}

/// Готовая папка, например распакованная проводником, обычно открыта на запись всем.
fn check_rights(ui: &MainWindow, dir: PathBuf) {
    let Some(who) = folder_acl::writable_by(&dir, None) else { return use_root(ui, dir) };
    let text = tf!("Папку {} могут менять программы без прав администратора (запись есть у: {who}). Служба zapret запускается из неё от имени SYSTEM, \
         поэтому вредоносная программа могла бы подменить файлы обхода.\n\nПосле защиты менять папку смогут только администраторы, как Program Files. Ваши файлы не изменятся.", "Programs without administrator rights can change the folder {} (writable by: {who}). The zapret service runs from it as SYSTEM, so malware could replace the bypass files.\n\nAfter protection only administrators can change the folder, like Program Files. Your files stay as they are.",
        dir.display()
    );
    show(ui, Step::Protect(dir), t("Защитить папку?", "Protect the folder?"), &text, &[t("Не защищать", "Don't protect"), t("Защитить", "Protect")]);
}

fn use_root(ui: &MainWindow, dir: PathBuf) {
    show(ui, Step::Working, t("Перенос программы…", "Moving the app…"), &dir.to_string_lossy(), &[]);
    work(ui, move || (bypass::move_app(&dir), dir), |_, (r, dir)| {
        OUTCOME.set(Some(match r {
            Ok(Some(exe)) => Outcome::Moved(exe),
            _ => Outcome::Here(dir), // уже там или не получилось — работать с того места, где программа лежит сейчас
        }));
        let _ = slint::quit_event_loop();
    });
}
