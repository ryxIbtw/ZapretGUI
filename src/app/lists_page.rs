//! Страница «Сайты и списки» и окно со списком.
use zcore::{lang::t, tf};
#[cfg(not(feature = "demo"))]
use super::bypass;
#[cfg(feature = "demo")]
use super::demo as bypass;
use super::engine::{App, with, with_app};
use super::home_page::{Same, put, tone};
use super::tray;
use crate::{Edit, EditItem, Lists, MainWindow};
use slint::ComponentHandle;
use zcore::control::{Control, EditKind, Tile};
use zcore::dt::Dt;
use zcore::{read_text, sys};

thread_local! {
    /// Запущенные программы: имя файла и заголовок окна.
    static RUNNING: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Same for EditItem {
    fn same(&self, b: &Self) -> bool {
        self == b
    }
}

pub fn connect(ui: &MainWindow) {
    let l = ui.global::<Lists>();
    l.on_opened(|| with(|_| {}));
    l.on_check(|text| with(|c| c.check_site(&text)));
    l.on_add_checked(|| with(|c| c.add_checked_site(Dt::now(), EditKind::Domains)));
    l.on_exclude_checked(|| with(|c| c.add_checked_site(Dt::now(), EditKind::Exclude)));
    l.on_try_off(|| with(Control::try_without_bypass));
    l.on_open(|i| {
        with(|c| c.open_editor([EditKind::Domains, EditKind::Exclude, EditKind::Ips, EditKind::Targets][i.clamp(0, 3) as usize]))
    });
    l.on_paste(|| {
        with(|c| {
            let text = sys::clipboard_text(tray::window_handle()).unwrap_or_default();
            // в буфере может лежать что угодно, а нужен адрес сайта
            let text = if text.len() > 4000 { String::new() } else { text };
            c.add_domains(&text);
        })
    });
    l.on_fetch(|| with(|c| c.fetch_ipset(false)));

    let e = ui.global::<Edit>();
    e.on_add(|text| {
        let mut ok = false;
        with(|c| ok = c.edit_add(&text));
        ok
    });
    e.on_remove(|i| with(|c| c.edit_remove(i as usize)));
    e.on_use(|i| with(|c| c.edit_use(i as usize)));
    e.on_search(|q| with(|c| c.edit_search(&q)));
    e.on_check(|fix| with(|c| c.edit_check(fix)));
    e.on_paste(|| {
        with(|c| {
            if let Some(text) = sys::clipboard_text(tray::window_handle()) {
                c.edit_add(&text);
            }
        })
    });
    e.on_import(|| with_app(import));
    e.on_export_file(|| with_app(export));
    e.on_browse(|| {
        with_app(|a| {
            let owner = tray::window_handle();
            a.work(move || sys::ask_open_path(owner, "exe"), |a, p| {
                if let Some(p) = p {
                    a.c.add_program(&p.to_string_lossy());
                }
            });
        })
    });
    e.on_add_running(|name| with(|c| c.add_program(&name)));
    e.on_refresh_running(|| {
        RUNNING.set(bypass::running_programs());
        with(|_| {});
    });
    e.on_save(|restart| with(|c| c.edit_save(restart)));
    e.on_close(|| with(Control::close_editor));
}

fn import(a: &mut App) {
    let Some(kind) = a.c.editor().map(|e| e.kind) else { return };
    let (owner, ext) = (tray::window_handle(), if kind == EditKind::Profiles { "zgprofiles" } else { "txt" });
    a.work(
        move || {
            let path = sys::ask_open_path(owner, ext)?;
            // список на десятки мегабайт — точно не тот файл
            let small = std::fs::metadata(&path).is_ok_and(|m| m.len() < 20_000_000);
            Some(if small { read_text(&path).map_err(|e| e.to_string()) } else { Err(t("Файл слишком большой", "The file is too big").into()) })
        },
        // пока выбирали файл, окно могли закрыть или открыть другое
        move |a, r| match r {
            Some(Ok(text)) if a.c.editor().is_some_and(|e| e.kind == kind) => a.c.edit_import(&text),
            Some(Err(e)) => a.say(&tf!("Файл не читается: {e}", "Could not read the file: {e}"), true),
            _ => {}
        },
    );
}

fn export(a: &mut App) {
    let Some((name, text)) = a.c.edit_export() else { return };
    let owner = tray::window_handle();
    a.work(
        move || {
            let path = sys::ask_save_path(owner, &name)?;
            Some(std::fs::write(&path, text).map(|()| path).map_err(|e| e.to_string()))
        },
        |a, r| match r {
            Some(Ok(path)) => a.say(&tf!("Сохранено: {}", "Saved: {}", path.display()), false),
            Some(Err(e)) => a.say(&tf!("Не сохранилось: {e}", "Could not save: {e}"), true),
            None => {}
        },
    );
}

pub fn sync(ui: &MainWindow, c: &Control) {
    let l = ui.global::<Lists>();
    if let Some(s) = c.site_check() {
        l.set_result(s.text.text.as_str().into());
        l.set_result_tone(tone(s.text.tone));
        l.set_busy(s.busy);
        l.set_can_add(s.can_add);
        l.set_can_exclude(s.can_exclude);
        l.set_can_try_off(s.can_try_off);
    }
    l.set_fetching(c.fetching());
    if ui.get_page() == 2 {
        let mode = c.choices(Tile::Ipset).into_iter().find(|(_, on)| *on).map(|(s, _)| s).unwrap_or_default();
        l.set_ipset(mode.split(" — ").next().unwrap_or_default().into());
    }

    let e = ui.global::<Edit>();
    let opened = !e.get_open();
    e.set_open(c.editor().is_some());
    if let Some(x) = c.editor() {
        if x.kind == EditKind::Apps {
            if opened {
                RUNNING.set(bypass::running_programs());
            }
            let mine = c.programs();
            let rest = RUNNING.with_borrow(|r| r.iter().filter(|(n, _)| !mine.iter().any(|m| m.eq_ignore_ascii_case(n))).cloned().collect::<Vec<_>>());
            put(e.get_running(), |m| e.set_running(m), rest.into_iter().map(|(n, title)| EditItem { index: 0, text: n.into(), sub: title.into(), on: false }).collect());
        }
        e.set_title(x.kind.title().into());
        e.set_hint(x.kind.hint().into());
        e.set_placeholder(x.kind.placeholder().into());
        e.set_note(x.note.text.as_str().into());
        e.set_note_tone(tone(x.note.tone));
        e.set_fixable(x.fixable);
        e.set_is_list(x.kind.is_list());
        e.set_staged(x.kind.staged());
        e.set_dirty(x.dirty);
        e.set_apps(x.kind == EditKind::Apps);
        e.set_profiles(x.kind == EditKind::Profiles);
        e.set_restart(x.kind.is_list() && c.is_active());
        e.set_summary(c.edit_summary().into());
        let items = c.edit_lines().into_iter();
        let items = items.map(|l| EditItem { index: l.index as i32, text: l.text.into(), sub: l.sub.into(), on: l.on });
        put(e.get_items(), |m| e.set_items(m), items.collect());
    }
}
