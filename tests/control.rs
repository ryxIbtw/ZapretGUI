//! Поведение главной страницы: кнопка, сторож, проверки, автовосстановление, пауза. Обход и сеть поддельные,
//! папка и настройки временные.
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use zcore::control::*;
use zcore::dt::Dt;
use zcore::pick::{PickResult, Run, save_history, when_text};
use zcore::prefs::Prefs;
use zcore::stats::{Service, StatsFile};
use zcore::zapret::Zapret;

/// Программа с поддельным обходом: `seen` — что «работает» в системе.
struct Fake {
    dir: PathBuf,
    c: Control,
    seen: Seen,
    now: Dt,
    log: Vec<Effect>,
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const GOOD: [Option<u32>; 6] = [Some(100); 6];
const NO_YT: [Option<u32>; 6] = [None, None, None, Some(100), Some(100), Some(100)];

impl Fake {
    fn new(name: &str, ini: &str, seen: Seen) -> Fake {
        let dir = std::env::temp_dir().join(format!("zapretgui-rs-c-{}-{name}", std::process::id()));
        for d in ["bin", "lists", "utils"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        for s in ["service", "general", "general (ALT)", "general (ALT2)", "general (ALT10)"] {
            fs::write(dir.join(format!("{s}.bat")), "").unwrap();
        }
        for f in ["service.bat", r"bin\winws.exe", r"bin\WinDivert.dll", r"bin\WinDivert64.sys", r"bin\cygwin1.dll", r"lists\list-general.txt"] {
            fs::write(dir.join(f), "x").unwrap();
        }
        fs::write(dir.join("ZapretGUI.ini"), ini.replace('|', "\r\n").replace('/', "|")).unwrap();
        let now = Dt::now().date().add_secs(12 * 3600);
        let prefs = Prefs::open(&dir);
        let c = Control::new(prefs, Arc::new(Zapret::new(&dir)), &seen);
        Fake { dir, c, seen, now, log: Vec::new() }
    }

    fn drain(&mut self) -> Vec<Effect> {
        let e = self.c.effects();
        self.log.extend(e.clone());
        e
    }

    /// Прошло столько секунд: программа смотрит на систему и отвечает, что делать.
    fn pass(&mut self, sec: i64) -> Vec<Effect> {
        self.now = self.now.add_secs(sec);
        self.c.tick(self.now, &self.seen, || false);
        self.drain()
    }

    /// Начатое включение или выключение закончилось.
    fn done(&mut self, r: Result<Option<u32>, &str>) -> Vec<Effect> {
        self.c.finished(self.now, r.map_err(String::from), &self.seen);
        self.drain()
    }

    fn up(&mut self, pid: u32) -> Vec<Effect> {
        self.seen.pids = vec![pid];
        self.done(Ok(Some(pid)))
    }

    fn down(&mut self) -> Vec<Effect> {
        self.seen.pids.clear();
        self.done(Ok(None))
    }

    fn sites(&mut self, ms: [Option<u32>; 6]) -> Vec<Effect> {
        self.answer(Sites { ms: ms.to_vec(), net: true, ..Default::default() })
    }

    fn answer(&mut self, s: Sites) -> Vec<Effect> {
        assert!(self.c.checking(), "ответ без проверки");
        self.c.checked(self.now, s);
        self.drain()
    }

    /// Включить и пройти первую проверку.
    fn run(&mut self, ms: [Option<u32>; 6]) {
        self.c.toggle();
        self.up(7);
        assert_eq!(self.pass(6), [Effect::Check]);
        self.sites(ms);
    }

    fn journal(&self) -> String {
        self.c.journal.read().join("\n")
    }
    fn notices(&self) -> Vec<String> {
        self.log.iter().filter_map(|e| if let Effect::Notify(_, title, _) = e { Some(title.clone()) } else { None }).collect()
    }
}

fn start(name: &str) -> Effect {
    Effect::Start(name.into(), false)
}

#[test]
fn button_turns_on_and_off() {
    let mut f = Fake::new("button", "Strategy=general (ALT)", Seen::default());
    f.c.launched("4");
    assert_eq!(f.drain(), [Effect::Check]);
    f.sites([None; 6]);
    assert_eq!((f.c.headline().title.as_str(), f.c.tray_state()), ("Обход выключен", TrayState::Off));

    f.c.toggle();
    assert_eq!(f.drain(), [start("general (ALT)")]);
    assert_eq!((f.c.headline().title.as_str(), f.c.tray_state()), ("Запуск…", TrayState::Busy));
    f.c.toggle(); // второй щелчок, пока включается, ничего не делает
    assert_eq!(f.drain(), []);
    f.up(7);
    assert!(f.c.running());
    assert_eq!(f.pass(4), [], "сайтам нужно несколько секунд");
    assert_eq!(f.pass(2), [Effect::Check]);
    f.sites(GOOD);
    assert_eq!((f.c.headline().title.as_str(), f.c.tray_state()), ("Обход работает", TrayState::On));
    assert_eq!(f.c.site_card(Service::YouTube).unwrap().1, "3/3 · 100 мс");
    assert_eq!(f.c.tray_tip(), "Zapret — работает\ngeneral (ALT)\nYouTube 3/3 · Discord 3/3");

    f.c.toggle();
    assert_eq!(f.drain(), [Effect::Stop]);
    f.down();
    assert!(!f.c.running());
    assert_eq!(f.pass(20), [Effect::Check], "выключили сами — сторож не включает");

    let recs = StatsFile::new(f.dir.join("ZapretGUI-data/stats.tsv")).load(f.now.date());
    assert_eq!(recs.iter().map(|r| (r.on, r.strategy.as_str(), r.yt, r.dc)).collect::<Vec<_>>(), [(false, "", 0, 0), (true, "general (ALT)", 3, 3)]);
    for s in ["Программа запущена, ZapretGUI v4", "Обход включён: general (ALT)", "Обход выключен"] {
        assert!(f.journal().contains(s), "{s}\n{}", f.journal());
    }
}

#[test]
fn check_started_before_switching_is_dropped() {
    let mut f = Fake::new("epoch", "", Seen::default());
    f.c.check_now();
    f.c.toggle();
    f.up(7);
    f.sites([None; 6]); // начата ещё без обхода
    assert_eq!(f.c.headline().title, "Обход включён");
    assert!(f.c.site_card(Service::YouTube).is_none());
    assert!(!f.dir.join("ZapretGUI-data/stats.tsv").exists());
    assert_eq!(f.pass(6), [Effect::Check]);
}

#[test]
fn old_check_does_not_judge_new_bypass() {
    let mut f = Fake::new("fresh", "Watchdog=0", Seen::default());
    f.c.launched("4");
    f.sites(NO_YT); // обход ещё выключен
    f.c.toggle();
    f.up(7);
    let waiting = |f: &Fake, when: &str| {
        let h = f.c.headline();
        assert_eq!((h.title.as_str(), h.sub.as_str()), ("Обход включён", "проверяю YouTube и Discord…"), "{when}");
        assert_eq!((f.c.tray_state(), f.c.tray_tip().contains("сбой"), f.c.check_soon()), (TrayState::On, false, true), "{when}");
        assert!(f.c.site_card(Service::YouTube).is_none(), "{when}");
    };
    waiting(&f, "после включения");
    f.pass(6);
    f.sites(GOOD);
    assert_eq!((f.c.headline().title.as_str(), f.c.check_soon()), ("Обход работает", false));

    f.c.select("general (ALT2)"); // и хороший прежний ответ не про новую стратегию
    f.up(8);
    waiting(&f, "после смены стратегии");
    assert_eq!(f.pass(6), [Effect::Check]);
    f.sites(NO_YT);
    assert_eq!((f.c.headline().title.as_str(), f.c.tray_state()), ("YouTube не открывается", TrayState::Bad));

    // обход закрыли и запустили мимо программы: проверка назначается сама, а не через минуту
    f.seen.pids.clear();
    f.pass(2);
    f.seen.pids = vec![9];
    f.pass(2);
    waiting(&f, "запущен не программой");
    assert_eq!(f.pass(6), [Effect::Check]);
}

#[test]
fn watchdog_restarts_three_times() {
    let mut f = Fake::new("watch", "", Seen::default());
    f.run(GOOD);
    for n in 1..=3 {
        f.seen.pids.clear();
        assert_eq!(f.pass(2).last(), Some(&start("general")), "перезапуск {n}");
        f.up(7 + n);
        f.pass(2);
    }
    f.seen.pids.clear();
    assert!(!f.pass(2).contains(&start("general")));
    assert!(!f.pass(60).contains(&start("general")));
    assert_eq!(f.notices(), ["Обход остановился"; 4]);
    assert!(f.journal().contains("3 перезапуска за 5 минут не помогли"));
}

#[test]
fn watchdog_retries_failed_restart_and_can_be_off() {
    let mut f = Fake::new("watch2", "", Seen::default());
    f.run(GOOD);
    f.seen.pids.clear();
    f.pass(2);
    f.done(Err("нет драйвера")); // окно с ошибкой не выскакивает
    assert!(!f.log.iter().any(|e| matches!(e, Effect::Failed(..) | Effect::NotStarted(..))));
    assert!(!f.pass(4).contains(&start("general")));
    assert!(f.pass(8).contains(&start("general")));

    let mut f = Fake::new("watch3", "Watchdog=0", Seen::default());
    f.run(GOOD);
    f.seen.pids.clear();
    assert!(!f.pass(2).contains(&start("general")));
    assert_eq!(f.notices(), ["Обход остановился"]);
    f.pass(2);
    assert_eq!(f.notices().len(), 1);
}

#[test]
fn failed_start_is_shown() {
    let mut f = Fake::new("fail", "", Seen::default());
    f.c.toggle();
    f.drain();
    assert_eq!(f.done(Err("причина")), [Effect::NotStarted("Запуск".into(), "причина".into())]);
    assert!(!f.pass(30).contains(&start("general")), "сам не повторяет");
}

/// Не хватает файлов: программа называет их, предлагает вернуть и потом включает обход.
#[test]
fn lost_files_are_named_and_returned() {
    let mut f = Fake::new("lost", "", Seen::default());
    let dll = f.dir.join(r"bin\WinDivert.dll");
    fs::write(f.dir.join("general.bat"), "start \"z\" \"%BIN%winws.exe\" --hostlist=\"%LISTS%list-google.txt\" --hostlist=\"%LISTS%list-general-user.txt\" --fake=\"%BIN%tls.bin\"\r\n").unwrap();
    fs::write(f.dir.join(r"bin\tls.bin"), "x").unwrap();
    fs::remove_file(&dll).unwrap();
    f.c.window_opened();
    f.c.toggle();
    f.drain();
    assert_eq!(f.done(Err("winws закрылся")), [], "вместо общей ошибки — вопрос про файлы");
    let d = f.c.dialog().unwrap().clone();
    assert!(d.text.contains("не хватает файлов") && d.text.contains(r"bin\WinDivert.dll") && d.text.contains(r"lists\list-google.txt"), "{}", d.text);
    assert!(!d.text.contains("tls.bin") && !d.text.contains("-user.txt") && d.text.contains(f.dir.to_str().unwrap()), "{}", d.text);
    assert!(f.journal().contains("Не хватает файлов zapret: bin\\WinDivert.dll"));
    f.c.answer(f.now, 1); // «Скопировать путь» вопрос не закрывает
    assert!(matches!(&f.drain()[..], [Effect::Copy(path, _)] if *path == f.dir.display().to_string()));
    f.c.answer(f.now, 2);
    assert_eq!(f.drain(), [Effect::Job(Job::Restore(false))]);
    let off = f.seen.clone();
    let google = f.dir.join(r"lists\list-google.txt");
    fs::write(&dll, "x").unwrap();
    fs::write(&google, "x").unwrap();
    f.c.job_done(f.now, JobDone::default(), &off);
    assert!(f.drain().contains(&start("general")), "файлы вернулись — обход включается");
    f.up(7);

    // проверка файлов из настроек обход сама не включает
    f.c.toggle();
    f.down();
    fs::remove_file(&google).unwrap();
    f.c.press_setting(Setting::Verify);
    assert!(f.c.dialog().unwrap().text.contains("list-google.txt"), "смотрит и файлы выбранной стратегии");
    f.c.answer(f.now, 2);
    fs::write(&google, "x").unwrap();
    f.c.job_done(f.now, JobDone::default(), &off);
    assert!(!f.drain().contains(&start("general")));
    fs::remove_file(&google).unwrap();

    // окна нет: уведомление, а вопрос ждёт, пока его откроют
    f.c.window_closed();
    f.c.toggle();
    f.drain();
    f.done(Err("winws закрылся"));
    assert_eq!(f.notices(), ["Обход не включился"]);
    f.c.window_opened();
    assert!(f.c.dialog().is_some());
}

#[test]
fn watchdog_names_lost_files() {
    let mut f = Fake::new("watch4", "", Seen::default());
    f.run(GOOD);
    f.seen.pids.clear();
    fs::remove_file(f.dir.join(r"bin\winws.exe")).unwrap();
    for _ in 0..20 {
        if f.pass(11).contains(&start("general")) {
            f.done(Err("Не найден bin\\winws.exe"));
        }
    }
    assert_eq!(f.notices().last().unwrap(), "Обход не включился");
    assert_eq!(f.notices().len(), 4);
    assert!(f.c.dialog().unwrap().text.contains(r"bin\winws.exe"));
}

/// Значок не говорит «работает», пока это не показала проверка.
#[test]
fn tray_tip_is_honest() {
    let mut f = Fake::new("tip", "", Seen::default());
    let tip = |f: &Fake| f.c.tray_tip().lines().next().unwrap().to_string();
    assert_eq!(tip(&f), "Zapret — выключено");
    f.c.toggle();
    f.up(7);
    assert_eq!(tip(&f), "Zapret — включён, проверяю сайты");
    f.pass(6);
    f.sites(GOOD);
    assert_eq!(tip(&f), "Zapret — работает");
    f.pass(61);
    f.sites(NO_YT);
    assert_eq!(tip(&f), "Zapret — сбой");
    f.pass(61);
    f.answer(Sites { ms: vec![None; 6], ..Default::default() });
    assert_eq!(f.c.tray_tip(), "Zapret — нет интернета\ngeneral");
    f.pass(61);
    f.answer(Sites { ms: GOOD.to_vec(), net: true, fake: Some("youtube.com → 198.18.0.1".into()), ..Default::default() });
    assert_eq!(f.c.tray_tip(), "Zapret — включён, проверки идут через VPN\ngeneral");
}

/// Про «Обход с Windows» программа спрашивает один раз — когда обход включили и он заработал.
#[test]
fn autostart_is_offered_once() {
    let ask = |name: &str, ini: &str, ms| {
        let mut f = Fake::new(name, &format!("WelcomeShown=1|{ini}"), Seen::default());
        f.c.window_opened();
        f.run(ms);
        f
    };
    let mut f = ask("auto1", "", GOOD);
    assert_eq!(f.c.dialog().unwrap().title, "Обход с Windows");
    f.c.answer(f.now, 0);
    f.c.toggle();
    f.down();
    f.run(GOOD);
    assert!(f.c.dialog().is_none() && !f.c.tile_on(Tile::Autostart), "второй раз не спрашивает");

    let mut f = ask("auto2", "", GOOD);
    f.c.answer(f.now, 1);
    assert!(f.drain().contains(&Effect::Start("general".into(), true)) && f.c.tile_on(Tile::Autostart));

    // ещё не заработал — рано; заработал со второй проверки — пора
    let mut f = ask("auto3", "", NO_YT);
    assert!(f.c.dialog().is_none());
    f.pass(61);
    f.sites(GOOD);
    assert_eq!(f.c.dialog().unwrap().title, "Обход с Windows");
    // человек уже решил сам — незачем
    assert!(ask("auto4", "Autostart=0", GOOD).c.dialog().is_none());
    assert!(ask("auto5", "AutoApps=game.exe", GOOD).c.dialog().is_none());
    // окна нет — спросит в другой раз
    let mut f = Fake::new("auto6", "WelcomeShown=1", Seen::default());
    f.run(GOOD);
    f.c.window_opened();
    assert!(f.c.dialog().is_none());
    f.c.toggle();
    f.down();
    f.run(GOOD);
    assert!(f.c.dialog().is_some());
}

#[test]
fn broken_sites_warn_once_and_recover() {
    let mut f = Fake::new("alerts", "", Seen::default());
    f.run(NO_YT);
    assert_eq!(f.c.headline().title, "YouTube не открывается");
    assert_eq!(f.c.tray_state(), TrayState::Bad);
    assert!(f.c.top_banner().unwrap().0.text.starts_with("YouTube не открывается после включения"));
    assert!(f.notices().is_empty(), "одна неудача — ещё не повод");
    for _ in 0..3 {
        assert_eq!(f.pass(61), [Effect::Check]);
        f.sites(NO_YT);
    }
    assert_eq!(f.notices(), ["YouTube не открывается"]);
    f.pass(61);
    f.sites(GOOD);
    assert_eq!(f.notices(), ["YouTube не открывается", "Обход снова работает"]);
    assert!(f.c.top_banner().is_none());
    // нет интернета — стратегия не виновата
    for _ in 0..3 {
        f.pass(61);
        f.answer(Sites { ms: vec![None; 6], ..Default::default() });
    }
    assert_eq!(f.c.headline().title, "Нет интернета");
    assert_eq!(f.journal().matches("Нет интернета").count(), 1);
    // программа в трее: об обрыве одно уведомление, пока интернет не вернётся
    let lost = |f: &Fake| f.notices().iter().filter(|n| *n == "Обход включён, а интернета нет").count();
    let fall = |f: &mut Fake, n: usize| {
        for _ in 0..n {
            f.pass(61);
            f.answer(Sites { ms: vec![None; 6], ..Default::default() });
        }
    };
    assert_eq!((f.notices().len(), lost(&f)), (3, 1));
    fall(&mut f, 4);
    assert_eq!(lost(&f), 1);
    f.pass(61);
    f.sites(GOOD);
    fall(&mut f, 2);
    assert_eq!(lost(&f), 1, "две неудачи подряд — ещё не повод");
    fall(&mut f, 1);
    assert_eq!(lost(&f), 2);
    // окно открыто: там и так есть строка
    f.pass(61);
    f.sites(GOOD);
    f.c.window_opened();
    fall(&mut f, 5);
    assert_eq!(lost(&f), 2);
}

const NO_VIDEO: [Option<u32>; 6] = [Some(100), Some(100), None, Some(100), Some(100), Some(100)];

/// zapret 2 с YouTube WS; стратегия ALT2 его не подключает.
fn with_ws(name: &str, ini: &str, mode: &str) -> Fake {
    let f = Fake::new(name, ini, Seen::default());
    fs::write(f.dir.join("service.bat"), "set \"LOCAL_VERSION=2.0.0\"\r\n:youtube_ws_mode\r\n").unwrap();
    for s in ["general", "general (ALT)"] {
        fs::write(f.dir.join(format!("{s}.bat")), "\"%BIN%winws2.exe\" %YoutubeWSProfile% --x\r\n").unwrap();
    }
    f.c.z.set_ws_mode(mode).unwrap();
    f
}

#[test]
fn video_failure_points_to_youtube_ws() {
    let mut f = with_ws("video", "", "ws-disorder");
    f.run(NO_VIDEO);
    let h = f.c.headline();
    assert_eq!(h.title, "Видео YouTube не грузится");
    assert_eq!(h.sub, "попробуйте другой режим YouTube WS или смените стратегию");
    let b = f.c.top_banner().unwrap().0.clone();
    assert_eq!(b.text, "Сайт YouTube открывается, а видео не грузится: попробуйте другой режим YouTube WS");
    assert_eq!(b.action, Some(BannerAction::Ws));
    f.pass(61);
    f.sites(NO_VIDEO);
    let (title, text) = f.log.iter().find_map(|e| if let Effect::Notify(_, a, b) = e { Some((a.clone(), b.clone())) } else { None }).unwrap();
    assert_eq!(title, "Видео YouTube не грузится");
    assert_eq!(text, "Сайт открывается. Откройте программу и попробуйте другой режим YouTube WS");
    f.c.banner_action(f.now);
    assert_eq!(f.drain(), [Effect::ShowBypassSettings]);
    assert_eq!(f.c.z.ws_mode(), "ws-disorder", "режим сама не меняет");

    // не открывается что-то ещё — дело не в видео
    for ms in [NO_YT, [Some(1), Some(1), None, None, Some(1), Some(1)], [Some(1), None, None, Some(1), Some(1), Some(1)]] {
        f.pass(61);
        f.sites(ms);
        assert!(!f.c.headline().title.contains("Видео"), "{ms:?}");
        assert!(f.c.headline().sub.starts_with("смените стратегию"));
    }
}

#[test]
fn video_advice_fits_the_setup() {
    let banner = |f: &Fake| f.c.top_banner().map(|(b, _)| (b.text.clone(), b.action)).unwrap();
    // WS выключен, его плитка на главной: в настройках его нет, вести туда незачем
    let mut f = with_ws("video-off", "Tiles=ws,game", "disabled");
    f.run(NO_VIDEO);
    assert_eq!(f.c.headline().sub, "включите YouTube WS или смените стратегию");
    assert_eq!(banner(&f), ("Сайт YouTube открывается, а видео не грузится: включите YouTube WS".into(), None));

    // стратегия без WS и zapret без WS: режим не поможет
    let old = Fake::new("video-old", "", Seen::default());
    for mut f in [with_ws("video-alt2", "Strategy=general (ALT2)", "ws-disorder"), old] {
        f.run(NO_VIDEO);
        assert_eq!(f.c.headline().title, "Видео YouTube не грузится");
        assert!(f.c.headline().sub.starts_with("смените стратегию"));
        assert_eq!(banner(&f), ("Сайт YouTube открывается, а видео не грузится: попробуйте другую стратегию".into(), Some(BannerAction::Pick)));
    }

    // работало и сломалось: та же строка с кнопкой, один раз
    let mut f = with_ws("video-later", "", "ws-fake");
    f.run(GOOD);
    f.pass(61);
    f.sites(NO_VIDEO);
    assert_eq!(banner(&f).1, Some(BannerAction::Ws));
    f.c.close_banner();
    f.pass(61);
    f.sites(NO_VIDEO);
    assert!(f.c.top_banner().is_none(), "закрытая строка не возвращается");
    f.pass(61);
    f.sites(GOOD);
    f.pass(61);
    f.sites(NO_VIDEO);
    assert!(f.c.top_banner().is_some());
    f.pass(61);
    f.sites(GOOD);
    assert!(f.c.top_banner().is_none());
}

#[test]
fn old_warning_goes_away_with_the_bypass() {
    let mut f = Fake::new("banner", "", Seen::default());
    f.run(NO_YT);
    assert!(f.c.top_banner().is_some());
    f.c.toggle();
    assert!(f.c.top_banner().is_none());
}

#[test]
fn vpn_results_are_not_about_bypass() {
    let mut f = Fake::new("vpn", "AutoFix=1", Seen::default());
    f.run(GOOD);
    for _ in 0..8 {
        f.pass(61);
        f.answer(Sites { ms: NO_YT.to_vec(), net: true, fake: Some("youtube.com → 198.18.0.1".into()), ..Default::default() });
    }
    assert!(f.notices().is_empty());
    assert_eq!(f.c.selected, "general");
    assert_eq!(f.c.headline().title, "Обход включён");
    assert_eq!(f.journal().matches("Проверки идут через VPN").count(), 1);
    assert_eq!(f.c.top_banner().unwrap().0.action, Some(BannerAction::Diagnostics));
    f.pass(61);
    f.sites(GOOD);
    assert!(f.c.top_banner().is_none());
    assert_eq!(f.journal().matches("Проверки снова идут напрямую").count(), 1);
}

/// VPN без подмены адресов не пустил проверку мимо себя: «работает» она показала про него, а не про обход.
#[test]
fn checks_through_plain_vpn() {
    let vpn = |ms: [Option<u32>; 6]| Sites { ms: ms.to_vec(), net: true, tun: Some("WireGuard Tunnel".into()), ..Default::default() };
    let mut f = Fake::new("tun", "", Seen::default());
    f.run(GOOD);
    for _ in 0..2 {
        f.pass(61);
        f.answer(vpn(GOOD));
    }
    assert_eq!(f.c.headline().title, "Обход включён");
    assert!(f.c.tray_tip().contains("проверки идут через VPN"));
    let day = f.now.date();
    assert_eq!(f.c.stats.load(day).iter().map(|r| r.vpn).collect::<Vec<_>>(), [false, true, true]);
    assert_eq!(f.journal().matches("Проверки идут через VPN (мимо него проверить не вышло)").count(), 1);
    assert!(!f.journal().contains("WireGuard"), "названий VPN в журнале нет");
    f.pass(61);
    f.sites(GOOD);
    assert_eq!(f.c.headline().title, "Обход работает");
    // выключатель в настройках
    f.c.press_setting(Setting::PastVpn);
    f.pass(61);
    f.answer(vpn(GOOD));
    assert!(f.journal().contains("проверка мимо VPN выключена в настройках"));
    // ZapretGUI у этого VPN в исключениях: проверка шла напрямую
    let mut f = Fake::new("tun2", "TunAccepted=WireGuard Tunnel", Seen::default());
    f.run(GOOD);
    f.pass(61);
    f.answer(vpn(GOOD));
    assert_eq!(f.c.headline().title, "Обход работает");
}

/// Сторож выключен: обычный процесс никто не поднимет, а службу — может Windows.
#[test]
fn crash_without_watchdog() {
    for (name, service, text) in [("crash1", false, "перезапуска нет"), ("crash2", true, "службу может поднять сама Windows")] {
        let mut f = Fake::new(name, "Watchdog=0", Seen { pids: vec![7], service, service_strategy: service.then(|| "general".into()), ..Default::default() });
        f.c.launched("4");
        f.seen.pids.clear();
        let e = f.pass(2);
        assert!(e.iter().any(|e| matches!(e, Effect::Notify(..))) && f.journal().contains(text), "{}", f.journal());
    }
}

#[test]
fn checks_past_vpn_count() {
    let mut f = Fake::new("past", "", Seen::default());
    let past = |ms: [Option<u32>; 6]| Sites { ms: ms.to_vec(), net: true, past: true, ..Default::default() };
    f.run(GOOD);
    f.pass(61);
    f.answer(past(GOOD));
    let head = f.c.headline();
    assert!(head.sub.ends_with(" · проверено мимо VPN") && f.c.top_banner().is_none(), "{}", head.sub);
    assert!(f.c.tray_tip().contains("работает"), "{}", f.c.tray_tip());
    // такой проверке можно верить: о сбое программа скажет, а в журнале про VPN одна строка
    for _ in 0..3 {
        f.pass(61);
        f.answer(past(NO_YT));
    }
    assert_ne!(f.c.headline().title, "Обход включён");
    assert_eq!((f.journal().matches("сайты проверяются мимо него").count(), f.journal().matches("Проверки идут через VPN").count()), (1, 0));
    f.pass(61);
    f.sites(GOOD);
    assert!(!f.c.headline().sub.contains("VPN"));
    assert!(f.notices().contains(&"Без VPN: YouTube не открывается".to_string()), "{:?}", f.notices());
    // выключатель в настройках
    assert!(f.c.checks_past_vpn());
    f.c.press_setting(Setting::PastVpn);
    assert!(!f.c.checks_past_vpn());
    f.c.press_setting(Setting::PastVpn);
}

#[test]
fn auto_recovery_goes_through_strategies() {
    let mut f = Fake::new("fix", "AutoFix=1|Favorites=general (ALT10)", Seen::default());
    f.run(NO_YT);
    for _ in 0..3 {
        f.pass(61);
        f.sites(NO_YT);
    }
    f.pass(61);
    assert_eq!(f.sites(NO_YT).last(), Some(&start("general (ALT10)")), "пятая неудача, сначала избранная");
    // новая не запустилась — вернуться к прежней
    assert_eq!(f.done(Err("нет")), [start("general")]);
    assert_eq!(f.c.selected, "general");
    f.up(8);
    f.pass(6);
    f.sites(NO_YT);
    f.pass(61);
    assert_eq!(f.sites(NO_YT).last(), Some(&start("general (ALT)")), "следующей хватает двух неудач");
    f.up(9);
    f.pass(6);
    f.sites(GOOD);
    assert_eq!(f.c.selected, "general (ALT)");
    assert!(f.journal().contains("заработало на стратегии general (ALT)"));
}

/// Лучшие по прошлым подборам идут раньше избранных и остальных.
#[test]
fn auto_recovery_starts_with_the_best() {
    let mut f = Fake::new("fixbest", "AutoFix=1|Favorites=general (ALT10)", Seen::default());
    let r = |name: &str, yt: i32| PickResult { name: name.into(), mode: "std".into(), ok: yt, yt_ok: yt, yt_max: 12, total: 12, ..Default::default() };
    let run = Run { when: when_text(f.now.add_days(-1)), results: vec![r("general (ALT)", 0), r("general", 12), r("general (ALT2)", 11)] };
    save_history(&f.c.prefs.data_dir().join("pick-history.tsv"), run).unwrap();
    f.run(NO_YT);
    for _ in 0..4 {
        f.pass(61);
        f.sites(NO_YT);
    }
    let mut tried = vec![f.c.selected.clone()];
    for pid in 8..10 {
        f.up(pid);
        f.pass(6);
        f.sites(NO_YT);
        f.pass(61);
        f.sites(NO_YT);
        tried.push(f.c.selected.clone());
    }
    assert_eq!(tried, ["general (ALT2)", "general (ALT10)", "general (ALT)"]);
}

/// Включён VPN, проверки идут мимо него: стратегию не перебирать, пока он не выключится.
#[test]
fn auto_recovery_waits_for_vpn() {
    let mut f = Fake::new("fixvpn", "AutoFix=1", Seen::default());
    f.run(GOOD);
    for _ in 0..12 {
        f.pass(61);
        f.answer(Sites { ms: NO_YT.to_vec(), net: true, past: true, ..Default::default() });
    }
    assert_eq!((f.c.selected.as_str(), f.notices()), ("general", vec!["Без VPN: YouTube не открывается".to_string()]));
    f.pass(61);
    assert_eq!(f.sites(NO_YT).last(), Some(&start("general (ALT)")), "VPN выключили — можно чинить");
}

/// Нет интернета: программа сама выключает обход на несколько секунд и говорит, мешает ли он.
#[test]
fn no_internet_check() {
    let none = || Sites { ms: vec![None; 6], ..Default::default() };
    let begin = |name: &str, ipset: &str| {
        let mut f = Fake::new(name, "", Seen::default());
        fs::write(f.dir.join(r"lists\ipset-all.txt"), ipset).unwrap();
        f.run(GOOD);
        f.pass(61);
        f.answer(none());
        assert!(f.c.top_banner().is_none(), "один сбой — ещё не повод");
        f.pass(61);
        f.answer(none());
        assert_eq!(f.c.top_banner().unwrap().0.action, Some(BannerAction::TryOff));
        f.c.banner_action(f.now);
        assert_eq!(f.drain(), [Effect::ProbeOff { url: None, strategy: "general".into(), service: false }]);
        assert!(f.c.busy() && f.c.top_banner().is_none());
        f
    };
    let off = |ms, again| OffProbe { ms, again, vpn: None };
    let end = |f: &mut Fake, p: OffProbe| {
        f.c.probed_off(f.now, &p, Ok(Some(7)), &f.seen);
        assert!(!f.c.busy() && f.c.running());
        f.drain()
    };

    // мешает обход: сказано прямо, и следующая такая же проверка ответ не стирает
    let mut f = begin("net1", "1.2.3.0/24");
    end(&mut f, off(Some(40), None));
    let shown = |f: &Fake| f.c.top_banner().map(|(b, _)| (b.text.clone(), b.action));
    let first = shown(&f).unwrap();
    assert!(first.0.contains("мешает обход") && first.1 == Some(BannerAction::Pick), "{first:?}");
    f.pass(6);
    f.answer(none());
    f.pass(61);
    f.answer(none());
    assert_eq!(shown(&f), Some(first));
    assert!(f.c.headline().sub.contains("мешает обход"), "{}", f.c.headline().sub);
    f.c.close_banner();
    f.pass(61);
    f.answer(none());
    assert_eq!(shown(&f), None, "закрытая строка не возвращается");
    f.pass(61);
    f.sites(GOOD);
    for _ in 0..2 {
        f.pass(61);
        f.answer(none());
    }
    assert!(shown(&f).is_some(), "новый обрыв — можно предложить снова");
    // закрыли само предложение: до конца обрыва его больше нет
    f.c.close_banner();
    f.pass(61);
    f.answer(none());
    assert_eq!(shown(&f), None);
    assert!(f.c.headline().sub.contains("проверьте подключение"));
    f.pass(61);
    f.sites(GOOD);
    assert_eq!(shown(&f), None, "интернет вернулся");

    // обход не включился обратно: винить его рано
    let mut f = begin("net6", "1.2.3.0/24");
    f.seen.pids.clear();
    f.c.probed_off(f.now, &off(Some(40), None), Err("нет".into()), &f.seen);
    assert!(f.journal().contains("неясно, он ли мешал") && !f.journal().contains("интернету мешает обход"), "{}", f.journal());
    assert_eq!(shown(&f), None);

    // пустой список — это «Все IP»: чаще всего виноват он
    let mut f = begin("net5", "");
    end(&mut f, off(Some(40), None));
    assert!(shown(&f).unwrap().0.contains("«Все IP»") && shown(&f).unwrap().1.is_none());

    // дело не в обходе; после нового включения можно спросить снова
    let mut f = begin("net2", "");
    end(&mut f, off(None, None));
    assert!(shown(&f).unwrap().0.contains("дело не в нём") && shown(&f).unwrap().1.is_none());
    f.pass(6);
    f.answer(none());
    assert!(f.c.headline().sub.starts_with("обход ни при чём"), "{}", f.c.headline().sub);
    f.c.toggle();
    f.down();
    assert_eq!(shown(&f), None);

    // случайный сбой
    let mut f = begin("net3", "");
    let e = end(&mut f, off(Some(40), Some(50)));
    assert!(shown(&f).is_none() && e.iter().any(|e| matches!(e, Effect::Say(s, false) if s.contains("случайный сбой"))));

    // что включать обратно, неизвестно — не предлагать
    let mut f = Fake::new("net4", "RunPid=1", Seen { pids: vec![7], ..Default::default() });
    f.c.launched("4");
    f.drain();
    for _ in 0..3 {
        f.answer(none());
        f.pass(61);
    }
    assert!(f.c.running() && shown(&f).is_none());
}

/// Открываются только российские сайты: стратегия не виновата, а обход проверяется по зарубежному сайту.
#[test]
fn only_russian_sites() {
    let home = |past| Sites { ms: vec![None; 6], home: true, past, ..Default::default() };
    let mut f = Fake::new("home", "AutoFix=1", Seen::default());
    fs::write(f.dir.join(r"lists\ipset-all.txt"), "1.2.3.0/24").unwrap();
    f.run(GOOD);
    for _ in 0..8 {
        f.pass(61);
        f.answer(home(false));
    }
    let h = f.c.headline();
    assert!(h.title == "Только российские сайты" && h.sub.contains("белые списки"), "{h:?}");
    assert_eq!((f.c.selected.as_str(), f.notices()), ("general", vec!["Открываются только российские сайты".to_string()]));
    assert!(f.c.tray_tip().contains("только российские сайты") && f.journal().contains("Открываются только российские сайты"));
    f.c.banner_action(f.now);
    let e = f.drain();
    assert!(matches!(&e[0], Effect::ProbeOff { url: Some(u), .. } if u.contains("msftconnecttest")), "{e:?}");
    f.c.probed_off(f.now, &OffProbe::default(), Ok(Some(7)), &f.seen);
    f.drain();
    assert!(f.c.top_banner().unwrap().0.text.contains("обход тут не поможет"));
    f.pass(6);
    f.answer(home(false));
    assert!(f.c.headline().sub.contains("обход тут не поможет"));
    // мимо VPN открываются только российские, а через него у человека всё может работать: уведомления нет
    let mut f = Fake::new("home2", "", Seen::default());
    f.run(GOOD);
    for _ in 0..4 {
        f.pass(61);
        f.answer(home(true));
    }
    assert!(f.notices().is_empty() && f.c.headline().sub.ends_with("проверено мимо VPN"));
}

#[test]
fn auto_recovery_gives_up_for_an_hour() {
    let mut f = Fake::new("fix2", "AutoFix=1", Seen::default());
    f.run(NO_YT);
    let mut starts = Vec::new();
    for _ in 0..50 {
        f.pass(61);
        if f.c.checking() {
            f.sites(NO_YT);
        }
        if f.c.busy() {
            starts.push(f.c.selected.clone());
            f.up(9);
        }
    }
    assert_eq!(starts, ["general (ALT)", "general (ALT2)", "general (ALT10)", "general"]);
    assert_eq!(f.notices(), ["YouTube не открывается", "Автовосстановление не помогло"]);
    assert!(!f.c.steps().unwrap()[0].title.contains("остальные"), "проверены все");
    if !f.c.checking() {
        f.pass(61);
    }
    f.sites(GOOD);
    assert!(f.c.steps().is_none(), "заработало само — советы не нужны");
}

#[test]
fn pause_ends_by_itself() {
    let mut f = Fake::new("pause", "Strategy=general (ALT2)", Seen::default());
    f.run(GOOD);
    f.c.pause(f.now, 15);
    assert_eq!(f.drain()[0], Effect::Stop);
    f.down();
    assert!(f.c.headline().title.starts_with("Пауза до "));
    assert!(!f.pass(14 * 60).contains(&start("general (ALT2)")));
    f.sites(GOOD);
    assert_eq!(f.pass(61), [start("general (ALT2)")]);
    f.up(8);
    assert!(f.c.paused_until().is_none());
}

#[test]
fn follows_programs_but_respects_the_person() {
    let mut f = Fake::new("apps", "AutoApps=game.exe", Seen::default());
    assert_eq!(f.c.programs(), ["game.exe"]);
    f.seen.program = Some("game.exe".into());
    assert_eq!(f.pass(2), [start("general")]);
    f.up(7);
    f.c.toggle(); // человек выключил во время игры
    f.drain();
    f.down();
    for _ in 0..5 {
        assert!(!f.pass(6).contains(&start("general")));
    }
    // новая игра — снова включить, закрыли — выключить
    f.seen.program = None;
    f.pass(2);
    f.seen.program = Some("game.exe".into());
    assert!(f.pass(2).contains(&start("general")));
    f.up(8);
    f.seen.program = None;
    assert!(f.pass(2).contains(&Effect::Stop));
}

#[test]
fn stopped_service_is_started_by_button() {
    let seen = Seen { service: true, service_strategy: Some("general (ALT)".into()), ..Default::default() };
    let mut f = Fake::new("service", "Strategy=general", seen);
    f.c.launched("4");
    assert_eq!(f.c.selected, "general (ALT)", "стратегия службы важнее настройки");
    assert_eq!(f.c.headline().title, "Служба остановлена");
    assert_eq!(f.c.top_banner().unwrap().0.action, Some(BannerAction::StartService));
    f.drain();
    f.pass(30);
    assert!(!f.c.busy(), "сама не запускается");
    f.c.toggle();
    assert_eq!(f.drain(), [Effect::Start("general (ALT)".into(), true)]);
    f.seen.pids = vec![5];
    f.done(Ok(None));
    f.pass(2);
    assert!(f.c.top_banner().is_none());
}

#[test]
fn arrows_tiles_and_order() {
    let mut f = Fake::new("tiles", "Tiles=auto,ws,game,ipset,guistart,auto", Seen::default());
    f.c.step(false);
    assert_eq!(f.c.selected, "general (ALT10)");
    f.c.step(true);
    assert_eq!(f.c.selected, "general");
    assert_eq!(f.drain(), [], "выключенный обход не включается");
    // в этом zapret нет YouTube WS
    assert_eq!(f.c.tiles(), [Tile::Autostart, Tile::Game, Tile::Ipset, Tile::GuiStart]);
    f.c.choose(Tile::Game, 2);
    assert_eq!(f.c.choices(Tile::Game)[2], ("TCP".into(), true));
    f.c.choose(Tile::Ipset, 0);
    assert!(matches!(&f.drain()[..], [Effect::Say(_, true)]), "сохранённого списка нет");
    f.run(GOOD);
    f.c.flip(Tile::Autostart);
    assert_eq!(f.drain(), [Effect::Start("general".into(), true)]);
    f.done(Ok(None));

    let f = Fake::new("fav", "Favorites=general (ALT2)/general (ALT10)/чужая", Seen::default());
    let order: Vec<String> = f.c.menu_order().into_iter().map(|(s, _)| s).collect();
    assert_eq!(order, ["general (ALT2)", "general (ALT10)", "general", "general (ALT)"]);
}

#[test]
fn weekly_summary_and_quiet_games() {
    let mut f = Fake::new("weekly", "WeeklyLast=2020-01-01", Seen::default());
    let day = f.now.date().add_days(-2);
    let line = |h: i64, yt: i32| {
        let r = zcore::stats::Rec { t: day.add_secs(h * 60), on: true, strategy: "general".into(), yt, yt_max: 3, dc: 3, dc_max: 3, ..Default::default() };
        r.to_line() + "\r\n"
    };
    fs::create_dir_all(f.dir.join("ZapretGUI-data")).unwrap();
    fs::write(f.dir.join("ZapretGUI-data/stats.tsv"), (0..60).map(|m| line(m, if m == 30 { 0 } else { 3 })).collect::<String>()).unwrap();
    f.pass(2);
    assert_eq!(f.notices(), ["Zapret за неделю"]);
    assert!(f.journal().contains("Discord 100%, сбоев: 1"), "{}", f.journal());
    f.sites(GOOD);
    f.pass(3700);
    assert_eq!(f.notices().len(), 1);
    f.sites(GOOD);
    // во время игры сайты не проверяются
    f.now = f.now.add_secs(70);
    f.c.tick(f.now, &f.seen, || true);
    assert_eq!(f.drain(), []);
    f.c.tick(f.now, &f.seen, || false);
    assert_eq!(f.drain(), [Effect::Check]);
}

#[test]
fn own_services_alert_after_two_failures() {
    let mut f = Fake::new("own", "Services=Twitch/https:\\\\twitch.tv", Seen::default());
    fs::write(f.dir.join("ZapretGUI.ini"), "Services=Twitch|https://twitch.tv;битый\r\n").unwrap();
    f.c.prefs = Prefs::open(&f.dir);
    f.run(GOOD);
    for (ms, notices) in [(None, 0), (None, 1), (None, 1), (Some(90), 2)] {
        f.pass(61);
        f.answer(Sites { ms: GOOD.to_vec(), net: true, own: vec![ms], ..Default::default() });
        assert_eq!(f.notices().len(), notices);
    }
    assert_eq!(f.c.own_cards(), [("Twitch".to_string(), Some(true), "90 мс".to_string())]);
}
