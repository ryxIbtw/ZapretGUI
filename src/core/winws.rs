//! Запуск и остановка обхода: процесс winws или служба Windows «zapret».
use super::lang::t;
use super::sys::{self, oem, reg_get, reg_set, wide};
use super::zapret::{Launch, Zapret};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Registry::{HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW};
use windows_sys::Win32::System::Services::*;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;

/// winws — zapret 1.x, winws2 — zapret 2.x.
const PROCESSES: [&str; 2] = ["winws.exe", "winws2.exe"];
const SERVICE: &str = "zapret";
const SERVICE_KEY: &str = r"SYSTEM\CurrentControlSet\Services\zapret";
/// Здесь service.bat и программа помнят, какая стратегия стоит службой.
const STRATEGY_VALUE: &str = "zapret-discord-youtube";
/// Служба ещё помечена на удаление.
const MARKED_FOR_DELETE: u32 = 1072;

/// При запуске пришлось включить метки времени TCP, и об этом ещё не сказали.
static TIMESTAMPS_ENABLED: AtomicBool = AtomicBool::new(false);

// ---------- состояние ----------

/// Номера всех работающих процессов обхода.
pub fn running() -> Vec<u32> {
    sys::processes(&PROCESSES)
}


pub fn service_installed() -> bool {
    let mut h: HKEY = null_mut();
    unsafe {
        let ok = RegOpenKeyExW(HKEY_LOCAL_MACHINE, wide(SERVICE_KEY).as_ptr(), 0, KEY_READ, &mut h) == ERROR_SUCCESS;
        if ok {
            RegCloseKey(h);
        }
        ok
    }
}

pub fn service_strategy() -> Option<String> {
    reg_get(HKEY_LOCAL_MACHINE, SERVICE_KEY, STRATEGY_VALUE)
}

// ---------- запуск ----------

/// Всё, что может не получиться ещё до остановки обхода: команда стратегии и файл winws.
pub fn ready(z: &Zapret, strategy: &str) -> Result<(PathBuf, Launch), String> {
    let launch = z.launch(strategy)?;
    let exe = z.bin.join(&launch.exe);
    if !exe.is_file() {
        let old = if launch.exe == "winws.exe" && z.is_v2() {
            t(
                ". Эта стратегия от старого zapret 1.x — выберите другую.",
                ". This strategy is from the old zapret 1.x — pick another one.",
            )
        } else {
            ""
        };
        return Err(format!("{}{}{old}", t("Не найден bin\\", "Not found: bin\\"), launch.exe));
    }
    Ok((exe, launch))
}

/// Как service.bat: метки времени TCP включаются, только если выключены.
fn enable_timestamps() {
    let before = tcp_timestamps();
    if before == Some(true) {
        return;
    }
    sys::run("netsh.exe", "interface tcp set global timestamps=enabled");
    if before == Some(false) && tcp_timestamps() == Some(true) {
        TIMESTAMPS_ENABLED.store(true, Ordering::Relaxed);
    }
}

/// Включались ли метки времени TCP с прошлого вопроса: это меняет Windows, и о таком пишут в журнал.
pub fn timestamps_enabled() -> bool {
    TIMESTAMPS_ENABLED.swap(false, Ordering::Relaxed)
}

/// Останавливает прежний обход и запускает стратегию процессом или службой. Ответ — номер процесса, у службы его нет.
pub fn start(z: &Zapret, strategy: &str, as_service: bool) -> Result<Option<u32>, String> {
    let (exe, launch) = ready(z, strategy)?; // прежний обход при ошибке продолжит работать
    stop();
    z.ensure_user_files().map_err(|e| e.to_string())?;
    enable_timestamps();
    if as_service { install_service(strategy, &exe, &launch).map(|()| None) } else { spawn(&exe, &launch.args).map(Some) }
}

fn command(exe: &Path, args: &str) -> Command {
    let mut c = Command::new(exe);
    c.raw_arg(args).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Some(dir) = exe.parent() {
        c.current_dir(dir);
    }
    c
}

fn run(exe: &Path, mut c: Command) -> Result<Child, String> {
    c.spawn().map_err(|e| match e.raw_os_error() {
        // ERROR_VIRUS_INFECTED и ERROR_VIRUS_DELETED
        Some(225 | 226) => format!("{}{e}", t(
            "Антивирус не дал запустить winws. Добавьте папку zapret в его исключения.\n",
            "An antivirus blocked winws. Add the zapret folder to its exclusions.\n",
        )),
        _ => format!("{}: {e}", exe.display()),
    })
}

