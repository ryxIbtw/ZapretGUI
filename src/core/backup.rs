//! Настройки одним файлом .zip: списки, IPSet, игровой фильтр, fake-файлы и настройки программы. Формат тот же, что у C#.
use super::control::{ACCENTS, THEMES};
use super::dt::Dt;
use super::lang::t;
use super::prefs::Prefs;
use super::theme::SCALES;
use super::zapret::Zapret;
use super::zip::{Archive, pack};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const MANIFEST: &str = "zapretgui-settings.txt";
const MAX_FILE: usize = 32 << 20;
const FLAG: &str = "check_updates.enabled";

/// Что переносится; путь к zapret, номер процесса и размер окна — нет.
const ON_OFF: [&str; 13] = [
    "CloseToTray", "Watchdog", "Simple", "AutoFix", "NotifyBroken", "GameQuiet", "IpsetAuto", "GuiAutoUpdate", "ZapretAutoUpdate", "Hotkey", "NoAnim",
    "WeeklySummary", "PickInside",
];
const OTHER: [&str; 20] = [
    "Strategy", "Theme", "Accent", "Lang", "Scale", "Tiles", "Actions", "Favorites", "Profiles", "ProfilesWs", "Profile", "NetProfiles", "Services",
    "AutoApps", "HotkeyKeys", "StatsKeep", "AccentCustom", "ScheduleDay", "ScheduleTime", "Scheme",
];

fn known(key: &str) -> bool {
    ON_OFF.contains(&key) || OTHER.contains(&key) || key.starts_with("Note:")
}

fn valid(key: &str, v: &str) -> bool {
    match key {
        "Theme" => THEMES.iter().any(|(k, _)| *k == v),
        "Accent" => ACCENTS.iter().any(|(k, _)| *k == v),
        "Scheme" => crate::theme::Scheme::parse(v).is_some(),
        "Lang" => v == "ru" || v == "en",
        "Scale" => v.parse().is_ok_and(|n| SCALES.contains(&n)),
        "Strategy" => !v.is_empty() && v.len() < 400 && !v.contains(|c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c)),
        "StatsKeep" => ["7", "30", "90"].contains(&v),
        "AccentCustom" => v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()),
        _ if ON_OFF.contains(&key) => v == "0" || v == "1",
        // остальное — списки и подписи: они проверяются там, где используются
        _ => v.chars().count() < 4000,
    }
}

/// Какие файлы папки zapret можно взять в архив и записать из него: чужих путей в архиве быть не должно.
fn allowed(name: &str) -> bool {
    let name = name.to_lowercase();
    let Some((dir, file)) = name.split_once('/') else { return false };
    let inside = |head: &str, tail: &str| file.len() > head.len() + tail.len() && file.starts_with(head) && file.ends_with(tail);
    !file.contains(['/', '\\', ':'])
        && !file.contains("..")
        && match dir {
            "lists" => inside("", "-user.txt") || file == "ipset-all.txt" || file == "ipset-all.txt.backup",
            "utils" => inside("", ".enabled"),
            "bin" => inside("active_", ".bin"),
            _ => false,
        }
}

pub fn default_name(now: Dt) -> String {
    format!("ZapretGUI-settings-{}.zip", &now.iso()[..10])
}

pub fn auto_dir(prefs: &Prefs) -> PathBuf {
    prefs.data_dir().join("backups")
}

pub fn export(z: &Zapret, prefs: &Prefs, to: &Path, now: Dt) -> Result<(), String> {
    let mut files = Vec::new();
    for dir in ["lists", "utils", "bin"] {
        for e in fs::read_dir(z.root.join(dir)).into_iter().flatten().flatten() {
            let name = format!("{dir}/{}", e.file_name().to_string_lossy());
            if allowed(&name) && e.path().is_file() {
                files.push((name, fs::read(e.path()).map_err(|e| e.to_string())?));
            }
        }
    }
    let flags: Vec<&str> = files.iter().filter_map(|(n, _)| n.strip_prefix("utils/")).collect();
    let mut m = format!(
        "format=1\r\napp={}\r\nzapret={}\r\ndate={}\r\nflags={}\r\n",
        env!("CARGO_PKG_VERSION"),
        z.version(),
        &now.iso()[..16],
        flags.join(",")
    );
    for (k, v) in prefs.all().into_iter().filter(|(k, _)| known(k)) {
        m += &format!("pref.{k}={}\r\n", v.replace(['\r', '\n'], ""));
    }
    files.push((MANIFEST.into(), m.into_bytes()));
    // сначала рядом: прежний файл не пропадёт, если место кончится
    let tmp = to.with_extension("zip.tmp");
    fs::write(&tmp, pack(&files, now)).and_then(|()| fs::rename(&tmp, to)).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        e.to_string()
    })
}

