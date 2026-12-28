//! «Сайты и списки», «Настройки», своя стратегия, подбор по расписанию. Всё во временной папке, Windows не трогается.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use zcore::control::*;
use zcore::dt::Dt;
use zcore::flow_test::targets_from_file;
use zcore::list_file::site_url;
use zcore::pick::{PickResult, rank};
use zcore::prefs::Prefs;
use zcore::report::issue;
use zcore::task::{Task, logon_xml, pick_args};
use zcore::zapret::Zapret;

struct Fake {
    dir: PathBuf,
    c: Control,
    seen: Seen,
    now: Dt,
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const BAT: &str = "@echo off\r\nstart \"zapret\" /min \"%BIN%winws.exe\" --wf-tcp=80,443 ^\r\n--filter-tcp=443 --hostlist=\"%LISTS%list-general.txt\"\r\n";

impl Fake {
    fn new(name: &str, ini: &str, on: bool) -> Fake {
        let dir = std::env::temp_dir().join(format!("zapretgui-rs-s-{}-{name}", std::process::id()));
        for d in ["bin", "lists", "utils"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        for s in ["general", "general (ALT)", "general (ALT2)", "service"] {
            fs::write(dir.join(format!("{s}.bat")), BAT).unwrap();
        }
        fs::write(dir.join(r"bin\winws.exe"), "x").unwrap();
        fs::write(dir.join("ZapretGUI.ini"), format!("Strategy=general\r\n{}", ini.replace('/', "\r\n"))).unwrap();
        let seen = Seen { pids: if on { vec![7] } else { vec![] }, ..Default::default() };
        let mut c = Control::new(Prefs::open(&dir), Arc::new(Zapret::new(&dir)), &seen);
        c.effects();
        Fake { dir, c, seen, now: Dt::now() }
    }
    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.dir.join(file)).unwrap()
    }
    fn journal(&self) -> String {
        self.c.journal.read().join("\n")
    }
    fn texts(&self) -> Vec<String> {
        self.c.edit_lines().into_iter().map(|l| l.text).collect()
    }
    fn starts(&mut self) -> Vec<String> {
        self.c.effects().into_iter().filter_map(|e| if let Effect::Start(s, _) = e { Some(s) } else { None }).collect()
    }
    /// Сколько раз за этот тик программа попросила скачать список IPSet. На проверку сайтов отвечает сразу.
    fn fetches(&mut self, at: Dt) -> usize {
        self.c.tick(at, &self.seen, || false);
        let n = self.c.effects().iter().filter(|e| matches!(e, Effect::FetchIpset(true))).count();
        if self.c.checking() {
            self.c.checked(at, Sites { ms: vec![Some(50); 6], net: true, ..Default::default() });
        }
        n
    }
    fn up(&mut self) {
        self.seen.pids = vec![7];
        self.c.finished(self.now, Ok(Some(7)), &self.seen);
        self.c.effects();
    }
}

#[test]
fn site_addresses() {
    let ok = |s: &str| site_url(s).map(|(u, h)| format!("{u} {h}"));
    assert_eq!(ok(" twitch.tv "), Some("https://twitch.tv twitch.tv".into()));
    assert_eq!(ok("http://Site.com:8080/a?b=1"), Some("http://site.com:8080/a?b=1 site.com".into()));
    for bad in ["", "просто текст", "ftp://a.com", "a.com;b.com", "a|b.com", "\"x"] {
        assert_eq!(ok(bad), None, "{bad}");
    }
}

#[test]
fn domains_are_saved_only_by_button() {
    let mut f = Fake::new("domains", "", true);
    f.c.open_editor(EditKind::Domains);
    assert!(f.c.edit_add("https://www.Example.com/page, second.org example.com"));
    assert!(!f.c.edit_add("не домен"));
    assert!(!f.c.edit_add("second.org"));
    assert!(f.texts().contains(&"second.org".to_string()));
    f.c.edit_search("SECOND");
    assert_eq!(f.texts(), ["second.org"]);
    let before = fs::read_to_string(f.dir.join(r"lists\list-general-user.txt")).unwrap_or_default();
    assert!(!before.contains("second.org"));
    f.c.close_editor();
    f.c.open_editor(EditKind::Domains);
    assert!(!f.texts().contains(&"second.org".to_string()), "закрыли без сохранения");

    f.c.edit_add("second.org third.net");
    f.c.edit_save(false);
    assert!(f.c.editor().is_none() && f.starts().is_empty());
    assert!(f.read(r"lists\list-general-user.txt").contains("third.net"));
    assert!(f.journal().contains("Список изменён: list-general-user.txt"));

    f.c.open_editor(EditKind::Domains);
    let i = f.c.edit_lines().iter().find(|l| l.text == "second.org").unwrap().index;
    f.c.edit_remove(i);
    f.c.edit_save(true);
    assert_eq!(f.starts(), ["general"]);
    assert!(!f.read(r"lists\list-general-user.txt").contains("second.org"));
}

#[test]
fn duplicates_and_errors() {
    let mut f = Fake::new("dups", "", false);
    fs::write(f.dir.join(r"lists\list-exclude-user.txt"), "a.com\r\nwww.a.com\r\nB.org\r\nне сайт\r\n").unwrap();
    f.c.open_editor(EditKind::Exclude);
    f.c.edit_check(false);
    let e = f.c.editor().unwrap();
    assert!(e.fixable && !e.dirty && e.note.text.contains("Дубли: www.a.com") && e.note.text.contains("Ошибки: не сайт"), "{}", e.note.text);
    f.c.edit_check(true);
    let mut t = f.texts();
    t.sort();
    assert_eq!(t, ["a.com", "b.org"]);
    f.c.edit_check(false);
    assert!(!f.c.editor().unwrap().fixable);
}