/// Запускает процесс и убеждается, что он не закрылся сразу. Закрылся без причины — запускает ещё раз.
pub fn spawn(exe: &Path, args: &str) -> Result<u32, String> {
    for _ in 0..2 {
        let mut p = run(exe, command(exe, args))?;
        if sys::wait(&mut p, Duration::from_millis(1200)).is_none() {
            return Ok(p.id());
        }
        // пробный запуск читает вывод — чтобы узнать причину (обычный не читает: winws работает долго)
        trial(exe, args)?;
    }
    Err(t(
        "winws то запускается, то сразу закрывается. Включите обход ещё раз чуть позже; если не поможет — перезагрузите компьютер.",
        "winws sometimes starts and sometimes closes at once. Turn the bypass on again a bit later; if that doesn't help, restart the computer.",
    )
    .into())
}

/// Пробный запуск не дольше трёх секунд. Ошибка — понятная причина, Ok — в этот раз процесс запустился (и уже закрыт).
pub fn trial(exe: &Path, args: &str) -> Result<(), String> {
    let mut c = command(exe, args);
    c.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut p = run(exe, c)?;
    fn reader(mut r: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = r.read_to_end(&mut b);
            b
        })
    }
    let out = p.stdout.take().map(reader);
    let err = p.stderr.take().map(reader);
    let Some(code) = sys::wait(&mut p, Duration::from_secs(3)) else {
        let _ = p.kill();
        let _ = p.wait();
        return Ok(());
    };
    let text = |h: Option<std::thread::JoinHandle<Vec<u8>>>| oem(&h.and_then(|h| h.join().ok()).unwrap_or_default());
    Err(explain(code, format!("{}\n{}", text(out), text(err)).trim()))
}

/// Понятная причина по коду выхода и сообщениям winws.
pub fn explain(code: i32, output: &str) -> String {
    let o = output.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| o.contains(w));
    let why = if has(&["access is denied", "отказано в доступе"]) || code == 5 {
        t("Нет прав: программу нужно запускать от имени администратора.", "Access denied: the app must run as administrator.")
    } else if has(&["signature", "подпис"]) || code == 577 || code == 1275 {
        t(
            "Windows или антивирус не дал загрузить драйвер WinDivert. Добавьте папку zapret в исключения антивируса.",
            "Windows or an antivirus blocked the WinDivert driver. Add the zapret folder to the antivirus exclusions.",
        )
    } else if has(&["windivert"]) && (has(&["not found", "cannot find", "не найден"]) || code == 2) {
        t(
            "Не найден драйвер WinDivert в папке bin. Обновите zapret или проверьте, не удалил ли его антивирус.",
            "The WinDivert driver is missing from the bin folder. Update zapret or check whether an antivirus removed it.",
        )
    } else if has(&["already", "in use"]) || code == 32 {
        t(
            "Похоже, уже работает другая программа обхода или копия winws. Закройте её и попробуйте снова.",
            "Another bypass program or winws copy seems to be running. Close it and try again.",
        )
    } else if has(&["file"]) && has(&["not found", "cannot open", "can't open"]) {
        t(
            "Стратегия ссылается на файл, которого нет (список или fake-файл). Попробуйте другую стратегию или обновите zapret.",
            "The strategy refers to a missing file (list or fake file). Try another strategy or update zapret.",
        )
    } else if has(&["lua"]) {
        t(
            "Ошибка в lua-скрипте стратегии. Проверьте папку lua в zapret (не удалил ли её антивирус) или обновите zapret.",
            "A Lua script of the strategy failed. Check the lua folder in zapret (an antivirus may have removed it) or update zapret.",
        )
    } else if has(&["invalid", "unknown option", "unrecognized"]) {
        t(
            "В стратегии есть параметр, который эта версия winws не понимает. Обновите zapret или выберите другую стратегию.",
            "The strategy has an option this winws version doesn't understand. Update zapret or pick another strategy.",
        )
    } else {
        t("Попробуйте другую стратегию или диагностику.", "Try another strategy or run diagnostics.")
    };
    let head = format!("{}{code}). ", t("winws сразу завершился (код ", "winws exited immediately (code "));
    let last = output.lines().map(str::trim).rfind(|l| !l.is_empty());
    let last = last.map_or(String::new(), |l| format!("\n{}{l}", t("Сообщение winws: ", "winws says: ")));
    head + why + &last
}

/// Включены ли метки времени TCP (нужны стратегиям). None — узнать не удалось.
pub fn tcp_timestamps() -> Option<bool> {
    parse_timestamps(&sys::run_output("netsh.exe", "interface tcp show global")?)
}

