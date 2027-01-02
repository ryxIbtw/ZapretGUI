//! Обновление программы и zapret с GitHub. Скачанное сверяется с контрольной суммой до того, как что-то поменяется.
use super::lang::t;
use super::zapret::{Zapret, is_own};
use super::zip::Archive;
use super::{folder_acl, net, shell, sys};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

const APP_API: &str = "https://api.github.com/repos/ryxIbtw/ZapretGUI/releases";
const ZAPRET_API: &str = "https://api.github.com/repos/Flowseal/zapret-discord-youtube/releases";
const ZAPRET_VERSION: &str = "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/main/.service/version.txt";
const STEP: Duration = Duration::from_secs(20);

pub type Cancel<'a> = &'a dyn Fn() -> bool;

/// Чем проверить скачанный файл.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sum {
    /// GitHub её не дал: ставить можно, только если человек согласился.
    None,
    Known(String),
    /// Лежит в отдельном файле релиза.
    File(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sum: Sum,
}

// ---------- версии ----------

/// «v1.9.0b» → числа и хвост: 1.9.0 < 1.9.0b < 1.9.1 < 1.10.
fn version_key(v: &str) -> ([u32; 3], String) {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let end = v.find(|c: char| c != '.' && !c.is_ascii_digit()).unwrap_or(v.len());
    let mut n = v[..end].split('.').map(|p| p.parse().unwrap_or(0));
    ([(); 3].map(|()| n.next().unwrap_or(0)), v[end..].to_lowercase())
}

pub fn newer(remote: &str, local: &str) -> bool {
    version_key(remote) > version_key(local)
}

/// Первое число версии.
pub fn major(v: &str) -> u32 {
    version_key(v).0[0]
}

// ---------- что вышло ----------

fn json(text: &str) -> Result<serde_json::Value, String> {
    serde_json::from_str(text).map_err(|_| t("GitHub ответил непонятно", "GitHub gave an unexpected answer").into())
}

/// «sha256:abcd…» → «ABCD…» (64 знака).
fn digest(v: &serde_json::Value) -> Option<String> {
    let s = v["digest"].as_str()?.strip_prefix("sha256:")?;
    (s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| s.to_uppercase())
}

fn assets(v: &serde_json::Value) -> impl Iterator<Item = (&str, &str, &serde_json::Value)> {
    let all = v["assets"].as_array().map(Vec::as_slice).unwrap_or_default();
    all.iter().filter_map(|a| Some((a["name"].as_str()?, a["browser_download_url"].as_str().filter(|u| u.starts_with("https://"))?, a)))
}

pub fn parse_app(text: &str) -> Result<Release, String> {
    let v = json(text)?;
    let exe = assets(&v).find(|(n, ..)| *n == "ZapretGUI.exe");
    let (Some(tag), Some((_, url, a))) = (v["tag_name"].as_str(), exe) else {
        return Err(t("В релизе не найден ZapretGUI.exe", "ZapretGUI.exe not found in the release").into());
    };
    let file = assets(&v).find(|(n, ..)| *n == "ZapretGUI.exe.sha256").map(|(_, u, _)| Sum::File(u.into()));
    let sum = file.or_else(|| digest(a).map(Sum::Known)).unwrap_or(Sum::None);
    Ok(Release { version: tag.trim().trim_start_matches('v').into(), url: url.into(), sum })
}

pub fn parse_zapret(text: &str) -> Result<Release, String> {
    let v = json(text)?;
    let zip = assets(&v).find(|(_, u, _)| u.to_lowercase().ends_with(".zip"));
    let (Some(tag), Some((_, url, a))) = (v["tag_name"].as_str(), zip) else {
        return Err(t("Не удалось получить данные о релизе", "Could not read release info").into());
    };
    Ok(Release { version: tag.trim().into(), url: url.into(), sum: digest(a).map_or(Sum::None, Sum::Known) })
}

fn text(url: &str) -> Result<String, String> {
    let b = net::fetch(url, Duration::from_secs(10), 4 << 20, &|| false)?;
    Ok(String::from_utf8_lossy(&b).trim_start_matches('\u{feff}').into())
}

pub fn app_release() -> Result<Release, String> {
    parse_app(&text(&format!("{APP_API}/latest"))?)
}

pub fn zapret_release() -> Result<Release, String> {
    parse_zapret(&text(&format!("{ZAPRET_API}/latest"))?)
}

