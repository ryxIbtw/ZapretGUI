//! Вместо `bypass` в сборке для показа (`--features demo`): ничего не запускает и в сеть не ходит.
//! Стратегии с «ALT2» не открывают YouTube, с «EXP» — только видео, с «ALT3» — не запускаются.
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use zcore::control::{self, Job, JobDone, OffProbe, PickCheck, Seen, Sites, Target};
use zcore::diag::{self, Fix, HostsDiff, Item, Level};
use zcore::flow_test::{self, Bypass, Event, Mode, Outcome, pick_with};
use zcore::net::Stop;
use zcore::pick::PickResult;
use zcore::task::Task;
use zcore::update::{self, Release, Sum, Updated};
use zcore::zapret::Zapret;

static ON: Mutex<Option<(String, bool)>> = Mutex::new(None);

pub fn seen(_: &[String]) -> Seen {
    match &*ON.lock().unwrap() {
        Some((s, service)) => Seen { pids: vec![1], service: *service, service_strategy: service.then(|| s.clone()), program: None },
        None => Seen::default(),
    }
}

pub fn start(_: &Zapret, strategy: &str, service: bool) -> Result<Option<u32>, String> {
    std::thread::sleep(Duration::from_millis(900));
    if strategy.contains("ALT3") {
        *ON.lock().unwrap() = None;
        return Err("winws2 закрылся сразу после запуска.\n\nПоказательная ошибка: так выглядит длинное объяснение, почему обход не включился и что с этим делать.".into());
    }
    *ON.lock().unwrap() = Some((strategy.into(), service));
    Ok((!service).then_some(1))
}

pub fn timestamps_enabled() -> bool {
    false
}

pub fn stop() {
    std::thread::sleep(Duration::from_millis(300));
    *ON.lock().unwrap() = None;
}

pub fn check(own: &[String], _: impl FnOnce(&str) + Send + 'static) -> Sites {
    std::thread::sleep(Duration::from_millis(500));
    let on = ON.lock().unwrap().clone();
    // показать, как программа выглядит, когда с обходом не открывается вообще ничего
    if on.is_some() && std::env::var_os("ZG_NO_NET").is_some() {
        return Sites { ms: vec![None; 6], net: false, own: own.iter().map(|_| None).collect(), past: past(), ..Default::default() };
    }
    if only_home() {
        return Sites { ms: vec![None; 6], home: true, own: own.iter().map(|_| None).collect(), past: past(), ..Default::default() };
    }
    let yt = on.as_ref().is_some_and(|(s, _)| !s.contains("ALT2"));
    let r = |ok: bool, ms| ok.then_some(ms);
    let ms = vec![r(yt, 124), r(true, 96), r(yt && !on.as_ref().is_some_and(|(s, _)| s.contains("EXP")), 141), r(on.is_some(), 88), r(on.is_some(), 102), r(on.is_some(), 79)];
    Sites { ms, net: true, own: own.iter().map(|_| Some(210)).collect(), past: past(), tun: std::env::var("ZG_VIA_VPN").ok(), ..Default::default() }
}

/// Открываются только российские сайты, с обходом и без него.
fn only_home() -> bool {
    std::env::var_os("ZG_ONLY_HOME").is_some()
}

/// Показать, как программа выглядит при VPN, мимо которого идут проверки.
fn past() -> bool {
    std::env::var_os("ZG_PAST_VPN").is_some()
}

pub fn running_programs() -> Vec<(String, String)> {
    [("chrome.exe", "Новая вкладка"), ("Discord.exe", "Друзья — Discord"), ("game.exe", "Показательная игра"), ("steam.exe", "Steam")]
        .map(|(n, t)| (n.into(), t.into()))
        .into()
}

pub fn first_problem(_: &Zapret, _: &std::path::Path, _: &str) -> Option<(String, String)> {
    None
}

pub fn pick_check() -> PickCheck {
    std::thread::sleep(Duration::from_millis(700));
    PickCheck { curl: true, tun: Some("Показательный VPN".into()), fake: None, past: past() }
}