#[test]
fn test_sites_file() {
    let mut f = Fake::new("targets", "", false);
    let file = f.dir.join(r"utils\targets.txt");
    fs::write(&file, "Old = \"https://old.com\"\r\nDns = \"PING:1.1.1.1\"\r\n").unwrap();
    f.c.open_editor(EditKind::Targets);
    assert_eq!(f.texts(), ["Old", "Dns"]);
    assert!(f.c.edit_add("www.twitch.tv/x") && f.c.edit_add("4pda.to") && !f.c.edit_add("https://twitch.tv"));
    f.c.edit_save(false);
    let names: Vec<_> = targets_from_file(&f.c.z).unwrap().into_iter().map(|t| (t.name, t.url, t.ping)).collect();
    assert_eq!(names.len(), 4, "{names:?}");
    assert_eq!(names[1].2, "1.1.1.1");
    assert_eq!((names[2].0.as_str(), names[2].1.as_deref()), ("twitch_tv", Some("https://www.twitch.tv/x")));
    assert_eq!(names[3].0, "S_4pda_to");
    assert!(f.read(r"utils\targets.txt.bak").starts_with("Old"));
}

#[test]
fn check_a_site_and_add_it() {
    let mut f = Fake::new("check", "", true);
    f.c.check_site("что-то не то");
    assert!(f.c.site_check().unwrap().text.text.contains("не похоже") && f.c.effects().is_empty());
    f.c.check_site("blocked.com/path?token=1");
    assert_eq!(f.c.effects(), [Effect::Probe("https://blocked.com/path".into())]);
    f.c.probed(None, None, None, false);
    assert_eq!(f.c.site_check().unwrap().result, Some(None));
    f.c.add_checked_site(f.now, EditKind::Domains);
    assert_eq!(f.starts(), ["general"]);
    assert!(f.read(r"lists\list-general-user.txt").contains("blocked.com"));
    f.up();
    let probes = |v: Vec<Effect>| v.into_iter().filter(|e| matches!(e, Effect::Probe(_))).count();
    f.c.tick(f.now.add_secs(4), &f.seen, || false);
    assert_eq!(probes(f.c.effects()), 0);
    f.c.tick(f.now.add_secs(11), &f.seen, || false);
    assert_eq!(probes(f.c.effects()), 1);
    f.c.probed(Some(90), None, None, false);
    assert!(f.c.site_check().unwrap().text.text.contains("открывается · 90 мс"));
}

/// Совет зависит от того, где сайт остановился.
#[test]
fn site_advice_fits_the_stop() {
    use zcore::net::Stop;
    let mut f = Fake::new("stop", "RunPid=7/RunStrategy=general", true);
    fs::write(f.dir.join(r"lists\list-general.txt"), "known.com\r\n").unwrap();
    let ask = |f: &mut Fake, site: &str, stop| {
        f.c.check_site(site);
        f.c.probed(None, Some(stop), None, false);
        let s = f.c.site_check().unwrap();
        (s.text.text.clone(), s.can_add, s.can_try_off)
    };
    for (stop, part, add, off) in [
        (Stop::Name, "опечатки", false, false),
        (Stop::Dns, "DNS не ответил вовремя", false, false),
        (Stop::Local, "hosts", false, false),
        (Stop::Cert, "неверный сертификат", false, true),
        (Stop::Secure, "защищённое соединение", false, true),
        (Stop::Address, "сервер сайта не отвечает", false, true),
        (Stop::Answer, "Добавьте сайт в «Мои домены»", true, true),
    ] {
        let (text, can_add, can_off) = ask(&mut f, "shop.com", stop);
        assert!(text.starts_with("shop.com") && text.contains(part), "{text}");
        assert_eq!((can_add, can_off), (add, off), "{stop:?}");
    }
    let (text, add, _) = ask(&mut f, "www.known.com", Stop::Answer);
    assert!(text.contains("уже обрабатывает") && !add, "{text}");
    // и без обхода то же самое, а дело не в блокировке — «Мои домены» не советовать
    for (stop, part) in [(Stop::Address, "сервер сайта не отвечает"), (Stop::Cert, "неверный сертификат"), (Stop::Secure, "защищённое соединение")] {
        ask(&mut f, "shop.com", stop);
        f.c.try_without_bypass();
        f.c.probed_off(f.now, &OffProbe::default(), Ok(Some(7)), &f.seen);
        let s = f.c.site_check().unwrap();
        assert!(s.text.text.contains(part) && !s.can_add, "{}", s.text.text);
    }

    // обычный VPN: «похоже на блокировку» не говорить, а опечатку он не скрывает
    let mut vpn = |ms, stop| {
        f.c.check_site("shop.com");
        f.c.probed(ms, stop, Some("WireGuard Tunnel"), false);
        f.c.site_check().unwrap().text.text.clone()
    };
    let text = vpn(None, Some(Stop::Answer));
    assert!(text.contains("работает VPN") && !text.contains("блокировку") && !text.contains("Мои домены"), "{text}");
    assert!(vpn(Some(90), None).contains("Работает VPN") && vpn(None, Some(Stop::Name)).contains("опечатки"));
    f.c.check_site("shop.com");
    f.c.probed(None, Some(Stop::Answer), Some("WireGuard Tunnel"), true);
    let text = f.c.site_check().unwrap().text.text.clone();
    assert!(text.contains("блокировку") && text.ends_with("Проверено мимо VPN."), "{text}");
    f.c.prefs.set("TunAccepted", "WireGuard Tunnel").unwrap(); // программа в исключениях этого VPN
    f.c.check_site("shop.com");
    f.c.probed(None, Some(Stop::Answer), Some("WireGuard Tunnel"), false);
    assert!(f.c.site_check().unwrap().text.text.contains("блокировку"));

    // нет интернета или работает VPN — этап ничего не значит
    let sites = |net, fake: Option<&str>| Sites { ms: vec![None; 6], net, fake: fake.map(Into::into), ..Default::default() };
    f.c.check_now();
    f.c.checked(f.now, sites(false, None)); // начата до переключения и не считается
    f.c.check_now();
    f.c.checked(f.now, sites(false, None));
    let (text, add, _) = ask(&mut f, "shop.com", Stop::Name);
    assert!(text.contains("нет интернета") && !add, "{text}");
    f.c.check_now();
    f.c.checked(f.now, sites(true, Some("youtube.com → 198.18.0.1")));
    let (text, ..) = ask(&mut f, "shop.com", Stop::Name);
    assert!(!text.contains("опечатки"), "{text}");
}

