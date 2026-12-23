//! Первый запуск: куда поставить zapret и переезд программы в его папку.
use super::lang::t;
use super::shell::same_path;
use super::sys::file_sha256;
use super::zapret::Zapret;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn empty_or_missing(dir: &Path) -> bool {
    !dir.exists() || fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none())
}

/// Выбрана папка picked. В ней уже zapret, или она пустая — она и есть; в ней чужие файлы — вложенная «zapret».
pub fn install_target(picked: &Path) -> Result<PathBuf, String> {
    let sub = picked.join("zapret");
    let ok = |p: &Path| Zapret::is_valid_root(p) || empty_or_missing(p);
    if picked.parent().is_some() && ok(picked) || Zapret::is_valid_root(picked) {
        Ok(picked.into())
    } else if ok(&sub) {
        Ok(sub)
    } else {
        Err(format!(
            "{}{}{}",
            t("В папке ", "The folder "),
            picked.display(),
            t(" уже есть папка zapret с другими файлами. Выберите другую.", " already has a zapret folder with other files. Pick another one.")
        ))
    }
}

/// Готовая папка zapret: выбранная или «zapret» внутри неё.
pub fn existing_root(picked: &Path) -> Option<PathBuf> {
    [picked.to_path_buf(), picked.join("zapret")].into_iter().find(|p| Zapret::is_valid_root(p))
}

/// Почему zapret в этой папке может не работать.
pub fn path_warning(dir: &Path) -> Option<&'static str> {
    let s = dir.to_string_lossy().to_lowercase();
    if s.contains(|c: char| ('а'..='я').contains(&c) || c == 'ё') {
        return Some(t(
            "В пути есть русские буквы — zapret в такой папке может не работать. Лучше выбрать, например, диск C:.",
            "The path has Cyrillic letters — zapret may not work there. Better pick, e.g., drive C:.",
        ));
    }
    let cloud = std::env::var("OneDrive").unwrap_or_default().to_lowercase();
    let cloud = cloud.trim_end_matches('\\');
    (!cloud.is_empty() && format!("{s}\\").starts_with(&format!("{cloud}\\"))).then(|| {
        t(
            "Это папка OneDrive — zapret в ней не работает. Лучше выбрать, например, диск C:.",
            "This is a OneDrive folder — zapret doesn't work there. Better pick, e.g., drive C:.",
        )
    })
}

/// Копирует программу в папку zapret. None — она уже там. Старая копия остаётся, её уберёт новая.
pub fn copy_app(exe: &Path, dir: &Path) -> Result<Option<PathBuf>, String> {
    let from = exe.parent().unwrap_or(exe);
    if same_path(from, dir) {
        return Ok(None);
    }
    let to = dir.join("ZapretGUI.exe");
    fs::copy(exe, &to).map_err(|e| e.to_string())?;
    // переносной режим: файл настроек едет тоже, старый остаётся
    let (ini, new) = (from.join("ZapretGUI.ini"), dir.join("ZapretGUI.ini"));
    if ini.is_file() && !new.exists() {
        fs::copy(ini, new).map_err(|e| e.to_string())?;
    }
    Ok(Some(to))
}

/// Убирает старую копию после переезда — только если это точно та же программа. true — убрана, None — трогать нечего.
pub fn remove_old_copy(old: &Path, me: &Path) -> Option<bool> {
    let exe = old.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if !exe || !old.is_file() || same_path(old, me) {
        return None;
    }
    let sum = file_sha256(old)?;
    if file_sha256(me)? != sum {
        return Some(false);
    }
    // старая копия может ещё закрываться
    Some((0..10).any(|i| {
        std::thread::sleep(Duration::from_millis(if i == 0 { 0 } else { 500 }));
        fs::remove_file(old).is_ok()
    }))
}
