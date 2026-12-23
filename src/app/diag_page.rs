//! Страница «Диагностика»: проверки и исправления идут в фоне.
use zcore::{lang::t, tf};
use super::engine::{App, with_app};
#[cfg(not(feature = "demo"))]
use super::bypass;
#[cfg(feature = "demo")]
use super::demo as bypass;
use super::home_page::put;
use super::tray;
use crate::{Diag, DiagRow, MainWindow};
use slint::ComponentHandle;
use zcore::diag::{Item, Level};
use zcore::dt::Dt;
use zcore::journal::hide_profile;
use zcore::pick::format_speed;
use zcore::sys;

#[derive(Default)]
pub struct State {
    items: Vec<Item>,
    /// Идёт проверка или исправление.
    running: bool,
    measuring: bool,
    note: String,
    tone: i32,
}

impl State {
    fn say(&mut self, text: impl Into<String>, tone: i32) {
        (self.note, self.tone) = (text.into(), tone);
    }
}

pub fn connect(ui: &MainWindow) {
    let d = ui.global::<Diag>();
    d.on_run(|| with_app(run));
    d.on_fix(|i| with_app(|a| fix(a, i as usize)));
    d.on_speed(|| with_app(speed));
    d.on_save(|| with_app(save));
    d.on_clear_discord(|| {
        with_app(|a| {
            if a.diag.running {
                return;
            }
            a.diag.running = true;
            a.diag.say(t("Чищу кэш Discord…", "Clearing the Discord cache…"), 1);
            a.work(bypass::clear_discord, |a, n| {
                a.diag.running = false;
                if n > 0 { a.diag.say(t("Кэш Discord очищен", "Discord cache cleared"), 2) } else { a.diag.say(t("Discord не найден", "Discord not found"), 4) }
            });
        })
    });
}

fn run(a: &mut App) {
    if a.diag.running {
        return;
    }
    a.diag.running = true;
    a.diag.say(t("Проверяю…", "Checking…"), 1);
    let (z, accepted) = (a.c.z.clone(), a.c.prefs.get_or("TunAccepted", ""));
    a.work(
        move || bypass::diagnose(&z, &std::env::current_exe().unwrap_or_default(), &accepted),
        |a, items| {
            a.diag.running = false;
            let count = |l: Level| items.iter().filter(|i| i.level == l).count();
            match (count(Level::Bad), count(Level::Warn)) {
                (0, 0) => a.diag.say(t("Всё в порядке", "Everything looks good"), 3),
                (bad, warn) => a.diag.say(tf!("Проблем: {bad}, предупреждений: {warn}", "Problems: {bad}, warnings: {warn}"), if bad > 0 { 5 } else { 4 }),
            }
            a.diag.items = items;
        },
    );
}

fn fix(a: &mut App, i: usize) {
    let Some(fix) = a.diag.items.get(i).and_then(|i| i.fix.clone()).filter(|_| !a.diag.running) else { return };
    a.diag.running = true;
    a.diag.say(t("Исправляю…", "Fixing…"), 1);
    let z = a.c.z.clone();
    a.work(
        move || bypass::fix(&fix, &z),
        |a, r| {
            a.diag.running = false;
            match r {
                Ok(()) => run(a),
                Err(e) => a.diag.say(e, 5),
            }
        },
    );
}

fn speed(a: &mut App) {
    if a.diag.measuring {
        return;
    }
    a.diag.measuring = true;
    a.work(bypass::speed, |a, v| {
        a.diag.measuring = false;
        match v {
            Some(v) => {
                let mbit = format!("{:.1}", v * 8.0 / 1024.0).replace('.', ",");
                a.diag.say(tf!("Скорость с серверов YouTube: около {} ({mbit} Мбит/с)", "Speed from YouTube servers: about {} ({mbit} Mbit/s)", format_speed(v)), 2);
            }
            None => a.diag.say(t("Серверы YouTube не ответили", "YouTube servers did not respond"), 5),
        }
    });
}

/// Отчёт для поддержки: все проверки и последние записи журнала.
fn save(a: &mut App) {
    let now = Dt::now();
    let mut s = tf!("Диагностика  ·  {}\r\n{}\r\n\r\n", "Diagnostics  ·  {}\r\n{}\r\n\r\n", &now.ru()[..16], a.c.journal_header());
    for i in &a.diag.items {
        let mark = match i.level {
            Level::Ok => "[ok]   ",
            Level::Warn => "[!]    ",
            Level::Bad => t("[ПРОБЛЕМА] ", "[PROBLEM] "),
        };
        let detail = if i.detail.is_empty() { String::new() } else { format!(" — {}", i.detail) };
        s += &format!("{mark}{}{detail}\r\n", i.title);
    }
    let log = a.c.journal.read();
    s += &tf!("\r\nЖурнал (последние записи):\r\n{}\r\n", "\r\nLog (latest entries):\r\n{}\r\n", log[log.len().saturating_sub(40)..].join("\r\n"));
    save_text(a, "zapretgui-diagnostics", s);
}

/// Спрашивает, куда сохранить, и записывает текст без имени пользователя.
pub fn save_text(a: &App, name: &str, text: String) {
    let (owner, name) = (tray::window_handle(), format!("{name}-{}.txt", &Dt::now().iso()[..10]));
    a.work(
        move || {
            let path = sys::ask_save_path(owner, &name)?;
            let r = std::fs::write(&path, format!("\u{feff}{}", hide_profile(&text)));
            Some(r.map(|()| path).map_err(|e| e.to_string()))
        },
        |a, r| match r {
            Some(Ok(path)) => a.say(&tf!("Сохранено: {}", "Saved: {}", path.display()), false),
            Some(Err(e)) => a.say(&tf!("Не сохранилось: {e}", "Could not save: {e}"), true),
            None => {}
        },
    );
}

pub fn sync(ui: &MainWindow, s: &State) {
    let d = ui.global::<Diag>();
    d.set_running(s.running);
    d.set_measuring(s.measuring);
    d.set_summary(s.note.as_str().into());
    d.set_summary_tone(s.tone);
    let row = |i: &Item| DiagRow {
        title: i.title.as_str().into(),
        detail: i.detail.as_str().into(),
        tone: match i.level {
            Level::Ok => 3,
            Level::Warn => 4,
            Level::Bad => 5,
        },
        button: i.fix.as_ref().map(|f| f.text()).unwrap_or_default().into(),
    };
    put(d.get_rows(), |m| d.set_rows(m), s.items.iter().map(row).collect());
}