/// Релиз, из которого возвращать пропавшие файлы: той же версии, что стоит в папке. Не нашёлся — последний.
pub fn release_for(z: &Zapret) -> Result<Release, String> {
    if let Some(v) = same_version(z) {
        match zapret_at(&v) {
            Err(e) if e == NOT_FOUND => {}
            r => return r,
        }
    }
    zapret_release()
}

/// Релиз zapret с этим номером.
pub fn zapret_at(version: &str) -> Result<Release, String> {
    parse_zapret(&text(&format!("{ZAPRET_API}/tags/{version}"))?)
}

/// Такого релиза на GitHub нет.
pub const NOT_FOUND: &str = "HTTP 404";

/// Номер релиза, который стоит в папке. None — узнать нельзя.
pub fn same_version(z: &Zapret) -> Option<String> {
    let v = z.version();
    let ok = v.starts_with(|c: char| c.is_ascii_digit()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    // у пробных сборок zapret 2 в service.bat остался номер 1.10.4
    (ok && (z.generation() == Some(2)) == (major(&v) >= 2)).then_some(v)
}

/// Номер последней версии zapret — без обращения к API, у которого есть предел запросов.
pub fn zapret_version() -> Result<String, String> {
    let v = text(ZAPRET_VERSION)?.trim().to_string();
    if v.len() < 20 && v.starts_with(|c: char| c.is_ascii_digit()) { Ok(v) } else { Err(v.chars().take(80).collect()) }
}

/// Описание релиза программы (Markdown).
pub fn app_notes(version: &str) -> Option<String> {
    json(&text(&format!("{APP_API}/tags/v{version}")).ok()?).ok()?["body"].as_str().map(str::to_string)
}

/// Скачивает файл релиза и сверяет контрольную сумму. blind — человек согласился ставить без неё.
pub fn download(rel: &Release, blind: bool, cancelled: Cancel) -> Result<Vec<u8>, String> {
    let sum = match &rel.sum {
        Sum::Known(s) => Some(s.to_uppercase()),
        Sum::File(url) => {
            let s = text(url)?;
            let s = s.split(|c: char| !c.is_ascii_hexdigit()).find(|w| w.len() == 64).map(str::to_uppercase);
            let bad = || t("Файл контрольной суммы в релизе повреждён — обновление отменено", "The checksum file in the release is broken — update cancelled");
            Some(s.ok_or_else(bad)?)
        }
        Sum::None if blind => None,
        Sum::None => return Err(t("На GitHub нет контрольной суммы — установка отменена", "GitHub has no checksum — cancelled").into()),
    };
    let data = net::fetch(&rel.url, STEP, 300 << 20, cancelled)?;
    if sum.is_some_and(|s| sys::sha256(&data).as_ref() != Some(&s)) {
        return Err(t(
            "Контрольная сумма скачанного файла не совпала — установка отменена",
            "Checksum of the downloaded file does not match — cancelled",
        )
        .into());
    }
    Ok(data)
}

// ---------- сама программа ----------

fn with_tail(exe: &Path, tail: &str) -> PathBuf {
    let mut s = exe.as_os_str().to_owned();
    s.push(tail);
    s.into()
}

/// Прошлая версия программы: хранится рядом, чтобы можно было вернуться.
pub fn prev_path(exe: &Path) -> PathBuf {
    with_tail(exe, ".prev")
}

pub fn prev_version(exe: &Path) -> Option<String> {
    shell::file_version(&prev_path(exe))
}

/// Меняет файл программы на fresh; прежний становится .old. Запущенный файл Windows переименовать разрешает.
fn swap(exe: &Path, fresh: &Path) -> Result<(), String> {
    let old = with_tail(exe, ".old");
    let e = |e: std::io::Error| e.to_string();
    if old.exists() {
        fs::remove_file(&old).map_err(e)?; // остаток прошлого обновления
    }
    fs::rename(exe, &old).map_err(e)?;
    fs::rename(fresh, exe).map_err(|e| {
        let _ = fs::rename(&old, exe);
        e.to_string()
    })
}

pub fn install_app(exe: &Path, data: &[u8]) -> Result<(), String> {
    if data.len() < 32 * 1024 || !data.starts_with(b"MZ") {
        return Err(t("Скачанный файл не похож на программу — обновление отменено", "The downloaded file is not a program — update cancelled").into());
    }
    let fresh = with_tail(exe, ".new");
    fs::write(&fresh, data).map_err(|e| e.to_string())?;
    swap(exe, &fresh)
}

pub fn rollback(exe: &Path) -> Result<(), String> {
    let prev = prev_path(exe);
    if !prev.is_file() {
        return Err(t("Прошлая версия не сохранена", "No previous version saved").into());
    }
    swap(exe, &prev)
}

/// После перезапуска: .old становится .prev, недокачанное убирается.
pub fn cleanup_app(exe: &Path) {
    let _ = fs::remove_file(with_tail(exe, ".new"));
    let old = with_tail(exe, ".old");
    if old.is_file() {
        let _ = fs::rename(old, prev_path(exe)); // прежняя .prev заменяется
    }
}

// ---------- zapret ----------

/// Скачанный и проверенный zapret во временной папке; она убирается сама.
pub struct Package {
    pub work: PathBuf,
    /// Папка внутри архива, где лежит service.bat.
    pub src: PathBuf,
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.work);
    }
}