/// Обход возвращается всегда: сайт открылся или нет, включился обход с первого раза или с третьего.
#[test]
fn bypass_comes_back_after_the_check() {
    use std::cell::{Cell, RefCell};
    let run = |site: [Option<u32>; 2], fails: usize| {
        let (log, probes, tries) = (RefCell::new(String::new()), Cell::new(0), Cell::new(0));
        let start = || {
            log.borrow_mut().push('+');
            tries.set(tries.get() + 1);
            if tries.get() > fails { Ok(Some(5)) } else { Err("нет".to_string()) }
        };
        let probe = || {
            log.borrow_mut().push('?');
            probes.set(probes.get() + 1);
            site[probes.get() - 1]
        };
        let (p, r) = probe_off(|| log.borrow_mut().push('-'), start, probe, std::time::Duration::ZERO);
        (log.take(), p.ms, p.again, r.is_ok())
    };
    assert_eq!(run([None, None], 0), ("-?+".into(), None, None, true));
    assert_eq!(run([Some(9), None], 0), ("-?+?".into(), Some(9), None, true));
    assert_eq!(run([Some(9), Some(8)], 2), ("-?+++?".into(), Some(9), Some(8), true));
    assert_eq!(run([Some(9), Some(8)], 3), ("-?+++".into(), Some(9), None, false));
}

#[test]
fn site_without_bypass() {
    let start = |name: &str, ini: &str| {
        let mut f = Fake::new(name, &format!("RunPid=7/RunStrategy=general (ALT)/{ini}"), true);
        fs::write(f.dir.join(r"lists\list-exclude.txt"), "twitch.tv\r\n").unwrap();
        fs::write(f.dir.join(r"lists\list-general.txt"), "known.com\r\n").unwrap();
        f.c.effects();
        f
    };
    // спросить про сайт и дождаться ответа; stop — чем закончилась проверка без обхода
    let ask = |f: &mut Fake, site: &str, p: OffProbe| {
        f.c.check_site(site);
        f.c.probed(None, None, None, false);
        assert!(f.c.site_check().unwrap().can_try_off, "{site}");
        f.c.effects();
        f.c.try_without_bypass();
        let want = Effect::ProbeOff { url: Some(format!("https://{site}")), strategy: "general (ALT)".into(), service: false };
        assert_eq!(f.c.effects(), [want], "включится то, что работало, а не то, что выбрано");
        assert!(f.c.busy() && f.c.site_check().unwrap().busy);
        f.c.try_without_bypass(); // второй щелчок ничего не делает
        assert!(f.c.effects().is_empty());
        f.c.probed_off(f.now, &p, Ok(Some(7)), &f.seen);
        assert!(!f.c.busy() && f.c.running());
        f.c.effects();
        let s = f.c.site_check().unwrap();
        (s.text.text.clone(), s.can_add, s.can_exclude)
    };
    let off = |ms, again| OffProbe { ms, again, vpn: None };
    let mut f = start("off", "");
    let (text, add, exclude) = ask(&mut f, "shop.com", off(None, None));
    assert!(text.contains("не открывается и без обхода") && text.contains("«Мои домены»") && add && !exclude, "{text}");
    let (text, add, exclude) = ask(&mut f, "www.known.com", off(None, None));
    assert!(text.contains("другую стратегию") && !add && !exclude, "{text}");
    let (text, add, exclude) = ask(&mut f, "twitch.tv", off(None, None));
    assert!(text.contains("не помогут") && !add && !exclude, "{text}");
    let (text, add, exclude) = ask(&mut f, "twitch.tv", off(Some(50), None));
    assert!(text.contains("уже стоит в исключениях") && !add && !exclude, "{text}");
    let (text, add, exclude) = ask(&mut f, "shop.com", off(Some(50), Some(60)));
    assert!(text.contains("случайный сбой") && !add && !exclude, "{text}");
    let (text, ..) = ask(&mut f, "shop.com", OffProbe { ms: Some(50), again: None, vpn: Some("Happ".into()) });
    assert!(text.contains("Работает VPN"), "{text}");

    // ломает обход: сайт — в «Исключения», обход перезапущен, через 10 секунд новая проверка
    let (text, add, exclude) = ask(&mut f, "shop.com", off(Some(50), None));
    assert!(text.contains("без обхода открывается, а с ним нет") && !add && exclude, "{text}");
    f.c.add_checked_site(f.now, EditKind::Exclude);
    assert!(f.read(r"lists\list-exclude-user.txt").contains("shop.com") && f.journal().contains("Добавлено в «Исключения»: shop.com"));
    assert_eq!(f.starts().len(), 1);
    f.up();
    f.c.tick(f.now.add_secs(11), &f.seen, || false);
    assert!(f.c.effects().contains(&Effect::Probe("https://shop.com".into())));
    f.c.probed(None, None, None, false);
    let s = f.c.site_check().unwrap();
    assert!(s.text.text.contains("уже стоит в исключениях") && !s.can_try_off, "не советовать убрать то, что сами добавили: {}", s.text.text);

    // обход не включился обратно: сказано прямо, дальше его поднимает сторож
    let mut f = start("off-fail", "");
    f.c.check_site("shop.com");
    f.c.probed(None, None, None, false);
    f.c.try_without_bypass();
    f.seen.pids.clear();
    f.c.probed_off(f.now, &off(Some(50), None), Err("ошибка".into()), &f.seen);
    assert!(f.c.site_check().unwrap().text.text.contains("не включился обратно") && !f.c.running());
    f.c.effects();
    f.c.tick(f.now.add_secs(11), &f.seen, || false);
    assert_eq!(f.starts().len(), 1);

    // до выключения дело не дошло: обход работает, как работал
    let mut f = start("off-early", "");
    f.c.check_site("shop.com");
    f.c.probed(None, None, None, false);
    f.c.try_without_bypass();
    f.c.probed_off(f.now, &off(None, None), Err("нет файла".into()), &f.seen);
    assert!(f.c.running() && !f.c.busy());
    assert_eq!(f.c.site_check().unwrap().text.text, "Проверить без обхода не вышло: нет файла");

    // предлагать нечего: обход выключен или неизвестно, что включать обратно
    for (name, ini, on) in [("off-off", "", false), ("off-unknown", "RunPid=1", true)] {
        let mut f = Fake::new(name, ini, on);
        f.c.check_site("shop.com");
        f.c.probed(None, None, None, false);
        assert!(!f.c.site_check().unwrap().can_try_off, "{name}");
    }
}

