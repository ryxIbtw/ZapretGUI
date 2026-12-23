//! Страница «Журнал»: новые записи сверху, поиск и «только проблемы».
use zcore::{lang::t, tf};
use super::engine::{with, with_app};
use super::home_page::put;
use super::{diag_page, pick_page};
use crate::{JournalRow, Log, MainWindow};
use slint::ComponentHandle;
use std::cell::Cell;
use zcore::control::Control;
use zcore::journal::{KEEP, Kind, filter, kind};
use zcore::sys;

/// Сколько записей показывать сразу: рисовать все пятьсот — лишняя память.
const PAGE: usize = 100;

thread_local! {
    static LIMIT: Cell<usize> = const { Cell::new(PAGE) };
    /// Длина журнала, для которой заполнена страница; None — заполнить заново.
    static SHOWN: Cell<Option<u32>> = const { Cell::new(None) };
    static FILTER: std::cell::RefCell<(String, bool)> = const { std::cell::RefCell::new((String::new(), false)) };
}

pub fn connect(ui: &MainWindow) {
    let l = ui.global::<Log>();
    let refresh = |limit: usize| {
        LIMIT.set(limit);
        SHOWN.set(None);
        with(|_| {});
    };
    refresh(PAGE);
    FILTER.set(Default::default());
    l.on_opened(move || refresh(PAGE));
    let weak = ui.as_weak();
    l.on_changed_filter(move || {
        if let Some(ui) = weak.upgrade() {
            let l = ui.global::<Log>();
            FILTER.set((l.get_query().into(), l.get_problems()));
        }
        refresh(PAGE);
    });
    l.on_show_more(move || refresh(LIMIT.get() + PAGE));
    l.on_open_file(|| {
        with(|c| {
            if !c.journal.path.exists() {
                c.log(t("Журнал создан", "Log created"));
            }
            sys::open_unelevated(&c.journal.path.to_string_lossy());
        })
    });
    l.on_copy(|| {
        with_app(|a| {
            let text = format!("{}\r\n\r\n{}", a.c.journal_header(), a.c.journal.read().join("\r\n"));
            pick_page::copy(a, &text, t("Скопировано вместе со сведениями о системе — можно вставить в сообщение", "Copied with system info — paste it into a message"));
        })
    });
    l.on_save(|| {
        with_app(|a| {
            let shown = FILTER.with_borrow(|(q, p)| filter(a.c.journal.read(), q, *p));
            diag_page::save_text(a, "zapretgui-log", shown.join("\r\n") + "\r\n");
        })
    });
}

pub fn sync(ui: &MainWindow, c: &Control) {
    if ui.get_page() != 5 || SHOWN.replace(Some(c.journal_len)) == Some(c.journal_len) {
        return;
    }
    let l = ui.global::<Log>();
    let all = c.journal.read();
    let total = all.len();
    let lines = FILTER.with_borrow(|(q, p)| filter(all, q, *p));
    let limit = LIMIT.get();
    // «07.12.2026 22:24:04   текст» → «07.12 22:24:04» и «текст»
    let row = |s: &String| JournalRow {
        time: format!("{} {}", s.get(..5).unwrap_or_default(), s.get(11..19).unwrap_or_default()).into(),
        text: s.get(19..).unwrap_or(s).trim().into(),
        tone: match kind(s) {
            Kind::Plain => 0,
            Kind::Good => 3,
            Kind::Warn => 4,
            Kind::Bad => 5,
        },
    };
    put(l.get_rows(), |m| l.set_rows(m), lines.iter().rev().take(limit).map(row).collect());
    l.set_more(lines.len() > limit);
    l.set_summary(match (total, lines.len()) {
        (0, _) => t("Пока записей нет", "No entries yet").into(),
        (_, 0) => t("Ничего не найдено", "Nothing found").into(),
        (n, m) if n == m => tf!("Записей: {n}  ·  хранятся последние {KEEP}", "Entries: {n}  ·  the last {KEEP} are kept").into(),
        (n, m) => tf!("Записей: {n}, подходят: {m}", "Entries: {n}, matching: {m}").into(),
    });
}