/// Строка netsh про RFC 1323 одинаково называется на всех языках.
pub fn parse_timestamps(netsh: &str) -> Option<bool> {
    let line = netsh.lines().find(|l| l.contains("1323"))?;
    let v = line.rsplit(':').next().unwrap_or("").trim().to_lowercase();
    let starts = |words: &[&str]| words.iter().any(|w| v.starts_with(w));
    if starts(&["enabled", "включ"]) {
        Some(true)
    } else if starts(&["disabled", "allowed", "отключ", "выключ", "разреш"]) {
        Some(false)
    } else {
        None
    }
}

// ---------- остановка ----------

/// Убирает службу и закрывает все процессы обхода.
pub fn stop() {
    if service_installed() {
        remove_service(SERVICE);
    }
    for pid in running() {
        sys::kill(pid);
    }
}

/// Полная остановка: ещё и выгрузить драйвер WinDivert.
pub fn stop_with_driver() {
    stop();
    remove_driver();
}

pub fn remove_driver() {
    remove_service("WinDivert");
    remove_service("WinDivert14");
}

// ---------- служба ----------

/// Закрывает доступ к службе или диспетчеру служб сам.
struct Svc(SC_HANDLE);

impl Drop for Svc {
    fn drop(&mut self) {
        unsafe { CloseServiceHandle(self.0) };
    }
}

impl Svc {
    fn manager(access: u32) -> Option<Svc> {
        let h = unsafe { OpenSCManagerW(null(), null(), access) };
        (!h.is_null()).then_some(Svc(h))
    }

    fn open(name: &str) -> Option<Svc> {
        let m = Svc::manager(SC_MANAGER_CONNECT)?;
        let h = unsafe { OpenServiceW(m.0, wide(name).as_ptr(), SERVICE_ALL_ACCESS) };
        (!h.is_null()).then_some(Svc(h))
    }

    fn state(&self) -> u32 {
        let mut s: SERVICE_STATUS = unsafe { std::mem::zeroed() };
        unsafe { QueryServiceStatus(self.0, &mut s) };
        s.dwCurrentState
    }

    fn wait_state(&self, want: u32) {
        let start = Instant::now();
        while self.state() != want && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

pub fn remove_service(name: &str) {
    let Some(s) = Svc::open(name) else { return };
    if name == SERVICE {
        // выключают нарочно: даже если winws закроется не сам, Windows не должна его поднимать
        restart_after_crash(&s, false);
    }
    if s.state() != SERVICE_STOPPED {
        let mut st: SERVICE_STATUS = unsafe { std::mem::zeroed() };
        unsafe { ControlService(s.0, SERVICE_CONTROL_STOP, &mut st) };
        s.wait_state(SERVICE_STOPPED);
    }
    unsafe { DeleteService(s.0) };
}

/// Драйвер WinDivert загружен.
pub fn driver_loaded() -> bool {
    let Some(m) = Svc::manager(SC_MANAGER_CONNECT) else { return false };
    let h = unsafe { OpenServiceW(m.0, wide("WinDivert").as_ptr(), SERVICE_QUERY_STATUS) };
    !h.is_null() && Svc(h).state() != SERVICE_STOPPED
}

/// Служба Windows (без драйверов).
pub struct ServiceInfo {
    pub name: String,
    pub display: String,
    pub running: bool,
}

pub fn services() -> Vec<ServiceInfo> {
    let mut res = Vec::new();
    let Some(m) = Svc::manager(SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE) else { return res };
    let mut buf = vec![0u64; 32 * 1024]; // 256 КБ — больше Windows за один раз не отдаёт
    let (mut need, mut count, mut next) = (0, 0, 0);
    loop {
        let ok = unsafe {
            EnumServicesStatusExW(
                m.0, SC_ENUM_PROCESS_INFO, SERVICE_WIN32, SERVICE_STATE_ALL, buf.as_mut_ptr().cast(),
                buf.len() as u32 * 8, &mut need, &mut count, &mut next, null(),
            )
        };
        if ok == 0 && unsafe { GetLastError() } != ERROR_MORE_DATA {
            return res;
        }
        let all = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize) };
        res.extend(all.iter().map(|s| ServiceInfo {
            name: unsafe { sys::from_ptr(s.lpServiceName) },
            display: unsafe { sys::from_ptr(s.lpDisplayName) },
            running: s.ServiceStatusProcess.dwCurrentState == SERVICE_RUNNING,
        }));
        if ok != 0 || count == 0 {
            return res;
        }
    }
}