#[test]
fn excluded_sites_are_explained() {
    let mut f = Fake::new("excl", "", false);
    fs::write(f.dir.join(r"lists\list-exclude.txt"), "# сайты\r\nTwitch.tv\r\n^exact.com\r\n\r\ndomain.example.abc\r\n").unwrap();
    fs::write(f.dir.join(r"lists\list-exclude-user.txt"), "mine.com\r\n").unwrap();
    let said = |f: &mut Fake| f.c.effects().into_iter().find_map(|e| if let Effect::Say(s, bad) = e { Some((s, bad)) } else { None }).unwrap();

    // проверка сайта: «Мои домены» не предлагаются, когда они не помогут
    for (site, why, add) in [
        ("www.twitch.tv", "исключениях самого zapret", false),
        ("mine.com", "ваших «Исключениях»", false),
        ("exact.com", "исключениях самого zapret", false),
        ("sub.exact.com", "добавьте его в «Мои домены»", true),
        ("nottwitch.tv", "добавьте его в «Мои домены»", true),
        ("domain.example.abc", "добавьте его в «Мои домены»", true),
    ] {
        f.c.check_site(site);
        assert!(!f.c.site_check().unwrap().can_add, "{site}: ещё проверяется");
        f.c.probed(None, None, None, false);
        let s = f.c.site_check().unwrap();
        assert!(s.text.text.contains(why), "{site}: {}", s.text.text);
        assert_eq!(s.can_add, add, "{site}");
    }
    f.c.check_site("twitch.tv");
    f.c.probed(Some(50), None, None, false);
    assert!(!f.c.site_check().unwrap().text.text.contains("исключениях"), "сайт открылся — объяснять нечего");
    f.c.effects();

    // добавление из буфера: сайт добавлен, но сказано, что это не подействует
    assert!(f.c.add_domains("https://www.twitch.tv/x"));
    let (text, bad) = said(&mut f);
    assert!(bad && text.contains("Добавлено") && text.contains("Обход не тронет: www.twitch.tv"), "{text}");
    f.c.add_domains("www.twitch.tv");
    let (text, bad) = said(&mut f);
    assert!(bad && text.contains("уже есть") && text.contains("Обход не тронет"), "{text}");
    assert!(f.c.add_domains("other.com"));
    let (text, bad) = said(&mut f);
    assert_eq!((text.as_str(), bad), ("Добавлено в «Мои домены»: other.com", false));

    // окно списка: сразу при открытии, при добавлении и из файла
    let note = |f: &Fake| f.c.editor().unwrap().note.text.clone();
    f.c.open_editor(EditKind::Domains);
    assert!(note(&f).contains("Обход не тронет: www.twitch.tv —"), "{}", note(&f));
    assert!(f.c.edit_add("fine.com") && note(&f).is_empty());
    assert!(f.c.edit_add("mine.com, m.twitch.tv"));
    assert!(note(&f).contains("m.twitch.tv — есть в исключениях самого zapret") && note(&f).contains("mine.com — есть в ваших"), "{}", note(&f));
    f.c.edit_import("clips.twitch.tv\r\nok.com");
    assert!(note(&f).starts_with("Добавлено: 2") && note(&f).contains("Обход не тронет: clips.twitch.tv —"), "{}", note(&f));
    f.c.close_editor();
    f.c.open_editor(EditKind::Exclude);
    f.c.edit_add("twitch.tv");
    assert!(note(&f).is_empty(), "в самих исключениях предупреждать не о чем");
}

#[test]
fn services_programs_and_profiles() {
    let mut f = Fake::new("lists", "", false);
    f.c.open_editor(EditKind::Services);
    for s in ["www.twitch.tv/dir", "steam.com", "epic.com", "fourth.com"] {
        f.c.edit_add(s);
    }
    assert_eq!(f.c.prefs.get_or("Services", ""), "Twitch|https://www.twitch.tv;Steam|https://steam.com;Epic|https://epic.com");
    f.c.edit_remove(1);
    assert_eq!(f.c.own_services().len(), 2);

    f.c.open_editor(EditKind::Apps);
    f.c.add_program(r"C:\Games\Game One.exe");
    f.c.edit_add("discord");
    f.c.edit_add("DISCORD.EXE");
    assert_eq!(f.c.prefs.get_or("AutoApps", ""), "Game One.exe|discord.exe");

    f.c.open_editor(EditKind::Profiles);
    f.c.edit_add("Игры|1");
    let name = f.c.profiles()[0].name.clone();
    assert!(!name.contains('|') && f.c.edit_lines()[0].on);
    let (_, text) = f.c.edit_export().unwrap();
    f.c.edit_remove(0);
    assert!(f.c.profiles().is_empty());
    f.c.edit_import(&text.replace("|general|", "|general (ALT)|"));
    assert_eq!(f.c.profiles()[0].strategy, "general (ALT)");
    f.c.effects();
    f.c.edit_use(0);
    assert_eq!((f.c.selected.as_str(), f.c.prefs.get_or("PrevStrategy", "").as_str()), ("general (ALT)", "general"));
    assert!(f.starts().is_empty(), "обход был выключен — сам не включается");
    assert_eq!(f.c.prev_strategy().as_deref(), Some("general"));

    // поменяли стратегию или фильтр — профиль уже не тот, вернули — снова он
    let name = f.c.profiles()[0].name.clone();
    assert_eq!(f.c.current_profile(), Some(name.clone()));
    f.c.select("general");
    assert_eq!(f.c.current_profile(), None);
    f.c.select("general (ALT)");
    assert_eq!(f.c.current_profile(), Some(name.clone()));
    f.c.choose(Tile::Game, 1);
    assert_eq!(f.c.current_profile(), None);
    f.c.choose(Tile::Game, 0);
    assert_eq!(f.c.current_profile(), Some(name));
}