/// Скачать и проверить релиз. Сам zapret не меняется, поэтому обход в это время работает.
pub fn prepare(root: &Path, rel: &Release, blind: bool, cancelled: Cancel) -> Result<Package, String> {
    let zip = download(rel, blind, cancelled)?;
    unpack(&zip, folder_acl::new_work_dir(root)?)
}

/// Распаковывает архив в work и находит в нём zapret, который программа понимает.
pub fn unpack(zip: &[u8], work: PathBuf) -> Result<Package, String> {
    let mut p = Package { src: work.join("x"), work };
    let zip = Archive::open(zip)?;
    if zip.files.iter().map(|f| f.size as u64).sum::<u64>() > 1 << 30 {
        return Err(t("Архив слишком большой", "The archive is too big").into());
    }
    for f in &zip.files {
        // «..» и «C:» в имени вывели бы файл за пределы папки
        if f.name.split('/').any(|s| s.is_empty() || s == "." || s == ".." || s.contains([':', '\0'])) {
            return Err(t("В архиве недопустимое имя файла", "The archive has a forbidden file name").into());
        }
        let to = p.src.join(f.name.replace('/', "\\"));
        fs::create_dir_all(to.parent().unwrap_or(&p.src)).map_err(|e| e.to_string())?;
        fs::write(&to, zip.read(f)?).map_err(|e| format!("{}: {e}", f.name))?;
    }
    p.src = root_in(&p.src, 3).ok_or_else(|| t("В архиве нет service.bat", "service.bat not found in the archive").to_string())?;
    let z = Zapret::new(&p.src);
    if !z.is_supported() {
        return Err(t(
            "Эту версию zapret ZapretGUI пока не понимает. Сначала обновите ZapretGUI. Обход остался как был.",
            "ZapretGUI doesn't understand this zapret version yet. Update ZapretGUI first. The bypass is unchanged.",
        )
        .into());
    }
    Ok(p)
}

fn root_in(dir: &Path, depth: u32) -> Option<PathBuf> {
    if dir.join("service.bat").is_file() {
        return Some(dir.into());
    }
    let dirs = fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir());
    if depth == 0 { None } else { dirs.into_iter().find_map(|d| root_in(&d, depth - 1)) }
}

/// Все файлы папки, пути — от неё.
fn files_in(dir: &Path) -> Vec<PathBuf> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
        for p in fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()) {
            if p.is_dir() {
                walk(root, &p, out);
            } else if let Ok(rel) = p.strip_prefix(root) {
                out.push(rel.into());
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out
}

/// Копирование с ожиданием: только что остановленный winws или антивирус может ещё держать файл.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    for i in 0.. {
        match fs::copy(from, to) {
            Ok(_) => break,
            Err(_) if i < 10 => std::thread::sleep(Duration::from_millis(500)),
            Err(e) => return Err(format!("{}{}: {e}", t("Файл занят: ", "File is in use: "), to.display())),
        }
    }
    Ok(())
}

