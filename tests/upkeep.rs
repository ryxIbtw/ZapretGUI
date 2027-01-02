//! Обновления, резервная копия, переезд, обслуживание. Всё во временных папках; «GitHub» — свой сервер на этом компьютере.
use std::fs;
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zcore::control::*;
use zcore::dt::Dt;
use zcore::prefs::Prefs;
use zcore::update::*;
use zcore::zapret::Zapret;
use zcore::zip::{Archive, pack};
use zcore::{backup, place, shell, sys};

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Tmp {
    fn new(name: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("zapretgui-rs-u-{}-{name}", std::process::id()));
        fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    fn put(&self, rel: &str, text: &str) -> &Self {
        let f = self.0.join(rel);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(f, text).unwrap();
        self
    }
    fn text(&self, rel: &str) -> String {
        fs::read_to_string(self.0.join(rel)).unwrap_or_else(|_| "—".into())
    }
    /// Все файлы с содержимым.
    fn all(&self) -> Vec<(String, String)> {
        fn walk(root: &Path, d: &Path, out: &mut Vec<(String, String)>) {
            for p in fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) {
                if p.is_dir() { walk(root, &p, out) } else {
                    out.push((p.strip_prefix(root).unwrap().display().to_string(), String::from_utf8_lossy(&fs::read(&p).unwrap()).into_owned()));
                }
            }
        }
        let mut v = Vec::new();
        walk(&self.0, &self.0, &mut v);
        v.sort();
        v
    }
}

fn bat(exe: &str, tail: &str) -> String {
    format!("@echo off\r\nstart \"zapret\" /min \"%BIN%{exe}\" --wf-tcp=80,443 ^\r\n--filter-tcp=443 {tail}\r\n")
}
fn service(v: &str) -> String {
    format!("@echo off\r\nset \"LOCAL_VERSION={v}\"\r\n")
}

/// Установленный zapret 1.9.0 со своими списками, настройками и своей стратегией.
fn old_zapret(name: &str) -> (Tmp, Zapret) {
    let t = Tmp::new(name);
    t.put("service.bat", &service("1.9.0")).put("bin/winws.exe", "old").put("bin/ACTIVE_GAME_UDP.bin", "mine");
    t.put("general.bat", &bat("winws.exe", "old")).put("general (OLD).bat", &bat("winws.exe", "gone"));
    t.put("general (моя).bat", &(":: ZapretGUI-custom\r\n".to_string() + &bat("winws.exe", "own"))).put("чужой.bat", "echo hi");
    t.put("lists/list-general.txt", "old.com").put("lists/list-general-user.txt", "my.com").put("lists/ipset-all.txt", "1.2.3.4");
    let z = Zapret::new(&t.0);
    (t, z)
}

fn release(exe: &str, v: &str) -> Vec<(String, Vec<u8>)> {
    let files = [
        ("service.bat", service(v)), ("general.bat", bat(exe, "new")), ("general (NEW).bat", bat(exe, "new")),
        ("bin/ACTIVE_GAME_UDP.bin", "theirs".into()), ("lists/list-general.txt", "new.com".into()),
        ("lists/list-general-user.txt", "theirs.com".into()), ("lists/ipset-all.txt", "9.9.9.9".into()),
        ("lists/list-new.txt", "fresh".into()), ("utils/check_updates.enabled", "ENABLED".into()),
    ];
    let mut v: Vec<_> = files.into_iter().map(|(n, t)| (format!("zapret-1/{n}"), t.into_bytes())).collect();
    v.push((format!("zapret-1/bin/{exe}"), b"new".to_vec()));
    v
}

fn package(t: &Tmp, exe: &str, v: &str) -> Package {
    let work = t.0.join(".zapretgui-tmp-test");
    fs::create_dir_all(&work).unwrap();
    unpack(&pack(&release(exe, v), Dt::now()), work).unwrap()
}

#[test]
fn versions() {
    assert!(newer("1.9.1", "1.9.0") && newer("1.10", "1.9.9") && newer("1.9.0b", "1.9.0") && newer("2.0.0", "") && newer("v4.0.1", "4.0.0"));
    assert!(!newer("1.9.0", "1.9.0b") && !newer("3.2.5", "4.0.0") && !newer("2.0", "2.0.0") && !newer("", "1"));
    assert_eq!((major("v3.2.5"), major("")), (3, 0));
}