#[test]
fn settings_rows_and_prompts() {
    let mut f = Fake::new("rows", "Tiles=auto,guistart", false);
    let ids = |c: &Control, tab| c.settings(tab).into_iter().map(|r| r.id).collect::<Vec<_>>();
    // день и время — только при включённом расписании, редкие настройки — под «Дополнительно»
    let hidden = [Setting::ScheduleDay, Setting::PastVpn, Setting::GameQuiet, Setting::GamePorts];
    assert!(!hidden.iter().any(|h| ids(&f.c, 1).contains(h)));
    f.c.press_setting(Setting::More);
    assert!(!ids(&f.c, 1).contains(&hidden[0]) && hidden[1..].iter().all(|h| ids(&f.c, 1).contains(h)));
    f.c.press_setting(Setting::More);
    // плитки с главной в настройках не повторяются
    assert!(!ids(&f.c, 0).contains(&Setting::Tile(Tile::GuiStart)) && ids(&f.c, 1).contains(&Setting::Tile(Tile::Watchdog)));
    f.c.choose_setting(Setting::Tiles, 1);
    assert_eq!(f.c.prefs.get_or("Tiles", ""), "auto,guistart,watch");
    assert!(!ids(&f.c, 1).contains(&Setting::Tile(Tile::Watchdog)));

    f.c.press_setting(Setting::Notify);
    assert_eq!(f.c.prefs.get_or("NotifyBroken", ""), "0");
    f.c.choose_setting(Setting::Theme, 2);
    assert_eq!((f.c.prefs.get_or("Theme", ""), f.c.effects()), ("light".into(), vec![Effect::Look]));
    f.c.choose_setting(Setting::Accent, 7);
    f.c.accept_prompt(&["#12345".into()]);
    assert!(!f.c.prompt().unwrap().error.is_empty());
    f.c.accept_prompt(&["#a1b2c3".into()]);
    assert_eq!((f.c.prefs.get_or("Accent", ""), f.c.prefs.get_or("AccentCustom", "")), ("custom".into(), "A1B2C3".into()));
    f.c.choose_setting(Setting::Scale, 5);
    assert_eq!(f.c.scale(), 150);

    f.c.press_setting(Setting::GamePorts);
    f.c.accept_prompt(&["abc".into(), "80".into()]);
    assert!(f.c.prompt().is_some());
    f.c.accept_prompt(&["2000-3000".into(), "80,443".into()]);
    assert_eq!((f.c.z.game().tcp, f.c.z.game().udp), ("2000-3000".into(), "80,443".into()));
}

#[test]
fn hotkey() {
    let mut f = Fake::new("hotkey", "", false);
    assert_eq!(f.c.hotkey(), None);
    f.c.press_setting(Setting::Hotkey);
    assert_eq!(f.c.prompt().unwrap().values, ["Ctrl+Alt+Z"]);
    f.c.hotkey_pressed(4, 0x41); // Shift+A мешал бы печатать
    assert!(!f.c.prompt().unwrap().error.is_empty());
    f.c.hotkey_pressed(6, 0x78);
    assert_eq!((f.c.prompt().unwrap().values[0].as_str(), f.c.prompt().unwrap().error.as_str()), ("Ctrl+Shift+F9", ""));
    f.c.effects();
    f.c.accept_prompt(&[]);
    assert_eq!((f.c.effects(), f.c.prefs.get_or("HotkeyKeys", "")), (vec![Effect::Hotkey(Some((6, 0x78)))], "6,120".into()));
    f.c.hotkey_off();
    assert_eq!((f.c.effects(), f.c.hotkey()), (vec![Effect::Hotkey(None)], None));
}

#[test]
fn scheduler_tasks() {
    let mut f = Fake::new("tasks", "", false);
    f.c.flip(Tile::GuiStart);
    f.c.flip(Tile::GuiStart); // пока первая не выполнилась, вторая не начинается
    assert_eq!(f.c.effects(), [Effect::SetTask(Task::Logon, true)]);
    f.c.task_done(&Task::Logon, true, Err("нельзя".into()));
    assert!(!f.c.gui_start() && matches!(f.c.effects()[..], [Effect::Failed(..)]));
    f.c.flip(Tile::GuiStart);
    f.c.task_done(&Task::Logon, true, Ok(()));
    assert!(f.c.gui_start());
    f.c.effects();

    f.c.choose_setting(Setting::ScheduleDay, 3); // выключено — задача не создаётся
    assert_eq!(f.c.effects(), []);
    f.c.press_setting(Setting::Schedule);
    let task = Task::Pick { day: "WED".into(), time: "04:00".into() };
    assert_eq!(f.c.effects(), [Effect::SetTask(task.clone(), true)]);
    f.c.task_done(&task, true, Ok(()));
    f.c.press_setting(Setting::ScheduleTime);
    f.c.accept_prompt(&["25:00".into()]);
    assert!(f.c.prompt().is_some());
    f.c.accept_prompt(&["5:30".into()]);
    assert!(f.c.effects().contains(&Effect::SetTask(Task::Pick { day: "WED".into(), time: "05:30".into() }, true)));

    let exe = Path::new(r"C:\zapret & co\ZapretGUI.exe");
    assert_eq!(
        pick_args("T", "DAILY", "04:00", exe),
        r#"/Create /F /TN "T" /SC DAILY /ST 04:00 /RL HIGHEST /TR "\"C:\zapret & co\ZapretGUI.exe\" --scheduled-pick""#
    );
    let xml = logon_xml(r"PC\user", exe);
    assert!(xml.contains(r"<Command>C:\zapret &amp; co\ZapretGUI.exe</Command><Arguments>--tray</Arguments>") && xml.contains("HighestAvailable"));
}