fn install_service(strategy: &str, exe: &Path, launch: &Launch) -> Result<(), String> {
    let no_access = t(
        "Нет доступа к диспетчеру служб (нужны права администратора)",
        "No access to the service manager (administrator rights required)",
    );
    let m = Svc::manager(SC_MANAGER_ALL_ACCESS).ok_or(no_access)?;
    // пути в аргументах полные, поэтому службе не важна рабочая папка (у служб это System32)
    let path = wide(&format!("\"{}\" {}", exe.display(), launch.args));
    let name = wide(SERVICE);
    let mut attempt = 0;
    let s = loop {
        let h = unsafe {
            CreateServiceW(
                m.0, name.as_ptr(), name.as_ptr(), SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL, path.as_ptr(), null(), null_mut(), null(), null(), null(),
            )
        };
        if !h.is_null() {
            break Svc(h);
        }
        let err = unsafe { GetLastError() };
        if err != MARKED_FOR_DELETE {
            return Err(format!("{}{err})", t("Не удалось создать службу (ошибка ", "Could not create the service (error ")));
        }
        attempt += 1;
        if attempt == 20 {
            return Err(t(
                "Старая служба ещё удаляется, попробуйте снова",
                "The old service is still being removed, try again",
            )
            .into());
        }
        std::thread::sleep(Duration::from_millis(300));
    };
    let mut text = wide("Zapret DPI bypass software");
    let info = SERVICE_DESCRIPTIONW { lpDescription: text.as_mut_ptr() };
    unsafe { ChangeServiceConfig2W(s.0, SERVICE_CONFIG_DESCRIPTION, (&raw const info).cast()) };
    let _ = reg_set(HKEY_LOCAL_MACHINE, SERVICE_KEY, STRATEGY_VALUE, strategy);

    service_up(|| run_service(&s), || trial(exe, &launch.args))?;
    // только после удачного запуска: иначе Windows поднимала бы её, пока программа выясняет, что не так
    restart_after_crash(&s, true);
    Ok(())
}

/// Упавшую службу Windows поднимет сама, даже если программа закрыта: через 5 секунд, потом через 30 и 60.
/// Четвёртое падение за сутки — уже не случайность, и она остаётся выключенной. Обычной остановки это не касается.
/// on = false — больше не поднимать.
fn restart_after_crash(s: &Svc, on: bool) {
    let after = |sec: u32| SC_ACTION { Type: SC_ACTION_RESTART, Delay: sec * 1000 };
    let mut steps = [after(5), after(30), after(60), SC_ACTION { Type: SC_ACTION_NONE, Delay: 0 }];
    let info = SERVICE_FAILURE_ACTIONSW {
        dwResetPeriod: 86400,
        lpRebootMsg: null_mut(),
        lpCommand: null_mut(),
        cActions: if on { steps.len() as u32 } else { 0 }, // ноль при живом указателе стирает прежние действия
        lpsaActions: steps.as_mut_ptr(),
    };
    unsafe { ChangeServiceConfig2W(s.0, SERVICE_CONFIG_FAILURE_ACTIONS, (&raw const info).cast()) };
    // после ошибки winws сам докладывает об остановке, и без этого флага Windows не сочла бы её падением.
    // При обычной остановке он отвечает кодом 0 — тогда флаг ничего не меняет
    let flag = SERVICE_FAILURE_ACTIONS_FLAG { fFailureActionsOnNonCrashFailures: i32::from(on) };
    unsafe { ChangeServiceConfig2W(s.0, SERVICE_CONFIG_FAILURE_ACTIONS_FLAG, (&raw const flag).cast()) };
}

/// Запускает службу и ждёт, чем это кончится. Ответ — её состояние.
fn run_service(s: &Svc) -> u32 {
    // Windows отказалась запускать — ждать нечего
    if unsafe { StartServiceW(s.0, 0, null()) } == 0 && unsafe { GetLastError() } != ERROR_SERVICE_ALREADY_RUNNING {
        return s.state();
    }
    let start = Instant::now();
    while s.state() == SERVICE_START_PENDING && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(800)); // winws может запуститься и сразу закрыться
    s.state()
}

/// Включает службу. Не запустилась — причину скажет trial: winws, запущенный обычной программой. Он работает — служба
/// запускается ещё раз.
pub fn service_up(mut run: impl FnMut() -> u32, trial: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let failed = |why: &str| Err(format!("{} {why}", t("Служба zapret не запустилась.", "The zapret service did not start.")));
    let mut state = run();
    if state == SERVICE_STOPPED {
        if let Err(why) = trial() {
            return failed(&why);
        }
        state = run();
    }
    match state {
        SERVICE_RUNNING => Ok(()),
        SERVICE_STOPPED => failed(t(
            "Без службы winws запускается, поэтому дело не в стратегии. Включите обход ещё раз; если не поможет — выключите «Обход с Windows».",
            "winws does start without the service, so the strategy is not to blame. Turn the bypass on again; if that doesn't help, turn “Bypass with Windows” off.",
        )),
        _ => failed(t("Попробуйте другую стратегию или диагностику.", "Try another strategy or run diagnostics.")),
    }
}