fn manifest(zip: &Archive) -> Result<BTreeMap<String, String>, String> {
    let bad = || t("Это не файл настроек ZapretGUI", "This is not a ZapretGUI settings file").to_string();
    let f = zip.find(MANIFEST).filter(|f| f.size <= MAX_FILE).ok_or_else(bad)?;
    let text = String::from_utf8_lossy(&zip.read(f)?).into_owned();
    Ok(text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim().into(), v.trim().into())).collect())
}

fn read_zip(path: &Path) -> Result<Vec<u8>, String> {
    if fs::metadata(path).is_ok_and(|m| m.len() > 200 << 20) {
        return Err(t("Файл слишком большой", "The file is too big").into());
    }
    fs::read(path).map_err(|e| e.to_string())
}

/// Что лежит в файле — для вопроса перед загрузкой.
pub fn describe(path: &Path) -> Result<String, String> {
    let bytes = read_zip(path)?;
    let not_ours = |_| t("Это не файл настроек ZapretGUI", "This is not a ZapretGUI settings file").to_string();
    let zip = Archive::open(&bytes).map_err(not_ours)?;
    let m = manifest(&zip)?;
    let get = |k: &str| m.get(k).map_or("?", String::as_str);
    let mut s = format!("{}{}  ·  ZapretGUI v{}  ·  zapret v{}\n\n", t("Сохранено: ", "Saved: "), get("date"), get("app"), get("zapret"));
    let names: Vec<String> = zip.files.iter().map(|f| f.name.to_lowercase()).filter(|n| allowed(n)).collect();
    let lists: Vec<&str> = names.iter().filter(|n| n.ends_with("-user.txt")).filter_map(|n| n.strip_prefix("lists/")).collect();
    let mut add = |on: bool, text: &str| if on { s += &format!("•  {text}\n") };
    add(!lists.is_empty(), &format!("{}{}", t("Свои списки: ", "User lists: "), lists.join(", ")));
    add(names.iter().any(|n| n.starts_with("lists/ipset-all")), "IPSet");
    add(names.iter().any(|n| n == "utils/game_filter.enabled"), t("Игровой фильтр и порты", "Game filter and ports"));
    add(names.iter().any(|n| n.starts_with("bin/")), t("Выбранные fake-файлы", "Selected fake files"));
    add(
        m.keys().any(|k| k.starts_with("pref.")),
        t(
            "Настройки программы: стратегия, тема, плитки, избранное, заметки, профили и другое",
            "App settings: strategy, theme, tiles, favorites, notes, profiles and more",
        ),
    );
    Ok(s)
}

/// Загружает настройки из файла. Ответ — где лежит копия прежних.
pub fn import(z: &Zapret, prefs: &mut Prefs, from: &Path, now: Dt) -> Result<PathBuf, String> {
    let bytes = read_zip(from)?;
    let zip = Archive::open(&bytes)?;
    let m = manifest(&zip)?;
    // всё читается до первой записи: повреждённый архив ничего не поменяет
    let mut files = Vec::new();
    for f in zip.files.iter().filter(|f| allowed(&f.name) && f.size <= MAX_FILE) {
        files.push((z.root.join(f.name.replace('/', "\\")), zip.read(f)?));
    }
    let dir = auto_dir(prefs);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let safety = dir.join(format!("before-import-{}.zip", now.iso().replace(':', "").replace(' ', "-")));
    export(z, prefs, &safety, now)?;
    let done = (|| {
        for (to, data) in files {
            fs::create_dir_all(to.parent().unwrap_or(&to)).and_then(|()| fs::write(&to, data)).map_err(|e| format!("{}: {e}", to.display()))?;
        }
        if let Some(flags) = m.get("flags") {
            let on = flags.split(',').any(|f| f.trim().eq_ignore_ascii_case(FLAG));
            z.set_updates_enabled(on).map_err(|e| e.to_string())?;
        }
        for (k, v) in &m {
            if let Some(k) = k.strip_prefix("pref.").filter(|k| known(k) && valid(k, v)) {
                prefs.set(k, v).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    })();
    z.refresh();
    done.map(|()| safety.clone())
        .map_err(|e: String| format!("{e}\n\n{}{}", t("Прежние настройки сохранены в ", "The previous settings are saved to "), safety.display()))
}