fn res(name: &str, ok: i32) -> PickResult {
    PickResult { name: name.into(), mode: "std".into(), ok, err: 36 - ok, total: 36, ping_ok: 16, ..Default::default() }
}

/// Подбор по расписанию от начала до конца; возвращает, что включилось после него.
fn scheduled(name: &str, on: bool, results: &[PickResult], via_vpn: bool) -> (Fake, Vec<String>) {
    let mut f = Fake::new(name, "", on);
    f.c.scheduled_pick();
    assert_eq!(f.c.effects(), [Effect::CheckScheduled]);
    f.c.scheduled_checked(f.now, &PickCheck { curl: true, ..Default::default() });
    assert!(matches!(f.c.effects()[..], [Effect::Pick { .. }]));
    f.seen.pids.clear();
    let ranked = rank(results, Some("general"));
    f.c.picked(f.now, Picked { ranked, via_vpn, ..Default::default() }, &f.seen, true);
    assert!(f.c.results().is_none(), "спрашивать некого");
    let s = f.starts();
    (f, s)
}

#[test]
fn scheduled_pick_takes_only_better() {
    let better = [res("general", 20), res("general (ALT)", 36)];
    let (mut f, s) = scheduled("s-better", true, &better, false);
    assert_eq!((s, f.c.prefs.get_or("PrevStrategy", "")), (vec!["general (ALT)".into()], "general".into()));
    // не запустилась — вернуть прежнюю
    f.c.finished(f.now, Err("нет".into()), &f.seen);
    assert_eq!(f.starts(), ["general"]);
    assert_eq!(f.c.selected, "general");

    assert_eq!(scheduled("s-same", true, &[res("general", 36), res("general (ALT)", 36)], false).1, ["general"]);
    assert_eq!(scheduled("s-vpn", true, &better, true).1, ["general"], "через VPN результату верить нельзя");
    let (f, s) = scheduled("s-off", false, &better, false);
    assert!(s.is_empty() && f.c.selected == "general", "обход был выключен");
}

#[test]
fn scheduled_pick_is_skipped() {
    let mut f = Fake::new("s-skip", "", true);
    f.c.scheduled_checked(f.now, &PickCheck { curl: true, fake: Some("a → 198.18.0.1".into()), ..Default::default() });
    f.c.scheduled_checked(f.now, &PickCheck { curl: true, tun: Some("Clash".into()), ..Default::default() });
    assert!(f.c.effects().is_empty() && f.journal().contains("работает VPN (Clash)"));
    // мимо VPN подбор честный
    f.c.scheduled_checked(f.now, &PickCheck { curl: true, tun: Some("Clash".into()), past: true, ..Default::default() });
    assert!(matches!(&f.c.effects()[..], [Effect::Pick { past: true, flowseal: false, .. }]));
    let mut f = Fake::new("s-skip2", "", true);
    f.c.toggle();
    f.c.effects();
    f.c.scheduled_pick();
    assert!(f.c.effects().is_empty() && f.journal().contains("программа занята"));
}

#[test]
fn own_strategy() {
    let mut f = Fake::new("own", "", false);
    assert_eq!(f.c.z.own_name("general"), "general (моя)");
    assert!(f.c.save_own("general", BAT, false).is_err(), "стратегию Flowseal не перезаписать");
    for bad in ["", "a/b", "service2", "a%b"] {
        assert!(f.c.save_own(bad, BAT, false).is_err(), "{bad}");
    }
    assert!(f.c.save_own("x", "echo hi", false).is_err());
    assert!(f.c.save_own("x", &BAT.replace("winws.exe", "winws2.exe"), false).is_err(), "такого файла нет в bin");
    f.c.save_own("general (моя)", BAT, false).unwrap();
    f.c.save_own("general (моя)", BAT, false).unwrap();
    assert!(f.c.strategies.contains(&"general (моя)".to_string()) && f.c.selected == "general");
    assert!(f.read("general (моя).bat").starts_with(":: ZapretGUI-custom\r\n@echo off\r\n"));
    assert_eq!(f.c.z.own_name("general (моя)"), "general (моя 2)");
    assert!(f.c.z.launch("general (моя)").unwrap().args.contains("--filter-tcp=443"));
    f.c.save_own("general (моя)", BAT, true).unwrap();
    assert_eq!(f.c.selected, "general (моя)");
}

#[test]
fn ipset_list() {
    let mut f = Fake::new("ipset", "IpsetAuto=1", false);
    assert_eq!(f.fetches(f.now), 1);
    f.c.ipset_fetched(f.now, Ok("<html>".into()), true);
    assert_eq!(f.fetches(f.now.add_secs(60)), 0, "после неудачи — не раньше чем через час");
    assert_eq!(f.fetches(f.now.add_secs(3700)), 1);
    f.c.ipset_fetched(f.now, Ok("1.2.3.0/24\n5.6.7.8\n".into()), true);
    assert_eq!(f.fetches(f.now.add_days(3)), 0);
    assert_eq!(f.fetches(f.now.add_days(8)), 1);
}

#[test]
fn missing_files_and_report() {
    let f = Fake::new("files", "", false);
    let m = f.c.z.missing_files();
    assert!(m.contains(&r"bin\WinDivert.dll") && !m.contains(&r"bin\winws.exe") && !m.contains(&"service.bat"), "{m:?}");

    let r = issue("Не работает & всё?", "журнал");
    assert!(r.fits && r.url.contains("title=%D0%9D%D0%B5") && r.url.contains("%26"));
    let r = issue("a", &"строка журнала\n".repeat(100));
    assert!(!r.fits && r.url.len() <= 1800 && r.full.contains("строка журнала"));
    assert!(issue(&"длинно ".repeat(500), "").url.len() <= 1800);
}

