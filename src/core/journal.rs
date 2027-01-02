//! Журнал событий: что и когда делала программа. Файл events.log, последние ~500 записей.
use super::{append_line, dt::Dt, lang::t, read_text};
use std::path::PathBuf;

pub const KEEP: usize = 500;

/// Значение, которое то и дело скачет: новым считается, только если продержалось две проверки подряд.
#[derive(Default)]
pub struct SteadyValue {
    known: Option<String>,
    pending: Option<String>,
}

impl SteadyValue {
    /// true — значение сменилось всерьёз (самое первое — сразу).
    pub fn changed(&mut self, v: &str) -> bool {
        if self.known.as_deref() == Some(v) {
            self.pending = None;
            return false;
        }
        if self.known.is_some() && self.pending.as_deref() != Some(v) {
            self.pending = Some(v.into());
            return false;
        }
        self.known = Some(v.into());
        self.pending = None;
        true
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

pub struct Journal {
    pub path: PathBuf,
}

/// Причина падения одной строкой: что случилось и где.
pub fn crash_text(what: &str, place: &str) -> String {
    let what = what.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{}{} | {place}", t("Программа упала: ", "The app crashed: "), if what.is_empty() { "?" } else { &what })
}

impl Journal {
    /// Записывает событие и возвращает готовую строку.
    pub fn add(&self, text: &str) -> String {
        let line = format!("{}   {}", Dt::now().ru(), text.replace(['\r', '\n'], " "));
        let _ = append_line(&self.path, &line);
        // файл не растёт бесконечно: когда записей стало втрое больше нормы, остаются последние KEEP
        if std::fs::metadata(&self.path).is_ok_and(|m| m.len() > 150 * 1024)
            && let Ok(text) = read_text(&self.path)
        {
            let all: Vec<&str> = text.lines().collect();
            if all.len() > KEEP {
                let _ = std::fs::write(&self.path, all[all.len() - KEEP..].join("\r\n") + "\r\n");
            }
        }
        line
    }

    pub fn read(&self) -> Vec<String> {
        let text = read_text(&self.path).unwrap_or_default();
        let all: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        all[all.len().saturating_sub(KEEP)..].iter().map(|s| s.to_string()).collect()
    }
}

/// Как показать запись: обычная, хорошая новость, предупреждение, ошибка.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Good,
    Warn,
    Bad,
}

const ERRORS: [&str; 7] = ["ошибк", "error", "не удалось", "failed", "could not", "не помог", "didn't help"];
const PROBLEMS: [&str; 14] = [
    "завершился", "exited", "сбой", "problem", "не открыва", "doesn't open", "2/3", "1/3", "0/3", "проблем",
    "нет интернета", "no internet", "только российские", "only russian",
];
const GOOD: [&str; 7] = ["обход включён", "bypass on", "снова работает", "works again", "заработало", "обновлён", "updated"];

pub fn kind(line: &str) -> Kind {
    let l = line.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| l.contains(w));
    if has(&ERRORS) {
        Kind::Bad
    } else if has(&PROBLEMS) {
        Kind::Warn
    } else if has(&GOOD) {
        Kind::Good
    } else {
        Kind::Plain
    }
}

/// Записи, где есть query (большие и маленькие буквы не важны), от старых к новым.
pub fn filter(lines: Vec<String>, query: &str, problems: bool) -> Vec<String> {
    let q = query.trim().to_lowercase();
    lines.into_iter().filter(|l| l.to_lowercase().contains(&q) && (!problems || matches!(kind(l), Kind::Bad | Kind::Warn))).collect()
}

/// Убирает из текста имя пользователя: отчёты показывают другим людям.
pub fn hide_profile(text: &str) -> String {
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    hide_user(text, &var("USERPROFILE"), &var("USERNAME"))
}

/// Папка пользователя → %USERPROFILE%, «КОМПЬЮТЕР\имя» и «Users\имя» → «\%USERNAME%». Большие и маленькие буквы не важны.
pub fn hide_user(text: &str, profile: &str, user: &str) -> String {
    let text = if profile.len() > 3 { replace_word(text, profile, "%USERPROFILE%") } else { text.into() };
    if user.chars().count() < 3 { text } else { replace_word(&text, &format!("\\{user}"), "\\%USERNAME%") }
}

fn replace_word(text: &str, what: &str, with: &str) -> String {
    let what: Vec<char> = what.chars().collect();
    let all: Vec<char> = text.chars().collect();
    let same = |a: &char, b: &char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let (mut out, mut i) = (String::with_capacity(text.len()), 0);
    while i < all.len() {
        let end = i + what.len();
        let hit = end <= all.len() && all[i..end].iter().zip(&what).all(|(a, b)| same(a, b));
        // «\ryx» не должно задеть «\ryxfiles»
        if hit && !all.get(end).is_some_and(|c| c.is_alphanumeric() || *c == '_') {
            out += with;
            i = end;
        } else {
            out.push(all[i]);
            i += 1;
        }
    }
    out
}