pub fn pick(_: &Zapret, list: &[String], mode: Mode, _: bool, _: bool, cancelled: flow_test::Cancel, on: &mut dyn FnMut(Event)) -> Outcome {
    let mut start = |s: &str| {
        *ON.lock().unwrap() = Some((s.into(), false));
        if s.contains("ALT3") { Err("показательная ошибка".into()) } else { Ok(()) }
    };
    let mut stop = || *ON.lock().unwrap() = None;
    let bypass = Bypass { start: &mut start, stop: &mut stop, retry: Duration::ZERO };
    pick_with(list, mode, bypass, cancelled, on, |name| {
        std::thread::sleep(Duration::from_millis(350));
        let bad = (name.len() as i32 * 7 + name.bytes().last().map_or(0, i32::from)) % 5;
        PickResult {
            name: name.into(), mode: mode.name().into(), ok: 36 - bad * 4, err: bad * 3, unsup: bad, total: 36,
            yt_ok: 12 - bad * 3, dc_ok: 12 - bad, yt_max: if mode == Mode::Dpi { 0 } else { 12 }, dc_max: if mode == Mode::Dpi { 0 } else { 12 },
            ping_ok: 16, blocked: bad, speed_kbps: 900.0 + f64::from(bad) * 400.0, ..Default::default()
        }
    })
}

pub fn diagnose(_: &Zapret, _: &std::path::Path, _: &str) -> Vec<Item> {
    std::thread::sleep(Duration::from_millis(600));
    let item = |level, title: &str, detail: &str, fix| Item { level, title: title.into(), detail: detail.into(), fix };
    let mut v = vec![
        item(Level::Warn, "Часы спешат на 5 минут", "Из-за этого сайты могут не открываться: их сертификаты проверяются по времени компьютера.", Some(Fix::TimeSettings)),
        item(Level::Ok, "Системный прокси выключен", "", None),
        item(Level::Ok, "Метки времени TCP включены", "", None),
    ];
    if !FIXED.load(Ordering::Relaxed) {
        let long = "Запись есть у: показательная группа. Служба zapret запускается из этой папки от имени SYSTEM, поэтому вредоносная программа могла бы \
                    подменить winws или его скрипты. «Защитить» оставит запись только администраторам, как в Program Files.";
        v.insert(0, item(Level::Bad, "Папку zapret могут менять программы без прав администратора", long, Some(Fix::ProtectFolder)));
    }
    v
}

static FIXED: AtomicBool = AtomicBool::new(false);

/// Ничего не меняет в системе: ProtectFolder «помогает», остальное — нет.
pub fn fix(f: &Fix, _: &Zapret) -> Result<(), String> {
    std::thread::sleep(Duration::from_millis(500));
    if *f != Fix::ProtectFolder {
        return Err("Показательная ошибка исправления".into());
    }
    FIXED.store(true, Ordering::Relaxed);
    Ok(())
}

/// Настоящий hosts не читает и ничего не скачивает.
pub fn check_hosts() -> Result<HostsDiff, String> {
    std::thread::sleep(Duration::from_millis(600));
    let sites = ["web.telegram.org", "t.me", "telegram.org", "my.telegram.org", "desktop.telegram.org", "discord.com", "updates.discord.com", "cdn.discordapp.com"];
    let list: Vec<String> = sites.iter().map(|s| format!("192.0.2.1 {s}")).collect();
    diag::hosts_diff("127.0.0.1 localhost\n198.51.100.7 discord.com\n", &list.join("\n"))
}

pub fn open_hosts() -> bool {
    false
}

pub fn speed() -> Option<f64> {
    std::thread::sleep(Duration::from_millis(500));
    Some(5321.0)
}

pub fn clear_discord() -> usize {
    1
}

/// Сайты с «block» в названии «не открываются», с «broken» — не открываются при включённом обходе.
/// У «blockname» нет адреса, «blockdns» — DNS молчит, «blocklocal» подменён, «blockip» не отвечает, у «blockcert» плохой
/// сертификат, с «blocktls» нет защищённого соединения. «vpn» в названии — работает обычный VPN.
pub fn probe_site(url: &str) -> (Option<u32>, Option<Stop>, Option<String>, bool) {
    std::thread::sleep(Duration::from_millis(400));
    let vpn = url.contains("vpn").then(|| "WireGuard Tunnel".to_string());
    if !url.contains("block") && !url.contains("broken") {
        return (Some(137), None, vpn, past());
    }
    let stops = [
        ("blockname", Stop::Name), ("blockdns", Stop::Dns), ("blocklocal", Stop::Local), ("blockip", Stop::Address), ("blockcert", Stop::Cert),
        ("blocktls", Stop::Secure),
    ];
    let stop = stops.iter().find(|(s, _)| url.contains(s));
    (None, Some(stop.map_or(Stop::Answer, |s| s.1)), vpn, past())
}