#[test]
fn user_name_is_hidden() {
    let hide = |s: &str| zcore::journal::hide_user(s, r"C:\Users\Vasya", "Vasya");
    assert_eq!(hide(r"c:\users\vasya\Desktop, PC\Vasya, D:\vasyafiles"), r"%USERPROFILE%\Desktop, PC\%USERNAME%, D:\vasyafiles");
}

// ---------- удобства ----------

fn row(f: &Fake, tab: usize, id: Setting) -> Option<Row> {
    f.c.settings(tab).into_iter().find(|r| r.id == id)
}

#[test]
fn simple_mode() {
    let mut f = Fake::new("simple", "", false);
    assert!(!f.c.tiles().is_empty() && row(&f, 1, Setting::Tile(Tile::Watchdog)).is_none());
    f.c.press_setting(Setting::Simple);
    assert!(f.c.simple() && f.c.effects().contains(&Effect::Layout));
    // плиток нет — эти настройки теперь на своих страницах
    assert!(f.c.tiles().is_empty() && row(&f, 1, Setting::Tile(Tile::Watchdog)).is_some());
    assert!(row(&f, 2, Setting::Tiles).is_none() && row(&f, 2, Setting::Actions).is_none() && row(&f, 2, Setting::Simple).is_some());
    f.c.press_setting(Setting::Simple);
    assert!(!f.c.simple() && f.journal().contains("Простой режим выключен"));
}

#[test]
fn action_buttons() {
    let mut f = Fake::new("actions", "", false);
    let keys = |f: &Fake| f.c.actions().into_iter().map(|i| ACTIONS[i].0).collect::<Vec<_>>();
    assert_eq!(keys(&f), ["lists", "diag", "journal"]);
    f.c.choose_setting(Setting::Actions, 6); // четвёртая вытесняет самую старую
    assert_eq!(keys(&f), ["diag", "journal", "pause"]);
    f.c.choose_setting(Setting::Actions, 1);
    assert_eq!(keys(&f), ["journal", "pause"]);
    f.c.choose_setting(Setting::Actions, 0);
    f.c.choose_setting(Setting::Actions, ACTIONS.len());
    assert_eq!(keys(&f), ["lists", "diag", "journal"]);
    let f = Fake::new("actions2", "Actions=stats, stats,нет такой,check", false);
    assert_eq!(keys(&f), ["stats", "check"]);
}

#[test]
fn pause_button() {
    let mut f = Fake::new("pause", "", false);
    assert!(f.c.pause_choices().is_empty(), "обход выключен — ставить на паузу нечего");
    f = Fake::new("pause2", "", true);
    assert_eq!(f.c.pause_choices().len(), 3);
    f.c.choose_pause(f.now, 1);
    assert!(f.c.pause_choices().is_empty(), "обход ещё выключается");
    f.c.finished(f.now, Ok(None), &Seen::default());
    f.c.effects();
    assert_eq!(f.c.pause_choices().len(), 1);
    f.c.choose_pause(f.now, 0);
    assert_eq!(f.starts(), ["general"]);
}

#[test]
fn welcome_once() {
    let mut f = Fake::new("tour", "", false);
    assert!(f.c.tour());
    f.c.tour_done(f.now, false);
    assert!(!f.c.tour() && !f.c.effects().contains(&Effect::CheckPick));
    let mut f = Fake::new("tour2", "", false);
    f.c.tour_done(f.now, true);
    assert!(f.c.effects().contains(&Effect::CheckPick));
    assert!(!Fake::new("tour3", "WelcomeShown=1", false).c.tour());
}

const TWO: &str = "Profiles=Дом|general|disabled|any;Работа|general (ALT)|disabled|any";
fn net(key: &str) -> Option<(String, String)> {
    Some((key.into(), format!("Сеть {key}")))
}

#[test]
fn network_profile() {
    let mut f = Fake::new("net", TWO, true);
    let names: Vec<String> = f.c.profiles().into_iter().map(|p| p.name).collect();
    assert_eq!(names, ["Дом", "Работа"]);
    assert!(row(&f, 0, Setting::NetProfile).is_none(), "сеть ещё не известна");
    assert!(f.c.network(net("wifi:A")) && f.starts().is_empty());
    let r = row(&f, 0, Setting::NetProfile).unwrap();
    assert_eq!(r.hint, "Сеть wifi:A");
    f.c.choose_setting(Setting::NetProfile, 2);
    assert!(f.read("ZapretGUI.ini").contains("NetProfiles=wifi:A|Работа"));
    assert!(f.starts().is_empty(), "привязка сама ничего не переключает");

    // ушли в другую сеть и вернулись — профиль включился
    assert!(f.c.network(None) && f.c.network(net("wifi:A")));
    assert_eq!(f.c.selected, "general (ALT)");
    assert_eq!(f.starts(), ["general (ALT)"]);
    // пока обход запускается, о новой сети нужно спросить позже
    assert!(!f.c.network(net("wifi:B")));
    f.c.finished(f.now, Ok(Some(7)), &f.seen);
    assert!(f.c.network(net("wifi:B")) && f.starts().is_empty());

    f.c.network(net("wifi:A"));
    f.c.choose_setting(Setting::NetProfile, 0);
    assert!(!f.read("ZapretGUI.ini").contains("wifi:A"));
}

#[test]
fn network_profile_keeps_out_of_the_way() {
    let mut f = Fake::new("net2", &format!("{TWO}/NetProfiles=gw:1|Работа;wifi:X|Нет такого"), true);
    f.c.open_editor(EditKind::Domains);
    assert!(!f.c.network(net("gw:1")), "человек правит список — окно не закрывать");
    f.c.close_editor();
    assert!(f.c.network(net("wifi:X")) && f.starts().is_empty(), "профиль удалён");
    // на паузе профиль не включает обход, но после неё работает его стратегия
    f.c.pause(f.now, 15);
    f.c.finished(f.now, Ok(None), &Seen::default());
    f.c.effects();
    assert!(f.c.network(net("gw:1")) && f.starts().is_empty());
    f.c.resume(f.now);
    assert_eq!(f.starts(), ["general (ALT)"]);
}

