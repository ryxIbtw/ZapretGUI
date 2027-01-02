//! Настоящие действия: что сейчас работает, включить, выключить, проверить сайты. Вызываются из фоновых потоков.
use zcore::lang::t;
use std::path::{Path, PathBuf};
use std::time::Duration;
use zcore::control::{self, Job, JobDone, OffProbe, PickCheck, Seen, Sites, Target, restore};
use zcore::direct::{self, Way};
use zcore::flow_test::{self, Event, Mode, Outcome};
use zcore::net::{self, Stop, probe};
use zcore::task::Task;
use zcore::update::{self, Release, Updated};
use zcore::zapret::Zapret;
use zcore::{diag, folder_acl, net_check, place, shell, sys, winws};

pub fn seen(programs: &[String]) -> Seen {
    let service = winws::service_installed();
    let running = |p: &&String| !sys::processes(&[&exe_name(p)]).is_empty();
    Seen {
        pids: winws::running(),
        service,
        service_strategy: if service { winws::service_strategy() } else { None },
        program: programs.iter().find(running).cloned(),
    }
}

/// В настройках имя бывает и без «.exe».
fn exe_name(p: &str) -> String {
    if p.to_ascii_lowercase().ends_with(".exe") { p.into() } else { format!("{p}.exe") }
}

pub fn start(z: &Zapret, strategy: &str, service: bool) -> Result<Option<u32>, String> {
    winws::start(z, strategy, service)
}

/// Пришлось ли при запуске включить метки времени TCP.
pub fn timestamps_enabled() -> bool {
    winws::timestamps_enabled()
}

pub fn stop() {
    winws::stop_with_driver();
}

pub fn check(own: &[String], node: impl FnOnce(&str) + Send + 'static) -> Sites {
    let way = direct::way();
    net_check::refresh_video_node(&way, node);
    if way.is_some() {
        let s = check_by(&way, own);
        if s.net || s.home {
            return Sites { past: true, ..s };
        }
        // напрямую не открылось совсем ничего: VPN никого не пускает мимо себя или интернета нет
    }
    let before = (diag::fake_ip(), diag::through_vpn());
    let s = check_by(&None, own);
    // VPN могли включить посреди проверки
    Sites { fake: before.0.or_else(diag::fake_ip), tun: before.1.or_else(diag::through_vpn), ..s }
}

fn check_by(way: &Way, own: &[String]) -> Sites {
    let (c, own) = std::thread::scope(|s| {
        let own = s.spawn(|| net_check::probe_all(own, Duration::from_secs(5), way));
        (net_check::run_checked(Duration::from_secs(5), way), own.join().unwrap_or_default())
    });
    // не открылось ничего — может, пропал весь интернет, а не обход
    let (net, home) = if c.ms.iter().any(Option::is_some) { (true, false) } else { internet(way) };
    Sites { ms: c.ms, fails: c.fails, net, home, own, ..Default::default() }
}

/// Открывается ли хоть что-то, не связанное с блокировками: зарубежный сайт, а если нет — российский.
fn internet(way: &Way) -> (bool, bool) {
    const SITES: [&str; 4] = ["http://www.msftconnecttest.com/connecttest.txt", "https://www.google.com/generate_204", "https://github.com", "https://ya.ru"];
    let ok = std::thread::scope(|s| {
        let all = SITES.map(|u| s.spawn(move || probe(u, Duration::from_secs(4), way).is_some()));
        all.map(|t| t.join().unwrap_or_default())
    });
    let net = ok[..3].contains(&true);
    (net, !net && ok[3])
}

/// Дорога мимо VPN, если она на самом деле есть.
fn past_vpn() -> Way {
    direct::way().filter(|d| d.works())
}

pub fn running_programs() -> Vec<(String, String)> {
    zcore::sys::window_programs()
}

pub fn first_problem(z: &Zapret, app: &std::path::Path, accepted_vpn: &str) -> Option<(String, String)> {
    let bad = diag::run(z, app, accepted_vpn).into_iter().find(|i| i.level == diag::Level::Bad)?;
    Some((bad.title, bad.detail))
}

pub fn pick_check() -> PickCheck {
    PickCheck { curl: flow_test::curl_available(), tun: diag::tunnel_vpn(), fake: diag::fake_ip(), past: past_vpn().is_some() }
}

pub fn pick(z: &Zapret, list: &[String], mode: Mode, flowseal: bool, past: bool, cancelled: flow_test::Cancel, on: &mut dyn FnMut(Event)) -> Outcome {
    flow_test::restore_leftover_ipset(z); // прошлый подбор DPI могли прервать
    if flowseal {
        return flow_test::pick_flowseal(z, list, mode, cancelled, on);
    }
    let way = if past { direct::way() } else { None };
    flow_test::pick(z, list, mode, &way, cancelled, on)
}

pub fn diagnose(z: &Zapret, app: &std::path::Path, accepted_vpn: &str) -> Vec<diag::Item> {
    diag::run(z, app, accepted_vpn)
}

pub fn fix(f: &diag::Fix, z: &Zapret) -> Result<(), String> {
    f.apply(z, std::env::current_exe().ok().as_deref())
}

pub fn check_hosts() -> Result<diag::HostsDiff, String> {
    diag::check_hosts()
}

/// Открывает файл в Блокноте: менять его или нет, решает человек.
pub fn open_hosts() -> bool {
    std::process::Command::new(sys::system_dir().join("notepad.exe")).arg(diag::hosts_file()).spawn().is_ok()
}

pub fn speed() -> Option<f64> {
    net_check::youtube_speed(&past_vpn())
}