/// Первая установка или пропавшие файлы: то, что уже лежит в папке, не меняется. Ответ — какие файлы есть в релизе.
pub fn copy_missing(p: &Package, dir: &Path) -> Result<Vec<String>, String> {
    let (now, fresh) = (Zapret::new(dir).generation(), Zapret::new(&p.src).generation());
    if now.is_some() && now != fresh {
        return Err(t(
            "Не получилось подобрать файлы: в релизе другая версия zapret, она не подходит к вашей папке. Обновите zapret целиком: «Настройки» → «Обслуживание» → «Обновить zapret».",
            "Could not find matching files: the release has another zapret version that doesn't fit your folder. Update the whole zapret: Settings → Maintenance → Update zapret.",
        )
        .into());
    }
    let all = files_in(&p.src);
    for rel in &all {
        let to = dir.join(rel);
        // выключенную настройку (нет файла utils\*.enabled) сама программа не включает
        if (to.exists() || now.is_some() && is_switch(rel)) && is_user_file(dir, rel) {
            continue;
        }
        // пустой файл — то, что оставил антивирус
        if fs::metadata(&to).map_or(true, |m| m.len() == 0) {
            copy(&p.src.join(rel), &to)?;
        }
    }
    Ok(all.iter().map(|r| r.to_string_lossy().to_lowercase()).collect())
}

/// Настройка service.bat, которую включает само наличие файла.
fn is_switch(rel: &Path) -> bool {
    let s = rel.to_string_lossy().to_lowercase();
    s.starts_with("utils\\") && s.ends_with(".enabled")
}

/// Своё у человека: списки, IPSet, выбранные fake-файлы, включённые настройки (utils\*.enabled).
fn is_user_file(root: &Path, rel: &Path) -> bool {
    if is_switch(rel) {
        return true; // и новые из релиза сами не включаются
    }
    let s = rel.to_string_lossy().to_lowercase();
    let Some((dir, name)) = s.rsplit_once('\\') else { return false };
    let own = dir == "lists" && (name.ends_with("-user.txt") || name == "ipset-all.txt" || name == "ipset-all.txt.backup")
        || dir == "bin" && name.starts_with("active_") && name.ends_with(".bin");
    own && root.join(rel).exists()
}

/// Раскладывает файлы релиза поверх папки zapret; обход уже остановлен. Не получилось — возвращает всё как было.
/// Ответ — свои стратегии, перенесённые в old-strategies, потому что формат zapret сменился.
pub fn apply(z: &Zapret, p: &Package) -> Result<Vec<String>, String> {
    let backup = p.work.join("backup");
    let mut rels = files_in(&p.src);
    rels.retain(|r| !is_user_file(&z.root, r));
    // service.bat, где номер версии, — последним: если выключат компьютер, программа снова предложит обновиться
    rels.sort_by_key(|r| r.to_string_lossy().eq_ignore_ascii_case("service.bat"));
    for r in &rels {
        let now = z.root.join(r);
        if now.is_file() {
            copy(&now, &backup.join(r))?;
        }
    }
    let (mut moved, mut touched) = (Vec::new(), Vec::new());
    let done = replace(z, p, &rels, &mut moved, &mut touched);
    z.refresh();
    let e = match done {
        Ok(own) => return Ok(own),
        Err(e) => e,
    };
    let left = undo(&z.root, &backup, &touched, &moved);
    if left.is_empty() {
        return Err(format!("{e}\n\n{}", t("Прежняя версия zapret возвращена.", "The previous zapret version is restored.")));
    }
    // вернулось не всё — копии прежних файлов остаются
    let kept = z.root.join(format!("update-backup-{}", super::dt::Dt::now().iso().replace([':', ' '], "-")));
    let kept = if fs::rename(&backup, &kept).is_ok() { kept.display().to_string() } else { "?".into() };
    Err(format!(
        "{e}\n\n{}{}\n{}{kept}",
        t("Не удалось вернуть файлы: ", "Could not restore: "),
        left.join(", "),
        t("Прежние файлы лежат в папке ", "The previous files are in ")
    ))
}

type Moved = Vec<(PathBuf, PathBuf)>;