#[test]
fn releases() {
    let sum = "a".repeat(64);
    let json = |extra: &str| format!(
        r#"{{"tag_name":"v4.1.0","assets":[{{"name":"ZapretGUI.exe","browser_download_url":"https://x/e.exe","digest":"sha256:{sum}"}}{extra}]}}"#
    );
    let r = parse_app(&json("")).unwrap();
    assert_eq!((r.version.as_str(), r.url.as_str(), r.sum), ("4.1.0", "https://x/e.exe", Sum::Known(sum.to_uppercase())));
    let r = parse_app(&json(r#",{"name":"ZapretGUI.exe.sha256","browser_download_url":"https://x/s"}"#)).unwrap();
    assert_eq!(r.sum, Sum::File("https://x/s".into()));
    assert!(parse_app(r#"{"tag_name":"v1","assets":[]}"#).is_err() && parse_app("<html>").is_err());
    // адрес без https не годится
    assert!(parse_zapret(r#"{"tag_name":"2.1","assets":[{"name":"z.zip","browser_download_url":"http://x/z.zip"}]}"#).is_err());
    let r = parse_zapret(r#"{"tag_name":"2.1","assets":[{"name":"z.rar","browser_download_url":"https://x/z.rar"},{"name":"z.zip","browser_download_url":"https://x/z.zip","digest":null}]}"#).unwrap();
    assert_eq!((r.version.as_str(), r.url.as_str(), r.sum), ("2.1", "https://x/z.zip", Sum::None));
}

#[test]
fn archives() {
    let files = vec![("a/б.txt".to_string(), "привет ".repeat(500).into_bytes()), ("empty".into(), vec![])];
    let mut z = pack(&files, Dt::now());
    let a = Archive::open(&z).unwrap();
    assert!(z.len() < 1000 && a.files.iter().map(|f| (f.name.clone(), a.read(f).unwrap())).eq(files));
    assert!(Archive::open(b"PK").is_err() && Archive::open(&z[..z.len() - 30]).is_err());
    z[45] ^= 0x55; // испорчены данные
    let a = Archive::open(&z).unwrap();
    assert!(a.read(&a.files[0]).is_err());
    // имена, которые вывели бы файл за пределы папки
    let t = Tmp::new("slip");
    for bad in ["../evil.bat", "x/../../evil.bat", "C:/evil.bat", "/evil.bat", "x\\..\\..\\evil.bat"] {
        assert!(unpack(&pack(&[(bad.into(), b"x".to_vec())], Dt::now()), t.0.join("w")).is_err(), "{bad}");
    }
    assert_eq!(t.all(), []);
}

#[test]
fn update_keeps_own_files() {
    let (t, z) = old_zapret("keep");
    assert_eq!(z.version(), "1.9.0");
    assert_eq!(apply(&z, &package(&t, "winws.exe", "1.9.1")).unwrap(), Vec::<String>::new());
    assert_eq!(z.version(), "1.9.1");
    assert_eq!(z.strategies(), ["general", "general (NEW)", "general (моя)", "чужой"]);
    assert!(t.text("general.bat").contains("new") && t.text("old-strategies/v1.9.0/general (OLD).bat").contains("gone"));
    let keep = ["lists/list-general-user.txt", "lists/ipset-all.txt", "bin/ACTIVE_GAME_UDP.bin"].map(|f| t.text(f));
    assert_eq!(keep, ["my.com", "1.2.3.4", "mine"]);
    assert_eq!(["lists/list-general.txt", "lists/list-new.txt", "bin/winws.exe"].map(|f| t.text(f)), ["new.com", "fresh", "new"]);
    assert!(!z.updates_enabled(), "настройку из релиза включать нельзя");
    assert!(!t.0.join(".zapretgui-tmp-test").exists());
}

#[test]
fn update_to_v2_moves_own_strategies() {
    let (t, z) = old_zapret("v2");
    t.put("old-strategies/v1.9.0-custom/general (моя).bat", "ещё раньше");
    assert_eq!(apply(&z, &package(&t, "winws2.exe", "2.0.0")).unwrap(), ["general (моя)"]);
    assert!(t.text("old-strategies/v1.9.0-custom/general (моя) (2).bat").contains("own"));
    assert_eq!(t.text("old-strategies/v1.9.0-custom/general (моя).bat"), "ещё раньше");
    assert_eq!(t.text("чужой.bat"), "echo hi");
}

/// Возврат с zapret 2 на 1.x: файлы, по которым узнаётся вторая версия, и свои стратегии для неё уходят в old-strategies.
#[test]
fn back_from_v2_to_v1() {
    let (t, z) = old_zapret("back");
    let own2 = ":: ZapretGUI-custom\r\n".to_string() + &bat("winws2.exe", "own");
    t.put("service.bat", &service("2.0.0")).put("bin/winws2.exe", "two").put("lua/blobs.lua", "lua").put("general (моя 2).bat", &own2);
    assert_eq!((z.generation(), z.version()), (Some(2), "2.0.0".into()));
    let before = t.all();

    // не вышло — всё как было, вместе с папкой lua
    let lock = fs::OpenOptions::new().read(true).share_mode(1).open(t.0.join("lists/list-general.txt")).unwrap();
    assert!(apply(&z, &package(&t, "winws.exe", "1.9.0")).unwrap_err().contains("Прежняя версия zapret возвращена"));
    drop(lock);
    assert_eq!(t.all(), before);

    assert_eq!(apply(&z, &package(&t, "winws.exe", "1.9.0")).unwrap(), ["general (моя 2)"]);
    assert_eq!((z.generation(), z.version(), z.is_v2()), (Some(1), "1.9.0".into(), false));
    let old = ["winws2.exe", "lua/blobs.lua"].map(|f| t.text(&format!("old-strategies/v2.0.0/{f}")));
    assert_eq!(old, ["two", "lua"]);
    assert!(t.0.join("general (моя).bat").exists() && t.text("old-strategies/v2.0.0-custom/general (моя 2).bat").contains("winws2"));
    assert_eq!(["lists/list-general-user.txt", "lists/ipset-all.txt"].map(|f| t.text(f)), ["my.com", "1.2.3.4"]);
}

/// Файл занят посреди обновления: всё возвращается, как было, и обход включается снова.
#[test]
fn failed_update_is_undone() {
    let (t, z) = old_zapret("undo");
    let before = t.all();
    let p = package(&t, "winws.exe", "1.9.1");
    // общий доступ только на чтение: скопировать файл можно, заменить — нет
    let lock = fs::OpenOptions::new().read(true).share_mode(1).open(t.0.join("lists/list-general.txt")).unwrap();
    let stopped = std::cell::Cell::new(false);
    let r = run(&z, p, Some(("general (OLD)".into(), true)), || stopped.set(true), |name, service| {
        assert!(stopped.get() && service && name == "general (OLD)");
        Ok(None)
    });
    drop(lock);
    let e = r.error.unwrap();
    assert!(e.contains("Файл занят") && e.contains("Прежняя версия zapret возвращена"), "{e}");
    assert_eq!(r.started, Some(("general (OLD)".into(), None)));
    let files = |v: Vec<(String, String)>| v.into_iter().filter(|(n, _)| !n.starts_with("old-strategies")).collect::<Vec<_>>();
    assert_eq!(files(t.all()), before);
}

#[test]
fn unknown_zapret_is_refused() {
    let t = Tmp::new("unknown");
    let zip = |files: &[(&str, &str)]| pack(&files.iter().map(|(n, d)| (n.to_string(), d.as_bytes().to_vec())).collect::<Vec<_>>(), Dt::now());
    let e = |z: Vec<u8>| unpack(&z, t.0.join("w")).err().unwrap();
    assert!(e(zip(&[("readme.txt", "x")])).contains("service.bat"));
    assert!(e(zip(&[("service.bat", "x"), ("bin/winws3.exe", "x"), ("general.bat", "start winws3.exe")])).contains("не понимает"));
    assert!(!t.0.join("w").exists());
}

#[test]
fn missing_files_only() {
    let (t, _) = old_zapret("missing");
    fs::remove_file(t.0.join("bin/winws.exe")).unwrap();
    t.put("general.bat", "");
    let files = copy_missing(&package(&t, "winws.exe", "1.9.1"), &t.0).unwrap();
    assert!(files.contains(&r"bin\winws.exe".to_string()) && !files.contains(&"чужой.bat".to_string()));
    assert_eq!((t.text("bin/winws.exe"), t.text("lists/list-general.txt"), t.text("lists/list-general-user.txt")), ("new".into(), "old.com".into(), "my.com".into()));
    assert!(t.text("general.bat").contains("new"));
    assert!(!t.0.join("utils/check_updates.enabled").exists(), "выключенная проверка обновлений сама не включается");
    // а при первой установке настройки берутся из релиза
    let new = Tmp::new("missing-new");
    copy_missing(&package(&t, "winws.exe", "1.9.1"), &new.0).unwrap();
    assert!(new.0.join("utils/check_updates.enabled").exists());
}

/// В папку zapret 1.x файлы от zapret 2 не попадают, даже если winws.exe удалил антивирус.
#[test]
fn missing_files_of_the_same_zapret() {
    let (t, z) = old_zapret("gen");
    fs::remove_file(t.0.join("bin/winws.exe")).unwrap();
    assert_eq!((z.generation(), same_version(&z)), (Some(1), Some("1.9.0".into())));
    let before = t.all();
    let e = copy_missing(&package(&t, "winws2.exe", "2.0.0"), &t.0).unwrap_err();
    assert!(e.contains("Обновить zapret"), "{e}");
    assert_eq!(t.all(), before);

    let version = |service: &str, exe: &str| {
        let t = Tmp::new("ver");
        t.put("service.bat", service).put(&format!("bin/{exe}"), "x");
        same_version(&Zapret::new(&t.0))
    };
    assert_eq!(version(&service("2.0.0"), "winws2.exe"), Some("2.0.0".into()));
    assert_eq!(version(&service("1.9.0b"), "winws.exe"), Some("1.9.0b".into()));
    // у пробных сборок zapret 2 номер от 1.x: такой релиз не подойдёт
    assert_eq!(version(&service("1.10.4"), "winws2.exe"), None);
    assert_eq!(version("@echo off", "winws.exe"), None);
    assert_eq!(version(&service("1/../x"), "winws.exe"), None);
    let empty = Tmp::new("ver0");
    assert_eq!(Zapret::new(&empty.0).generation(), None);
}

/// ZapretGUI 4.3.0 могла положить winws2.exe в папку 1.x: обновление всё равно убирает старые свои стратегии.
#[test]
fn update_heals_a_mixed_folder() {
    let (t, z) = old_zapret("mixed");
    t.put("bin/winws2.exe", "x").put("general (моя 2).bat", &(":: ZapretGUI-custom\r\n".to_string() + &bat("winws2.exe", "own")));
    assert_eq!(apply(&z, &package(&t, "winws2.exe", "2.0.0")).unwrap(), ["general (моя)"]);
    assert!(t.0.join("general (моя 2).bat").exists());
}

#[test]
fn app_swap_and_back() {
    let t = Tmp::new("app");
    let exe = t.0.join("ZapretGUI.exe");
    t.put("ZapretGUI.exe", "v1").put("ZapretGUI.exe.old", "лишнее");
    assert!(install_app(&exe, b"<html>").is_err() && t.text("ZapretGUI.exe") == "v1");
    let fresh = [b"MZ".to_vec(), vec![b'2'; 40_000]].concat();
    install_app(&exe, &fresh).unwrap();
    assert_eq!((fs::read(&exe).unwrap(), t.text("ZapretGUI.exe.old")), (fresh.clone(), "v1".into()));
    cleanup_app(&exe);
    assert_eq!(t.text("ZapretGUI.exe.prev"), "v1");
    rollback(&exe).unwrap();
    cleanup_app(&exe);
    assert_eq!((t.text("ZapretGUI.exe"), fs::read(prev_path(&exe)).unwrap()), ("v1".into(), fresh));
    assert!(rollback(&t.0.join("нет.exe")).is_err());
    assert_eq!(prev_version(&exe), None);
    let v = shell::file_version(&sys::system_dir().join("cmd.exe"));
    assert!(v.as_deref().is_some_and(|v| v.starts_with("10.") || v.starts_with("6.2.")), "{v:?}"); // без отметки в манифесте Windows отвечает 6.2
}

/// Отдаёт файлы по одному соединению на запрос.
fn server(files: Vec<(&'static str, Vec<u8>)>) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let mut s = s.unwrap();
            let mut buf = [0; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let path = String::from_utf8_lossy(&buf[..n]).split(' ').nth(1).unwrap_or("").to_string();
            let file = files.iter().find(|(p, _)| *p == path);
            let (code, body) = file.map_or((404, &[][..]), |(_, b)| (200, b));
            let _ = s.write_all(format!("HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
            let _ = s.write_all(body);
        }
    });
    url
}

#[test]
fn download_checks_the_sum() {
    let data = vec![7u8; 300_000];
    let sum = sys::sha256(&data).unwrap();
    let url = server(vec![("/f", data.clone()), ("/sum", format!("{}  ZapretGUI.exe\n", sum.to_lowercase()).into_bytes()), ("/bad", b"nothing".to_vec())]);
    let get = |sum: Sum, blind| download(&Release { version: "1".into(), url: format!("{url}/f"), sum }, blind, &|| false);
    assert_eq!(get(Sum::Known(sum.clone()), false).unwrap(), data);
    assert_eq!(get(Sum::File(format!("{url}/sum")), false).unwrap(), data);
    assert!(get(Sum::Known("0".repeat(64)), true).unwrap_err().contains("не совпала"));
    assert!(get(Sum::File(format!("{url}/bad")), true).unwrap_err().contains("повреждён"));
    assert!(get(Sum::None, false).is_err() && get(Sum::None, true).is_ok());
    let r = Release { version: "1".into(), url: format!("{url}/нет"), sum: Sum::None };
    assert_eq!(download(&r, true, &|| false).unwrap_err(), "HTTP 404");
    let r = Release { url: format!("{url}/f"), ..r };
    assert_eq!(download(&r, true, &|| true).unwrap_err(), "Отменено");
}

#[test]
fn backup_there_and_back() {
    let (t, z) = old_zapret("backup");
    t.put("ZapretGUI.ini", "Strategy=general\r\nTheme=dark\r\nRoot=C:\\\\x\r\nNote:general=моя заметка\r\nScale=125\r\n").put("utils/game_filter.enabled", "all");
    let mut p = Prefs::open(&t.0);
    let file = t.0.join("мои.zip");
    backup::export(&z, &p, &file, Dt::now()).unwrap();
    let what = backup::describe(&file).unwrap();
    assert!(what.contains("zapret v1.9.0") && what.contains("list-general-user.txt") && what.contains("Игровой фильтр") && what.contains("IPSet"), "{what}");

    t.put("lists/list-general-user.txt", "другое").put("utils/check_updates.enabled", "x");
    for (k, v) in [("Theme", "light"), ("Note:general", ""), ("Root", "D:\\y")] {
        p.set(k, v).unwrap();
    }
    let safety = backup::import(&z, &mut p, &file, Dt::now()).unwrap();
    assert_eq!((t.text("lists/list-general-user.txt"), p.get_or("Theme", ""), p.get_or("Note:general", "")), ("my.com".into(), "dark".into(), "моя заметка".into()));
    assert_eq!(p.get_or("Root", ""), "D:\\y"); // путь к zapret у каждого компьютера свой
    assert!(!z.updates_enabled());
    // копия прежних настроек тоже загружается
    backup::import(&z, &mut p, &safety, Dt::now().add_secs(5)).unwrap();
    assert_eq!((t.text("lists/list-general-user.txt"), p.get_or("Theme", ""), z.updates_enabled()), ("другое".into(), "light".into(), true));
}

#[test]
fn foreign_backup_changes_nothing_extra() {
    let (t, z) = old_zapret("foreign");
    t.put("ZapretGUI.ini", "Theme=dark\r\n");
    let mut p = Prefs::open(&t.0);
    let file = t.0.join("b.zip");
    let m = "format=1\nflags=\npref.Theme=зелёная\npref.Scale=1000\npref.Watchdog=yes\npref.Root=C:\\evil\npref.RunPid=5\npref.Accent=blue\n";
    let bad = ["lists/../evil.txt", "bin/winws.exe", "service.bat", "utils/x/a.enabled", "lists/c:-user.txt", "../lists/a-user.txt"];
    let mut files: Vec<_> = bad.iter().map(|n| (n.to_string(), b"evil".to_vec())).collect();
    files.push(("zapretgui-settings.txt".into(), m.as_bytes().to_vec()));
    fs::write(&file, pack(&files, Dt::now())).unwrap();
    backup::import(&z, &mut p, &file, Dt::now()).unwrap();
    assert!(t.all().iter().all(|(_, text)| text != "evil"));
    assert_eq!(p.all().into_iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>(), ["Accent=blue", "Theme=dark"]);
    fs::write(&file, "не архив").unwrap();
    assert!(backup::describe(&file).unwrap_err().contains("не файл настроек") && backup::import(&z, &mut p, &file, Dt::now()).is_err());
}

#[test]
fn portable_mode() {
    let t = Tmp::new("portable");
    // свой раздел реестра только для этой проверки
    let key = format!(r"Software\ZapretGUI-test-{}", std::process::id());
    let mut p = Prefs::Registry { key: key.clone() };
    p.set("Theme", "dark").unwrap();
    // папка данных у реестра настоящая, поэтому туда проверка не ходит: начинаем с файла
    p.wipe();
    assert_eq!(Prefs::Registry { key: key.clone() }.get("Theme"), None);
    p.set("Theme", "light").unwrap();
    assert_eq!((p.get("Theme"), Prefs::Registry { key }.get("Theme")), (None, None));

    t.put("a/ZapretGUI.ini", "Theme=amoled\r\n").put("a/ZapretGUI-data/stats.tsv", "s");
    let mut p = Prefs::open(&t.0.join("a"));
    fs::create_dir_all(t.0.join("b")).unwrap();
    p.to_ini(&t.0.join("b")).unwrap();
    assert_eq!((Prefs::open(&t.0.join("b")).get_or("Theme", ""), t.text("b/ZapretGUI-data/stats.tsv")), ("amoled".into(), "s".into()));
    p.wipe();
    assert!(!t.0.join("b/ZapretGUI.ini").exists() && t.0.join("a/ZapretGUI.ini").exists());
    assert!(fs::read_dir(t.0.join("b")).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with("ZapretGUI.ini.deleted")));
}

#[test]
fn where_to_install() {
    let (t, _) = old_zapret("place");
    assert_eq!(place::install_target(&t.0).unwrap(), t.0);
    assert_eq!(place::existing_root(&t.0), Some(t.0.clone()));
    let d = Tmp::new("place2");
    assert_eq!(place::install_target(&d.0).unwrap(), d.0); // пустая
    d.put("чужое.txt", "x");
    assert_eq!(place::install_target(&d.0).unwrap(), d.0.join("zapret"));
    d.put("zapret/чужое.txt", "x");
    assert!(place::install_target(&d.0).is_err() && place::existing_root(&d.0).is_none());
    assert_eq!(place::install_target(Path::new(r"C:\")).map(|p| p.ends_with("zapret")), Ok(true));
    assert!(place::path_warning(Path::new(r"C:\Игры")).is_some() && place::path_warning(Path::new(r"C:\zapret")).is_none());

    d.put("from/ZapretGUI.exe", "app").put("from/ZapretGUI.ini", "a=1");
    let old = d.0.join("from/ZapretGUI.exe");
    let new = place::copy_app(&old, &t.0).unwrap().unwrap();
    assert_eq!((t.text("ZapretGUI.exe"), t.text("ZapretGUI.ini")), ("app".into(), "a=1".into()));
    assert_eq!(place::copy_app(&new, &t.0), Ok(None));
    assert_eq!(place::remove_old_copy(&new, &new), None);
    d.put("other.exe", "другая программа");
    assert_eq!((place::remove_old_copy(&d.0.join("other.exe"), &new), place::remove_old_copy(&old, &new)), (Some(false), Some(true)));
    assert!(d.0.join("other.exe").exists() && !old.exists());
}

#[test]
fn shortcut_is_written() {
    let t = Tmp::new("lnk");
    let lnk = t.0.join("Zapret GUI.lnk");
    assert!(shell::shortcut(&lnk, &sys::system_dir().join("cmd.exe")));
    assert!(fs::metadata(&lnk).unwrap().len() > 100);

    // «Удалить всё» убирает только свои ярлыки
    let exe = t.put("my/ZapretGUI.exe", "x").0.join("my/ZapretGUI.exe");
    assert_eq!(shell::remove_shortcut(&lnk, &exe), Ok(false));
    assert!(lnk.exists(), "ведёт на другую программу");
    let own = t.0.join("own.lnk");
    assert!(shell::shortcut(&own, &exe));
    assert_eq!(shell::shortcut_target(&own).and_then(|p| p.canonicalize().ok()), exe.canonicalize().ok());
    assert_eq!((shell::remove_shortcut(&own, &exe), own.exists()), (Ok(true), false));
    assert_eq!(shell::remove_shortcut(&own, &exe), Ok(false));
    t.put("text.lnk", "не ярлык");
    assert_eq!(shell::remove_shortcut(&t.0.join("text.lnk"), &exe), Ok(false));
}

// ---------- решения ----------

struct Fake {
    t: Tmp,
    c: Control,
    seen: Seen,
}

fn control(name: &str, ini: &str, on: bool) -> Fake {
    let (t, z) = old_zapret(name);
    t.put("ZapretGUI.ini", &format!("Strategy=general\r\n{}", ini.replace('/', "\r\n")));
    let seen = Seen { pids: if on { vec![7] } else { vec![] }, ..Default::default() };
    let mut c = Control::new(Prefs::open(&t.0), Arc::new(z), &seen);
    c.app_dir = t.0.clone();
    c.window_opened();
    c.effects();
    Fake { t, c, seen }
}

fn rel(v: &str, sum: bool) -> Release {
    Release { version: v.into(), url: "https://x".into(), sum: if sum { Sum::Known("A".repeat(64)) } else { Sum::None } }
}

impl Fake {
    fn says(&mut self, part: &str) -> bool {
        self.c.effects().iter().any(|e| matches!(e, Effect::Say(s, _) if s.contains(part)))
    }
    fn yes(&mut self) {
        let last = self.c.dialog().unwrap().buttons.len() - 1;
        self.c.answer(Dt::now(), last);
    }
}

#[test]
fn zapret_update_flow() {
    let mut f = control("flow", "RunPid=7/RunStrategy=general (OLD)", true);
    f.c.press_setting(Setting::UpdateZapret);
    f.c.press_setting(Setting::UpdateZapret); // второй щелчок не ищет ещё раз
    let found = f.c.effects().into_iter().filter(|e| matches!(e, Effect::FindRelease(Target::Zapret, false))).count();
    assert_eq!(found, 1);
    f.c.release_found(Target::Zapret, false, Ok(rel("1.9.0", true)));
    assert!(f.says("Установлена последняя версия: v1.9.0") && f.c.dialog().is_none());
    f.c.release_found(Target::Zapret, false, Err("нет сети".into()));
    assert!(f.says("нет сети"));

    f.c.release_found(Target::Zapret, false, Ok(rel("1.9.1", false)));
    assert!(f.c.dialog().unwrap().text.contains("нет контрольной суммы"));
    f.c.answer(Dt::now(), 0);
    assert!(f.c.effects().is_empty() && !f.c.busy());
    f.c.release_found(Target::Zapret, false, Ok(rel("1.9.1", true)));
    f.yes();
    let on = Some(("general (OLD)".to_string(), false));
    assert_eq!(f.c.effects(), [Effect::Job(Job::Zapret(rel("1.9.1", true), on))]);
    assert!(f.c.busy() && f.c.headline().title.contains("Обновляю zapret"));

    // пока обновляется, сторож молчит
    f.c.tick(Dt::now(), &Seen::default(), || false);
    assert_eq!(f.c.effects(), []);
    f.c.strategy_news(); // как при запуске: запомнить, что было
    apply(&f.c.z, &package(&f.t, "winws.exe", "1.9.1")).unwrap();
    f.seen.pids = vec![9];
    let done = Updated { started: Some(("general".into(), Some(9))), moved: vec!["своя".into()], ..Default::default() };
    f.c.job_done(Dt::now(), JobDone { zapret: done, ..Default::default() }, &f.seen);
    assert!(!f.c.busy() && f.c.running());
    assert_eq!(f.c.prefs.get_or("RunPid", ""), "9");
    assert!(f.c.dialog().unwrap().text.contains("своя"));
    f.yes();
    let d = f.c.dialog().unwrap();
    assert!(d.title.contains("v1.9.1") && d.text.contains("general (NEW)") && d.text.contains(r"old-strategies\v1.9.0"), "{}", d.text);
    f.yes();
    let s = f.c.setup().unwrap();
    assert_eq!(f.c.strategies.iter().zip(&s.on).filter(|(_, on)| **on).map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["general (NEW)"]);
}

/// Выбранной стратегии не стало: программа называет её один раз и напоминает, пока строку не закроют.
#[test]
fn lost_strategy() {
    let mut f = control("lost", "", false);
    let old = "general (OLD)".to_string();
    f.c.select(&old);
    f.c.strategy_news();
    f.c.release_found(Target::Zapret, false, Ok(rel("1.9.1", true)));
    f.yes();
    f.c.effects();
    apply(&f.c.z, &package(&f.t, "winws.exe", "1.9.1")).unwrap();
    f.c.job_done(Dt::now(), JobDone::default(), &f.seen);
    let text = f.c.top_banner().unwrap().0.text.clone();
    assert!(text.contains(&old) && text.contains("«general»"), "{text}");
    assert!(f.c.dialog().unwrap().text.starts_with(&format!("Вашей стратегии «{old}» больше нет")));
    assert_eq!((f.c.selected.as_str(), f.c.prefs.get_or("Strategy", "")), ("general", old.clone()));

    // следующий запуск: строка на месте, пока её не закроют
    let again = |f: &Fake| {
        let mut c = Control::new(Prefs::open(&f.t.0), f.c.z.clone(), &Seen::default());
        c.launched("x");
        c
    };
    let mut c = again(&f);
    assert!(c.top_banner().unwrap().0.text.contains(&old));
    c.close_banner();
    assert!(again(&f).top_banner().is_none());
    // выбор той же «general» значит, что замену одобрили
    c.select("general");
    assert_eq!(c.prefs.get_or("Strategy", ""), "general");
}

/// Обновление не удалось и обход не включился: ошибка показана, обход поднимет сторож.
#[test]
fn failed_zapret_update() {
    let mut f = control("fail", "", true);
    f.c.release_found(Target::Zapret, false, Ok(rel("1.9.1", true)));
    f.yes();
    f.c.effects();
    let r = JobDone { zapret: Updated { error: Some("диск полон".into()), ..Default::default() }, ..Default::default() };
    f.c.job_done(Dt::now(), r, &Seen::default());
    assert!(f.c.effects().iter().any(|e| matches!(e, Effect::Failed(_, s) if s == "диск полон")));
    f.c.tick(Dt::now(), &Seen::default(), || false);
    assert!(f.c.effects().iter().any(|e| matches!(e, Effect::Start(..))));
}

/// Файлы обновились, а обход не включился: это не «обновление не удалось», и к прошлой версии можно вернуться.
#[test]
fn updated_but_not_started() {
    let (t, z) = old_zapret("nostart");
    let r = run(&z, package(&t, "winws.exe", "1.9.1"), Some(("general (OLD)".into(), false)), || (), |_, _| Err("драйвер занят".into()));
    assert_eq!((r.error, r.started, r.not_started), (None, None, Some("драйвер занят".into())));

    let mut f = control("nostart2", "ZapretAutoUpdate=1", true);
    let update = |f: &mut Fake, v: &str| {
        f.yes();
        f.c.effects();
        apply(&f.c.z, &package(&f.t, "winws.exe", v)).unwrap();
        let r = JobDone { zapret: Updated { not_started: Some("драйвер занят".into()), ..Default::default() }, ..Default::default() };
        f.c.job_done(Dt::now(), r, &Seen::default());
        let text = f.c.effects().into_iter().find_map(|e| if let Effect::NotStarted(_, s) = e { Some(s) } else { None }).unwrap();
        while f.c.dialog().is_some() {
            f.c.answer(Dt::now(), 0);
        }
        text
    };
    f.c.release_found(Target::Zapret, false, Ok(rel("1.9.1", true)));
    let text = update(&mut f, "1.9.1");
    assert!(text.contains("v1.9.1") && text.contains("драйвер занят") && text.contains("верните прошлый zapret"), "{text}");
    assert_eq!((f.c.prefs.get_or("ZapretPrev", ""), f.c.new_zapret()), ("1.9.0".into(), None));
    // и после возврата плохая версия сама не поставится снова
    f.c.past_found(Ok(rel("1.9.0", true)));
    let text = update(&mut f, "1.9.0");
    assert!(text.contains("v1.9.0") && !text.contains("прошлый zapret"), "{text}");
    assert_eq!((f.c.prefs.get_or("ZapretAutoUpdate", ""), f.c.prefs.get_or("ZapretSkip", "")), ("0".into(), "1.9.1".into()));
}

#[test]
fn updates_by_themselves() {
    // ничего не включено: только строка на главной и одно уведомление из трея
    let mut f = control("auto", "", false);
    f.c.tick(Dt::now(), &f.seen, || false);
    assert!(!f.c.effects().contains(&Effect::CheckUpdates));
    f.c.press_setting(Setting::CheckUpdates);
    f.c.checked(Dt::now(), Sites { ms: vec![Some(1); 6], net: true, ..Default::default() });
    let now = Dt::now();
    let asks = |c: &mut Control, at| {
        c.tick(at, &Seen::default(), || true);
        c.effects().contains(&Effect::CheckUpdates)
    };
    assert_eq!([0, 100, 86_000, 86_500].map(|s| asks(&mut f.c, now.add_secs(s))), [true, false, false, true]);
    f.c.window_closed();
    for expected in [1, 0] {
        f.c.updates_seen(Some("1.9.1".into()), Some(rel("4.0.0", true)));
        assert_eq!(f.c.effects().iter().filter(|e| matches!(e, Effect::Notify(..))).count(), expected);
    }
    assert_eq!(f.c.top_banner().unwrap().0.action, Some(BannerAction::Update(Target::Zapret)));
    f.c.updates_seen(None, None);
    assert!(f.c.top_banner().is_none());

    // автообновление: без контрольной суммы — никогда
    let mut f = control("auto2", "GuiAutoUpdate=1/ZapretAutoUpdate=1", false);
    f.c.updates_seen(None, Some(rel("99.0.0", false)));
    assert!(!f.c.busy() && f.c.top_banner().is_some());
    f.c.updates_seen(Some("1.9.1".into()), None);
    assert_eq!(f.c.effects(), [Effect::FindRelease(Target::Zapret, true)]);
    f.c.release_found(Target::Zapret, true, Ok(rel("1.9.1", false)));
    assert!(!f.c.busy() && f.c.dialog().is_none());
    f.c.release_found(Target::Zapret, true, Ok(rel("1.9.1", true)));
    assert_eq!(f.c.effects(), [Effect::Job(Job::Zapret(rel("1.9.1", true), None))]);

    let mut f = control("auto3", "GuiAutoUpdate=1", true);
    f.c.updates_seen(None, Some(rel("99.0.0", true)));
    assert_eq!(f.c.effects(), [Effect::Job(Job::App(rel("99.0.0", true)))]);
    f.c.job_done(Dt::now(), JobDone::default(), &f.seen);
    assert_eq!(f.c.effects(), [Effect::Exit(true)]);
}

#[test]
fn previous_version() {
    let mut f = control("prev", "GuiAutoUpdate=1", false);
    f.c.press_setting(Setting::Rollback);
    assert!(f.says("не сохранена"));
    f.t.put("bin/winws2.exe", "x");
    f.c.prev_seen(Some("2.9.0".into()));
    f.c.press_setting(Setting::Rollback);
    f.yes();
    assert!(f.c.dialog().unwrap().text.contains("не умеет работать с zapret 2"));
    f.yes();
    assert_eq!(f.c.effects(), [Effect::Rollback]);
    f.c.rolled_back(Ok(()));
    assert_eq!((f.c.effects(), f.c.prefs.get_or("GuiAutoUpdate", "")), (vec![Effect::Exit(true)], "0".into()));
}

/// Прошлый zapret запоминается при обновлении; после возврата программа не ставит новый сама и не напоминает о нём.
#[test]
fn previous_zapret() {
    let mut f = control("zback", "ZapretAutoUpdate=1", true);
    f.c.press_setting(Setting::ZapretBack);
    assert!(f.says("неизвестна"));
    let done = |f: &mut Fake, v: &str| {
        f.c.strategy_news();
        apply(&f.c.z, &package(&f.t, "winws.exe", v)).unwrap();
        f.c.job_done(Dt::now(), JobDone::default(), &f.seen);
        while f.c.dialog().is_some() {
            f.c.answer(Dt::now(), 0);
        }
    };
    f.c.release_found(Target::Zapret, false, Ok(rel("1.9.1", true)));
    f.yes();
    assert!(f.c.headline().title.contains("Обновляю"));
    done(&mut f, "1.9.1");
    assert_eq!(f.c.prefs.get_or("ZapretPrev", ""), "1.9.0");

    f.c.effects();
    f.c.press_setting(Setting::ZapretBack);
    f.c.press_setting(Setting::ZapretBack); // второй щелчок ничего не делает
    let asked: Vec<_> = f.c.effects().into_iter().filter(|e| matches!(e, Effect::FindPast(_))).collect();
    assert_eq!(asked, [Effect::FindPast("1.9.0".into())]);
    f.c.past_found(Err(NOT_FOUND.into()));
    assert!(f.says("на GitHub больше нет") && f.c.dialog().is_none());
    f.c.past_found(Ok(rel("1.9.0", true)));
    let text = f.c.dialog().unwrap().text.clone();
    assert!(text.contains("v1.9.0 вместо v1.9.1") && text.contains("Автообновление zapret выключится"), "{text}");
    f.c.answer(Dt::now(), 0);
    assert!(!f.c.busy(), "отказ ничего не меняет");
    f.c.past_found(Ok(rel("1.9.0", true)));
    f.yes();
    assert!(f.c.headline().title.contains("Возвращаю"));
    done(&mut f, "1.9.0");
    let p = |n: &str| f.c.prefs.get_or(n, "");
    assert_eq!((p("ZapretAutoUpdate"), p("ZapretPrev"), p("ZapretSkip")), ("0".into(), String::new(), "1.9.1".into()));
    f.c.updates_seen(Some("1.9.1".into()), None);
    assert!(f.c.new_zapret().is_none() && f.c.top_banner().is_none());
    f.c.updates_seen(Some("1.9.2".into()), None);
    assert_eq!(f.c.new_zapret(), Some("1.9.2"), "следующую версию предложить можно");
}

#[test]
fn remove_everything_asks_twice() {
    let mut f = control("remove", "", true);
    f.c.press_setting(Setting::Remove);
    assert!(f.c.dialog().unwrap().danger && f.c.dialog().unwrap().text.contains("ярлыки"));
    f.yes();
    f.c.answer(Dt::now(), 0);
    assert!(f.c.effects().is_empty() && f.c.dialog().is_none());
    f.c.press_setting(Setting::Remove);
    f.yes();
    f.yes();
    assert_eq!(f.c.effects(), [Effect::Job(Job::Remove)]);
    // не вышло — настройки на месте
    f.c.job_done(Dt::now(), JobDone { zapret: Updated { error: Some("отказ".into()), ..Default::default() }, ..Default::default() }, &f.seen);
    assert!(f.t.0.join("ZapretGUI.ini").exists() && !f.c.effects().contains(&Effect::Exit(false)));
    f.c.press_setting(Setting::Remove);
    f.yes();
    f.yes();
    f.c.effects();
    // ярлык не удалился: остальное удалено, а о нём сказано перед выходом
    f.c.job_done(Dt::now(), JobDone { left: vec!["Zapret GUI.lnk: отказ".into()], ..Default::default() }, &Seen::default());
    assert_eq!(f.c.effects(), []);
    assert!(f.c.dialog().unwrap().text.contains("Zapret GUI.lnk"));
    f.c.answer(Dt::now(), 0);
    assert_eq!(f.c.effects(), [Effect::Exit(false)]);
    f.c.prefs.set("WinW", "900").unwrap();
    assert!(!f.t.0.join("ZapretGUI.ini").exists() && f.t.0.join("lists/list-general-user.txt").exists());
}

#[test]
fn missing_files_flow() {
    let mut f = control("restore", "", false);
    f.c.press_setting(Setting::Verify);
    let d = f.c.dialog().unwrap();
    assert!(d.text.contains("WinDivert.dll"), "{}", d.text);
    f.yes();
    assert_eq!(f.c.effects(), [Effect::Job(Job::Restore(false))]);
    f.c.job_done(Dt::now(), JobDone { no_sum: true, ..Default::default() }, &f.seen);
    assert!(f.c.dialog().unwrap().text.contains("без проверки"));
    f.yes();
    assert_eq!(f.c.effects(), [Effect::Job(Job::Restore(true))]);
    // антивирус удалил их снова — спросить ещё раз
    let had = |f: &[&str]| JobDone { release: f.iter().map(|f| f.to_lowercase()).collect(), ..Default::default() };
    let all = [r"bin\WinDivert.dll", r"bin\WinDivert64.sys", r"bin\cygwin1.dll"];
    f.c.job_done(Dt::now(), had(&all), &f.seen);
    assert!(f.c.dialog().unwrap().text.contains("снова пропали"), "{}", f.c.dialog().unwrap().text);
    f.yes();
    for n in all {
        f.t.put(n, "x");
    }
    f.c.job_done(Dt::now(), had(&all), &f.seen);
    assert!(f.says("восстановлены") && f.c.dialog().is_none());

    // такого файла нет и в релизе: второй раз скачивать не предлагается
    f.t.put("general.bat", "start \"z\" \"%BIN%winws.exe\" --fake=\"%BIN%мой файл.bin\"\r\n");
    f.c.press_setting(Setting::Verify);
    assert!(f.c.dialog().unwrap().text.contains(r"bin\мой файл.bin"), "{}", f.c.dialog().unwrap().text);
    f.yes();
    f.c.effects();
    f.c.job_done(Dt::now(), had(&all), &f.seen);
    for _ in 0..2 {
        let d = f.c.dialog().unwrap();
        assert!(d.text.contains("ни в релизе") && d.buttons.len() == 1, "{}", d.text);
        f.yes();
        assert_eq!(f.c.effects().iter().filter(|e| matches!(e, Effect::Job(_))).count(), 0);
        f.c.press_setting(Setting::Verify);
    }
}

#[test]
fn import_restarts_only_on_yes() {
    let mut f = control("import", "Theme=dark/ScheduleTime=05:00", true);
    let file = f.t.0.join("s.zip");
    f.c.export(Dt::now(), &file);
    f.c.prefs.set("Strategy", "general (моя)").unwrap();
    f.c.selected = "general (моя)".into();
    f.c.effects();
    f.c.ask_import(&file);
    f.yes();
    assert_eq!(f.c.selected, "general");
    let e = f.c.effects();
    assert!(e.contains(&Effect::Look) && e.contains(&Effect::Hotkey(None)) && !e.iter().any(|e| matches!(e, Effect::Start(..))));
    assert!(f.c.dialog().unwrap().text.contains("general (моя) → general"));
    f.yes();
    assert_eq!(f.c.effects(), [Effect::Start("general".into(), false)]);
}

#[test]
fn old_strategies_and_rows() {
    let mut f = control("old", "", false);
    f.c.press_setting(Setting::Old);
    assert!(f.says("Старых стратегий нет"));
    f.t.put("old-strategies/v1.8/a.bat", "x").put("old-strategies/v1.7/b.bat", "x");
    f.c.press_setting(Setting::Old);
    assert!(f.c.dialog().unwrap().text.contains("2 шт. (v1.7, v1.8)"));
    f.yes();
    assert_eq!(f.c.effects(), [Effect::Recycle(f.t.0.join("old-strategies"), 2)]);
    let rows = f.c.settings(3);
    assert_eq!((TABS.len(), rows.len(), rows[10].id), (4, 11, Setting::More), "редкие спрятаны");
    assert!(!rows.iter().any(|r| r.id == Setting::Portable));
    f.c.press_setting(Setting::More);
    let rows = f.c.settings(3);
    assert_eq!(rows.len(), 15);
    assert_eq!(rows.iter().find(|r| r.id == Setting::Portable).unwrap().look, Look::Switch(true));
}

#[test]
fn closing_the_window_is_a_refusal() {
    let mut f = control("close", "", false);
    f.c.press_setting(Setting::Remove);
    f.c.window_closed();
    assert!(f.c.dialog().is_none());
    f.c.app_news("## Новое\n- **Раз** и `два`\n\n**Ещё**\n* три\n### Установка\nскачать\n---\nEnglish");
    f.c.window_opened();
    assert_eq!(f.c.dialog().unwrap().text, "Новое\n•  Раз и два\n\nЕщё\n•  три");
}

/// Архивы понимает прежняя программа (ZipFile из .NET), а эта — её архивы.
#[test]
fn archives_of_the_old_program() {
    let t = Tmp::new("dotnet");
    let files = vec![("lists/a-user.txt".to_string(), "раз\r\n".repeat(300).into_bytes()), ("general (моя).bat".into(), b"x".to_vec())];
    fs::write(t.0.join("ours.zip"), pack(&files, Dt::now())).unwrap();
    let script = "$ErrorActionPreference='Stop'; Add-Type -A System.IO.Compression.FileSystem; $z=[IO.Compression.ZipFile]; \
                  $z::ExtractToDirectory(\"$pwd\\ours.zip\",\"$pwd\\out\"); $z::CreateFromDirectory(\"$pwd\\out\",\"$pwd\\theirs.zip\")";
    let r = std::process::Command::new("powershell").args(["-NoProfile", "-Command", script]).current_dir(&t.0).status().unwrap();
    assert!(r.success());
    let bytes = fs::read(t.0.join("theirs.zip")).unwrap();
    let a = Archive::open(&bytes).unwrap();
    for (name, data) in &files {
        assert_eq!(&fs::read(t.0.join("out").join(name)).unwrap(), data);
        let f = a.files.iter().find(|f| f.name.replace('\\', "/") == *name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(&a.read(f).unwrap(), data);
    }
}

/// Настоящие ответы GitHub, только чтение: `cargo test --offline --test upkeep -- --ignored --nocapture`.
#[test]
#[ignore = "нужен интернет"]
fn github_answers() {
    // файлы возвращаются из релиза той же версии, а если такого нет — из последнего
    let t = Tmp::new("github");
    let same = |v: &str| release_for(&Zapret::new(&t.put("service.bat", &service(v)).0)).unwrap().version;
    assert_eq!((same("1.10.4"), same("1.0.99")), ("1.10.4".into(), zapret_release().unwrap().version));
    for r in [app_release().unwrap(), zapret_release().unwrap()] {
        println!("{} {:?} {}", r.version, r.sum, r.url);
        assert!(newer(&r.version, "0.1") && r.url.starts_with("https://github.com/"));
    }
    println!("{:?}", zapret_version());
}

/// В письме о проблеме есть VPN, YouTube WS и находки диагностики, но нет названий VPN и своих сайтов.
#[test]
fn report_facts() {
    use zcore::control::PickCheck;
    use zcore::diag::{Item, Level};
    use zcore::report::{health, hide_private};
    let f = control("facts", "", false);
    assert!(health(&f.c, None).contains("Диагностика: проверяю"));
    let item = |level, title: &str| Item { level, title: title.into(), detail: "10.0.0.7".into(), fix: None };
    let items = vec![item(Level::Bad, "Найден AdGuard"), item(Level::Warn, "Нет DNS"), item(Level::Ok, "Прокси выключен")];
    let vpn = |past| PickCheck { tun: Some("Мой VPN".into()), fake: Some("a → 198.18.0.1".into()), past, ..Default::default() };
    let s = health(&f.c, Some(&(vpn(true), items.clone())));
    assert!(s.contains("VPN: включён, подменяет адреса, проверки идут мимо него") && s.contains("YouTube WS:"), "{s}");
    assert!(s.contains("[плохо] Найден AdGuard") && s.contains("[внимание] Нет DNS") && !s.contains("Прокси"), "{s}");
    assert!(!s.contains("Мой VPN") && !s.contains("198.18") && !s.contains("10.0.0.7"), "{s}");
    assert!(health(&f.c, Some(&(vpn(false), items))).contains("проверки идут через него"));
    let s = health(&f.c, Some(&Default::default()));
    assert!(s.contains("VPN: нет") && s.contains("Диагностика: всё в порядке"), "{s}");

    let log = "работает VPN (Мой VPN) — мимо\nСвой сервис не открывается: Дом (https://dom.ru)\nhttps://dom.ru/x";
    let own = [("Дом".to_string(), "https://dom.ru".to_string())];
    assert_eq!(hide_private(log, &["Мой VPN".into()], &own), "работает VPN (VPN) — мимо\nСвой сервис не открывается: свой сайт\nсвой сайт/x");
}

/// Помощник «Обход мешает игре или программе?»: шаги, виновник, возврат настроек — в том числе если программу закрыли посередине.
#[test]
fn game_helper() {
    use zcore::zapret::{GameMode, Ipset};
    let step = |f: &mut Fake, i: usize, on: bool| {
        f.c.answer(Dt::now(), i);
        let e: Vec<_> = f.c.effects().into_iter().filter(|e| matches!(e, Effect::Start(..) | Effect::Stop)).collect();
        if !e.is_empty() {
            assert!(f.c.dialog().is_none(), "пока обход переключается, вопроса нет");
            f.seen.pids = if on { vec![7] } else { vec![] };
            f.c.finished(Dt::now(), Ok(on.then_some(7)), &f.seen);
            f.c.effects();
        }
        e
    };
    let begin = |name: &str| {
        let mut f = control(name, "", true);
        let mut g = f.c.z.game();
        g.mode = GameMode::Udp;
        f.c.z.set_game(&g).unwrap();
        f.t.put("lists/ipset-all.txt", "1.2.3.0/24\r\n");
        assert_eq!(f.c.z.ipset_mode(), Ipset::Loaded);
        f.c.game_help();
        assert_eq!(step(&mut f, 1, false), [Effect::Stop]);
        assert!(f.c.dialog().unwrap().text.starts_with("Шаг 1 из 3. Обход выключен."), "{}", f.c.dialog().unwrap().text);
        f
    };
    let state = |f: &Fake| (f.c.z.game().mode, f.c.z.ipset_mode(), f.c.prefs.get_or("GameHelp", ""));
    let start = [Effect::Start("general".into(), false)];
    let was = (GameMode::Udp, Ipset::Loaded, String::new());

    // мешает игровой фильтр, и его оставляют выключенным
    let mut f = begin("game1");
    f.c.window_closed();
    assert!(f.c.dialog().is_some(), "вопрос ждёт, пока человек играет");
    assert_eq!(step(&mut f, 2, true), start);
    assert_eq!(state(&f), (GameMode::Disabled, Ipset::Loaded, "udp|loaded".into()));
    assert!(f.c.dialog().unwrap().text.contains("без игрового фильтра"));
    assert_eq!(step(&mut f, 2, true), []);
    assert!(f.c.dialog().unwrap().text.contains("мешает игровой фильтр"));
    assert_eq!(step(&mut f, 1, true), []);
    assert_eq!(state(&f), (GameMode::Disabled, Ipset::Loaded, String::new()));
    assert!(f.c.dialog().is_none());

    // мешает IPSet, но человек просит вернуть
    let mut f = begin("game2");
    step(&mut f, 2, true);
    assert_eq!(step(&mut f, 1, true), start);
    assert_eq!((state(&f).0, state(&f).1), (GameMode::Udp, Ipset::None), "фильтр не виноват и уже вернулся");
    step(&mut f, 2, true);
    assert!(f.c.dialog().unwrap().text.contains("мешает IPSet"));
    assert_eq!(step(&mut f, 0, true), start);
    assert_eq!(state(&f), was);
    assert_eq!(f.t.text("lists/ipset-all.txt"), "1.2.3.0/24\r\n");

    // виновник IPSet остаётся выключенным — и только он
    let mut f = begin("game8");
    step(&mut f, 2, true);
    step(&mut f, 1, true);
    step(&mut f, 2, true);
    f.c.answer(Dt::now(), 1);
    assert!(f.c.effects().iter().any(|e| matches!(e, Effect::Say(s, false) if s.contains("IPSet остался выключенным"))));
    assert_eq!(state(&f), (GameMode::Udp, Ipset::None, String::new()));

    // пока помощник ждёт ответа, обход не переключить ни кнопкой, ни командой, ни сменой сети
    let mut f = begin("game9");
    step(&mut f, 2, true);
    f.c.toggle();
    f.c.command_line(3);
    f.c.command_line(2);
    f.c.pause(Dt::now(), 15);
    f.c.select("general (OLD)");
    let e = f.c.effects();
    assert!(e.len() == 5 && e.iter().all(|e| matches!(e, Effect::Say(s, true) if s.contains("ответьте на вопрос"))), "{e:?}");
    assert!(!f.c.network(Some(("k".into(), "Дом".into()))), "о сети спросить позже");
    assert!(f.c.dialog().unwrap().text.starts_with("Шаг 2 из 3."));

    // виновата стратегия
    let mut f = begin("game3");
    step(&mut f, 2, true);
    step(&mut f, 1, true);
    assert_eq!(step(&mut f, 1, true), start);
    assert_eq!(state(&f), was);
    assert!(f.c.dialog().unwrap().text.contains("сама стратегия"));
    step(&mut f, 1, true);
    assert!(f.c.setup().is_some());

    // обход ни при чём
    let mut f = begin("game4");
    assert_eq!(step(&mut f, 1, true), start);
    assert_eq!(state(&f), was);
    assert!(f.c.dialog().unwrap().text.contains("дело не в нём"));

    // программу закрыли посередине: следующий запуск всё вернёт и включит обход
    let mut f = begin("game5");
    step(&mut f, 2, true);
    let mut c = Control::new(Prefs::open(&f.t.0), f.c.z.clone(), &Seen::default());
    c.launched("x");
    assert!(c.effects().contains(&start[0]));
    assert_eq!((c.z.game().mode, c.z.ipset_mode(), c.prefs.get_or("GameHelp", "")), was);

    // обход не включился на шаге: настройки вернулись, вопроса нет
    let mut f = begin("game6");
    f.c.answer(Dt::now(), 2);
    f.c.finished(Dt::now(), Err("сбой".into()), &Seen::default());
    assert!(f.c.dialog().is_none_or(|d| !d.text.contains("Шаг")), "{:?}", f.c.dialog());
    assert_eq!(state(&f), was);

    // выключенный обход не виноват
    let mut f = control("game7", "", false);
    f.c.game_help();
    assert!(f.c.dialog().unwrap().text.contains("Обход сейчас выключен"));
}