pub fn clear_discord() -> usize {
    let appdata = std::env::var_os("APPDATA").map(std::path::PathBuf::from);
    appdata.map_or(0, |dir| diag::clear_discord_cache(&dir, diag::close_program))
}

/// Не открылся — ещё и где остановился. Третий ответ — какой VPN работает, четвёртый — прошла ли проверка мимо него.
pub fn probe_site(url: &str) -> (Option<u32>, Option<Stop>, Option<String>, bool) {
    let probe = |way: &Way| net::probe_site(url, Duration::from_secs(8), Duration::from_secs(4), way);
    let way = direct::way();
    if let Some(d) = &way {
        let (ms, stop) = probe(&way);
        if ms.is_some() || d.works() {
            return (ms, stop, None, true);
        }
    }
    std::thread::scope(|s| {
        let tun = s.spawn(diag::tunnel_vpn);
        let (ms, stop) = probe(&None);
        (ms, stop, tun.join().ok().flatten(), false)
    })
}

/// Проверяет сайт (None — интернет вообще) с ненадолго выключенным обходом.
pub fn probe_off(z: &Zapret, url: Option<&str>, strategy: &str, service: bool) -> (OffProbe, Result<Option<u32>, String>) {
    // стратегия не читается или нет winws — обход лучше не выключать вовсе
    if let Err(e) = winws::ready(z, strategy) {
        return (OffProbe::default(), Err(e));
    }
    let way = past_vpn();
    let vpn = if way.is_some() { None } else { diag::tunnel_vpn() };
    let probe = || match url {
        Some(url) => net::probe_any(url, Duration::from_secs(6), &way).ok(),
        None => (internet(&way) != (false, false)).then_some(0),
    };
    let (r, started) = control::probe_off(stop, || start(z, strategy, service), probe, Duration::from_secs(3));
    (OffProbe { vpn, ..r }, started)
}

/// Свежий список IP-адресов от Flowseal — тот же адрес, что в service.bat.
pub fn fetch_ipset() -> Result<String, String> {
    const URL: &str = "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/refs/heads/main/.service/ipset-service.txt";
    zcore::net::download(URL, "ZapretGUI", "", Duration::from_secs(20), 20_000_000)
}

pub fn set_task(task: &Task, on: bool) -> Result<(), String> {
    task.set(on, &std::env::current_exe().map_err(|e| e.to_string())?)
}

pub fn task_exists(task: &Task) -> bool {
    task.exists()
}

// ---------- обновления и обслуживание ----------

fn exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| e.to_string())
}

pub fn check_updates() -> (Option<String>, Option<Release>) {
    (update::zapret_version().ok(), update::app_release().ok())
}

pub fn find_release(target: Target) -> Result<Release, String> {
    match target {
        Target::App => update::app_release(),
        Target::Zapret => update::zapret_release(),
    }
}

pub fn job(z: &Zapret, job: Job, cancelled: update::Cancel) -> JobDone {
    let failed = |error| JobDone { zapret: Updated { error, ..Default::default() }, ..Default::default() };
    match job {
        // без контрольной суммы сюда доходит только то, с чем согласился человек
        Job::App(r) => failed(exe().and_then(|exe| update::install_app(&exe, &update::download(&r, true, cancelled)?)).err()),
        Job::Zapret(r, on) => match update::prepare(&z.root, &r, true, cancelled) {
            Ok(p) => JobDone { zapret: update::run(z, p, on, stop, |name, service| start(z, name, service)), ..Default::default() },
            Err(e) => failed(Some(e)),
        },
        Job::Restore(blind) => restore(&z.root, blind, cancelled),
        Job::Remove => {
            stop();
            let pick = Task::Pick { day: String::new(), time: String::new() };
            let tasks: Vec<String> = [Task::Logon, pick].iter().filter_map(|t| set_task(t, false).err()).collect();
            let service = winws::service_installed().then(|| t("Служба zapret не удалилась", "The zapret service was not removed").to_string());
            if let Some(e) = service.or(tasks.into_iter().next()) {
                return failed(Some(e));
            }
            // оставшийся ярлык не мешает: о нём программа скажет, а остальное удалит
            JobDone { left: exe().map(|e| shell::remove_shortcuts(&e)).unwrap_or_default(), ..Default::default() }
        }
    }
}

pub fn prev_version() -> Option<String> {
    update::prev_version(&exe().ok()?)
}

/// В какой сети компьютер: ключ и название.
pub fn network() -> Option<(String, String)> {
    zcore::net_id::detect()
}

pub fn find_past(version: &str) -> Result<Release, String> {
    update::zapret_at(version)
}

pub fn rollback() -> Result<(), String> {
    update::rollback(&exe()?)
}

pub fn app_notes() -> Option<String> {
    update::app_notes(env!("CARGO_PKG_VERSION"))
}

pub fn shortcuts() -> Result<(), String> {
    shell::shortcuts(&exe()?)
}

pub fn recycle(dir: &Path) -> bool {
    shell::recycle(dir)
}

/// Первый запуск: скачать zapret в новую папку. true — нужна контрольная сумма, а её нет.
pub fn install(dir: &Path, blind: bool) -> Result<bool, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    folder_acl::harden(dir, None)?; // сначала закрыть папку от посторонних, потом класть файлы
    let r = restore(dir, blind, &|| false);
    r.zapret.error.map_or(Ok(r.no_sum), Err)
}

pub fn protect(dir: &Path) -> Result<(), String> {
    folder_acl::harden(dir, None)
}

/// Копирует программу в папку zapret; None — она уже там.
pub fn move_app(dir: &Path) -> Result<Option<PathBuf>, String> {
    place::copy_app(&exe()?, dir)
}