fn replace(z: &Zapret, p: &Package, rels: &[PathBuf], moved: &mut Moved, touched: &mut Vec<PathBuf>) -> Result<Vec<String>, String> {
    let to_v2 = Zapret::new(&p.src).is_v2();
    let fresh: Vec<String> = Zapret::new(&p.src).strategies().iter().map(|s| s.to_lowercase()).collect();
    let version = z.version();
    let archive = format!("v{}", if version.is_empty() { "unknown" } else { &version });
    let mut own = Vec::new();
    // возврат с zapret 2 на 1.x: по этим файлам папка считалась бы второй версией
    if !to_v2 {
        for name in ["bin\\winws2.exe", "lua"] {
            let from = z.root.join(name);
            if !from.exists() {
                continue;
            }
            let dir = z.root.join("old-strategies").join(&archive);
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let last = from.file_name().unwrap_or_default().to_string_lossy().to_string();
            let to = (1..).map(|i| dir.join(if i == 1 { last.clone() } else { format!("{last} ({i})") })).find(|p| !p.exists()).unwrap_or_default();
            fs::rename(&from, &to).map_err(|e| format!("{name}: {e}"))?;
            moved.push((from, to));
        }
    }
    // стратегии, которых больше нет в релизе, не удаляются, а переносятся в old-strategies\v<старая версия>
    for s in z.strategies() {
        let text = z.strategy_text(&s).unwrap_or_default();
        let mine = is_own(&text);
        // чужие .bat не трогаем; свои остаются — кроме написанных для другого поколения zapret: у 1.x и 2 разный формат
        let outdated = to_v2 != text.to_lowercase().contains("winws2");
        if fresh.contains(&s.to_lowercase()) || !mine && !s.to_lowercase().starts_with("general") || mine && !outdated {
            continue;
        }
        let dir = z.root.join("old-strategies").join(if mine { format!("{archive}-custom") } else { archive.clone() });
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let free = |i: u32| dir.join(if i == 1 { format!("{s}.bat") } else { format!("{s} ({i}).bat") });
        let to = (1..).map(free).find(|p| !p.exists()).unwrap_or_default();
        let from = z.root.join(format!("{s}.bat"));
        fs::rename(&from, &to).map_err(|e| format!("{s}.bat: {e}"))?;
        moved.push((from, to));
        if mine {
            own.push(s);
        }
    }
    for r in rels {
        touched.push(r.clone());
        copy(&p.src.join(r), &z.root.join(r))?;
    }
    Ok(own)
}

/// Возвращает папку, какой она была до обновления. Ответ — что вернуть не удалось.
fn undo(root: &Path, backup: &Path, touched: &[PathBuf], moved: &Moved) -> Vec<String> {
    let mut left = Vec::new();
    for r in touched {
        let (now, was) = (root.join(r), backup.join(r));
        let same = || matches!((fs::read(&was), fs::read(&now)), (Ok(a), Ok(b)) if a == b);
        let ok = if was.is_file() { same() || copy(&was, &now).is_ok() } else { !now.exists() || fs::remove_file(&now).is_ok() };
        if !ok {
            left.push(r.display().to_string());
        }
    }
    let back = moved.iter().filter(|(from, to)| fs::rename(to, from).is_err());
    left.extend(back.map(|(from, _)| from.display().to_string()));
    left
}

/// Что вышло из обновления zapret.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Updated {
    pub error: Option<String>,
    /// Свои стратегии, которые больше не подходят.
    pub moved: Vec<String>,
    /// Обход снова включён: стратегия и процесс (None у службы).
    pub started: Option<(String, Option<u32>)>,
    /// Обход не включился обратно — почему. Файлы при этом могли обновиться.
    pub not_started: Option<String>,
}

/// Обновляет скачанным: выключить обход, заменить файлы, включить обратно. on — что работало до этого.
/// Обход включается и после неудачи: прежние файлы к этому времени возвращены.
pub fn run(
    z: &Zapret,
    p: Package,
    on: Option<(String, bool)>,
    stop: impl FnOnce(),
    start: impl FnOnce(&str, bool) -> Result<Option<u32>, String>,
) -> Updated {
    stop();
    let mut out = Updated::default();
    match apply(z, &p) {
        Ok(moved) => out.moved = moved,
        Err(e) => out.error = Some(e),
    }
    if let Some((mut name, service)) = on {
        if !z.strategies().contains(&name) {
            name = "general".into();
        }
        match start(&name, service) {
            Ok(pid) => out.started = Some((name, pid)),
            Err(e) => out.not_started = Some(e),
        }
    }
    out
}

/// Убирает временные папки прерванных обновлений: только свои и старше часа.
pub fn cleanup_work(root: &Path) -> Vec<String> {
    let mut gone = Vec::new();
    for e in fs::read_dir(root).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let old = || e.metadata().and_then(|m| m.created()).ok().and_then(|c| c.elapsed().ok()).is_some_and(|d| d.as_secs() >= 3600);
        if name.starts_with(".zapretgui-tmp-") && e.path().is_dir() && old() && fs::remove_dir_all(e.path()).is_ok() {
            gone.push(name);
        }
    }
    gone
}
