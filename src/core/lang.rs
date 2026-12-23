//! Язык интерфейса: русский или английский.
use std::sync::atomic::{AtomicBool, Ordering};

static EN: AtomicBool = AtomicBool::new(false);

pub fn set_en(en: bool) {
    EN.store(en, Ordering::Relaxed);
}

pub fn is_en() -> bool {
    EN.load(Ordering::Relaxed)
}

/// Как format!, но текст — на нужном языке: сначала русский, потом английский.
#[macro_export]
macro_rules! tf {
    ($ru:literal, $en:literal $(, $a:expr)* $(,)?) => {
        if $crate::lang::is_en() { format!($en $(, $a)*) } else { format!($ru $(, $a)*) }
    };
}

/// Язык из настроек; если его не выбирали — как в Windows.
pub fn init(pref: Option<&str>) {
    use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
    set_en(match pref {
        Some(l) => l == "en",
        None => (unsafe { GetUserDefaultUILanguage() } & 0x3FF) != 0x19,
    });
}

pub fn t<'a>(ru: &'a str, en: &'a str) -> &'a str {
    if is_en() { en } else { ru }
}