/// «block» не открывается и без обхода, «broken» открывается только без него.
pub fn probe_off(z: &Zapret, url: Option<&str>, strategy: &str, service: bool) -> (OffProbe, Result<Option<u32>, String>) {
    let stop = || *ON.lock().unwrap() = None;
    let probe = || {
        std::thread::sleep(Duration::from_millis(900));
        let on = ON.lock().unwrap().is_some();
        let url = url.unwrap_or("broken");
        (!only_home() && !url.contains("block") && !(on && url.contains("broken"))).then_some(137)
    };
    control::probe_off(stop, || start(z, strategy, service), probe, Duration::from_millis(300))
}

pub fn fetch_ipset() -> Result<String, String> {
    std::thread::sleep(Duration::from_millis(600));
    Ok("1.2.3.0/24\n5.6.7.8\n".into())
}

static TASKS: Mutex<Vec<&str>> = Mutex::new(Vec::new());

/// Планировщик Windows не трогает: задачи только «запоминаются».
pub fn set_task(task: &Task, on: bool) -> Result<(), String> {
    let mut all = TASKS.lock().unwrap();
    all.retain(|t| *t != task.name());
    if on {
        all.push(task.name());
    }
    Ok(())
}

pub fn task_exists(task: &Task) -> bool {
    TASKS.lock().unwrap().contains(&task.name())
}

// ---------- обновления и обслуживание: ничего не скачивается и не меняется ----------

fn fake_release() -> Release {
    Release { version: "9.9.9".into(), url: String::new(), sum: Sum::None }
}

pub fn check_updates() -> (Option<String>, Option<Release>) {
    std::thread::sleep(Duration::from_millis(500));
    (Some("9.9.9".into()), None)
}

pub fn find_release(_: Target) -> Result<Release, String> {
    std::thread::sleep(Duration::from_millis(400));
    Ok(fake_release())
}

pub fn find_past(version: &str) -> Result<Release, String> {
    std::thread::sleep(Duration::from_millis(400));
    Ok(Release { version: version.into(), ..fake_release() })
}

pub fn job(_: &Zapret, job: Job, _: update::Cancel) -> JobDone {
    std::thread::sleep(Duration::from_millis(1500));
    let failed = |e: &str| JobDone { zapret: Updated { error: Some(e.into()), ..Default::default() }, ..Default::default() };
    match job {
        Job::App(_) => failed("В показе программа не обновляется."),
        Job::Zapret(_, on) => {
            let started = on.map(|(name, service)| {
                *ON.lock().unwrap() = Some((name.clone(), service));
                (name, Some(1))
            });
            JobDone { zapret: Updated { error: None, moved: vec!["моя старая".into()], started, ..Default::default() }, ..Default::default() }
        }
        Job::Restore(blind) => JobDone { no_sum: !blind, ..Default::default() },
        Job::Remove => {
            *ON.lock().unwrap() = None;
            JobDone::default()
        }
    }
}

pub fn prev_version() -> Option<String> {
    Some("3.2.5".into())
}

pub fn network() -> Option<(String, String)> {
    Some(("wifi:Demo".into(), "Wi-Fi «Demo»".into()))
}

pub fn rollback() -> Result<(), String> {
    Err("В показе программа не меняется.".into())
}

pub fn app_notes() -> Option<String> {
    Some("## Новое\n- **Показательный** пункт\n- Второй пункт\n---\nEnglish".into())
}

pub fn shortcuts() -> Result<(), String> {
    Ok(())
}

pub fn recycle(_: &Path) -> bool {
    true
}

/// Вместо скачивания кладёт пустышку: по ней программа узнаёт папку zapret.
pub fn install(dir: &Path, blind: bool) -> Result<bool, String> {
    std::thread::sleep(Duration::from_millis(1500));
    if !blind {
        return Ok(true);
    }
    let e = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(dir.join("bin")).map_err(e)?;
    std::fs::write(dir.join("service.bat"), "set \"LOCAL_VERSION=9.9.9\"\r\n").map_err(e)?;
    Ok(false)
}

pub fn protect(_: &Path) -> Result<(), String> {
    Ok(())
}

pub fn move_app(_: &Path) -> Result<Option<PathBuf>, String> {
    Err("в показе программа не переезжает".into())
}
