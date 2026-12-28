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
use zcore::diag::{HostsDiff, Item, Level};
use zcore::dt::Dt;
use zcore::journal::hide_profile;
use zcore::net_check::speed_words;
use zcore::pick::format_speed;
use zcore::sys;

#[derive(Default)]
pub struct State {
    items: Vec<Item>,
    /// Идёт проверка или исправление.
    running: bool,
    measuring: bool,
    /// Окно «Файл hosts»; None внутри — ещё скачивается.
    hosts: Option<Option<Result<HostsDiff, String>>>,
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
    d.on_check_hosts(|| {
        with_app(|a| {
            a.diag.hosts = Some(None);
            // окно могли закрыть, не дождавшись
            a.work(bypass::check_hosts, |a, r| if let Some(h) = &mut a.diag.hosts { *h = Some(r) });
        })
    });
    d.on_close_hosts(|| with_app(|a| a.diag.hosts = None));
    d.on_copy_hosts(|| {
        with_app(|a| {
            if let Some(Some(Ok(h))) = &a.diag.hosts {
                super::pick_page::copy(a, &(h.lines.join("\r\n") + "\r\n"), t("Строки скопированы", "Lines copied"));
            }
        })
    });
    d.on_open_hosts(|| {
        with_app(|a| {
            if !bypass::open_hosts() {
                a.say(t("Блокнот не открылся", "Notepad did not open"), true);
            }
        })
    });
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
                a.diag.say(tf!("{} — примерно, по картинкам YouTube: около {} ({mbit} Мбит/с)", "{} — roughly, by YouTube images: about {} ({mbit} Mbit/s)", speed_words(v), format_speed(v)), 2);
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

/// Что сказать о файле hosts и каким цветом.
fn hosts_text(h: &Option<Result<HostsDiff, String>>) -> (String, i32) {
    let d = match h {
        None => return (t("Скачиваю список Flowseal и сверяю…", "Downloading Flowseal's list and comparing…").into(), 1),
        Some(Err(e)) => return (tf!("Сверить не вышло: {e}", "Could not compare: {e}"), 5),
        Some(Ok(d)) => d,
    };
    if d.lines.is_empty() && d.other.is_empty() {
        return (t("Всё на месте: адреса из списка Flowseal уже есть в вашем файле.", "All set: your file already has the addresses from Flowseal's list.").into(), 3);
    }
    let mut parts = Vec::new();
    if !d.missing.is_empty() {
        let all: Vec<String> = d.missing.iter().map(|(g, n)| format!("{g} — {n}")).collect();
        parts.push(tf!("Не хватает сайтов: {}.", "Missing sites: {}.", all.join(", ")));
    }
    if !d.other.is_empty() {
        let more = if d.other.len() > 4 { "…" } else { "" };
        parts.push(tf!("Другие адреса в вашем файле у {}{more} — эти старые строки нужно убрать.", "Your file has other addresses for {}{more} — remove those old lines.", d.other[..d.other.len().min(4)].join(", ")));
    }
    (parts.join(" "), 4)
}

pub fn sync(ui: &MainWindow, s: &State) {
    let d = ui.global::<Diag>();
    d.set_hosts_open(s.hosts.is_some());
    if let Some(h) = &s.hosts {
        let (text, tone) = hosts_text(h);
        d.set_hosts_text(text.into());
        d.set_hosts_tone(tone);
        let lines = if let Some(Ok(h)) = h { h.lines.join("\n") } else { String::new() };
        d.set_hosts_lines(lines.into());
        d.set_hosts_differs(matches!(h, Some(Ok(h)) if !h.lines.is_empty() || !h.other.is_empty()));
    }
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