#[test]
fn wifi_name_and_crash_text() {
    use zcore::{journal::crash_text, net_id::ssid};
    let out = "    Name : Wi-Fi\r\n    BSSID                  : 11:22\r\n    SSID                   : Дом: 5G \r\n";
    assert_eq!(ssid(out), Some("Дом: 5G"));
    assert_eq!(ssid("    SSID : \r\n    BSSID : 1"), None);
    assert_eq!(crash_text("плохо\n дело", "a.rs:5"), "Программа упала: плохо дело | a.rs:5");
}

#[test]
fn language_choice() {
    let mut f = Fake::new("lang", "", false);
    f.c.choose_setting(Setting::Lang, 1);
    assert!(f.read("ZapretGUI.ini").contains("Lang=en") && f.c.effects().contains(&Effect::Lang(true)));
}

#[test]
fn statistics_are_kept_and_cleared_as_asked() {
    let mut f = Fake::new("stats", "StatsKeep=12", false);
    assert_eq!(f.c.stats_keep(), 30, "незнакомый срок — обычный");
    f.c.keep_stats(12);
    assert_eq!(f.c.stats_keep(), 30);
    f.c.keep_stats(7);
    assert_eq!(f.c.stats_keep(), 7);
    assert!(f.journal().contains("Статистика хранится 7 дней"));
    fs::create_dir_all(f.c.stats.path.parent().unwrap()).unwrap();
    fs::write(&f.c.stats.path, "x\r\n").unwrap();
    f.c.ask_clear_stats();
    f.c.answer(f.now, 0);
    assert_eq!(fs::read_to_string(&f.c.stats.path).unwrap(), "x\r\n", "отмена ничего не стирает");
    f.c.ask_clear_stats();
    f.c.answer(f.now, 1);
    assert_eq!(fs::read_to_string(&f.c.stats.path).unwrap(), "");
    assert!(f.journal().contains("Статистика очищена"));
}

#[test]
fn wheel_and_theme_button_change_the_look() {
    let mut f = Fake::new("zoom", "Scale=125", false);
    f.c.zoom(true);
    assert_eq!(f.c.scale(), 150);
    f.c.effects();
    f.c.zoom(true);
    assert!(f.c.effects().is_empty(), "больше некуда");
    (0..9).for_each(|_| f.c.zoom(false));
    assert_eq!(f.c.scale(), 75);
    let mut flip = |light| {
        f.c.flip_theme(light);
        f.c.prefs.get_or("Theme", "")
    };
    assert_eq!([flip(true), flip(true), flip(true)], ["dark", "light", "dark"]);
    for (from, to) in [("warm", "amoled"), ("amoled", "warm"), ("contrast", "light"), ("system", "light")] {
        f.c.prefs.set("Theme", from).unwrap();
        f.c.flip_theme(false);
        assert_eq!(f.c.prefs.get_or("Theme", ""), to);
    }
}

#[test]
fn own_colors_are_edited_and_kept() {
    let mut f = Fake::new("scheme", "Theme=light", false);
    let has = |f: &Fake, id| f.c.settings(2).iter().any(|r| r.id == id);
    f.c.choose_setting(Setting::Theme, 6); // своей схемы ещё нет — сначала редактор
    assert_eq!((f.c.prefs.get_or("Theme", ""), f.c.effects()), ("light".into(), vec![Effect::EditScheme]));
    assert!(has(&f, Setting::Accent));
    let s = zcore::theme::Scheme::parse("101418,1A2030,EEF2FF,4D9FFF").unwrap();
    f.c.save_scheme(s);
    assert_eq!((f.c.prefs.get_or("Theme", ""), f.c.scheme(), f.c.effects()), ("custom".into(), Some(s), vec![Effect::Look]));
    assert!(!has(&f, Setting::Accent));
    f.c.choose_setting(Setting::Theme, 1);
    f.c.choose_setting(Setting::Theme, 6);
    assert_eq!((f.c.prefs.get_or("Theme", ""), f.c.effects()), ("custom".into(), vec![Effect::Look, Effect::Look]));
}

#[test]
fn search_finds_pages_settings_and_strategies() {
    use zcore::control::{EditKind, Go};
    let f = Fake::new("find", "", false);
    let first = |q: &str| f.c.find(q).first().map(|h| h.go.clone());
    assert_eq!((first(""), first("   "), first("ъъъ")), (None, None, None));
    assert_eq!(first("стат"), Some(Go::Page(3)));
    assert_eq!(first("ЖУРНАЛ"), Some(Go::Page(5)));
    assert_eq!(first("тема"), Some(Go::Setting(2, false)));
    assert_eq!(first("горячая"), Some(Go::Setting(0, false)));
    // спрятанное под «Дополнительно» тоже находится
    assert_eq!((first("порты"), first("переносной")), (Some(Go::Setting(1, true)), Some(Go::Setting(3, true))));
    assert_eq!(first("мои домены"), Some(Go::List(EditKind::Domains)));
    assert_eq!(first("пинг"), Some(Go::Page(3)));
    let name = f.c.strategies[0].clone();
    assert!(f.c.find(&name).iter().any(|h| h.go == Go::Strategy(name.clone())));
    assert!(f.c.find("а").len() <= 8);
}

#[test]
fn tray_hint_is_shown_once() {
    let mut f = Fake::new("hint", "", false);
    f.c.hidden_to_tray();
    assert!(matches!(&f.c.effects()[..], [Effect::Notify(_, t, _)] if t == "Zapret работает в трее"));
    f.c.hidden_to_tray();
    assert!(f.c.effects().is_empty());
}

#[test]
fn compare_marks_only_the_selected_strategy() {
    let mut f = Fake::new("compare", "", false);
    assert!(f.c.nothing_open());
    f.c.open_compare(f.now);
    assert_eq!(f.c.setup().unwrap().on, [true, false, false]);
    assert!(!f.c.nothing_open(), "окно с выбором нельзя убрать в трей");
}
