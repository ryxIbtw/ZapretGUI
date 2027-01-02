//! Проверка стратегий так же, как «Run Tests» в service.bat (utils\test zapret.ps1 от Flowseal):
//!  • обычный режим — сайты из utils\targets.txt, для каждого curl HTTP/1.1, TLS 1.2, TLS 1.3 (таймаут 4 с) и пинг;
//!  • режим DPI — серверы из списка hyperion-cs/dpi-checkers, POST 64 КБ, признак обрыва на 16–20 КБ.
//!    На это время IPSet переключается в «все IP» (те же файлы, что у скрипта Flowseal).
use super::direct::Way;
use super::net::{self, APP};
use super::net_check::{host_of, speed_sample};
use super::pick::PickResult;
use super::zapret::{Ipset, Zapret};
use super::{dt, folder_acl, lang::t, read_text, sys, winws};
use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::fs;
use std::io::Read;
use std::net::{IpAddr, ToSocketAddrs};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows_sys::Win32::System::Threading::{CREATE_NEW_CONSOLE, CREATE_NO_WINDOW};

const STD_TIMEOUT: u64 = 4;
const DPI_TIMEOUT: u64 = 5;
const DPI_BYTES: usize = 65536;
const DPI_SUITE: &str = "https://hyperion-cs.github.io/dpi-checkers/ru/tcp-16-20/suite.v2.json";
const TESTS: [(&str, &str); 3] =
    [("HTTP", "--http1.1"), ("TLS1.2", "--tlsv1.2 --tls-max 1.2"), ("TLS1.3", "--tlsv1.3 --tls-max 1.3")];

pub type Cancel<'a> = &'a (dyn Fn() -> bool + Sync);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Standard,
    Dpi,
}

impl Mode {
    /// Так режим записан в истории подборов.
    pub fn name(self) -> &'static str {
        if self == Mode::Dpi { "dpi" } else { "std" }
    }
    fn title(self) -> &'static str {
        if self == Mode::Dpi { "DPI" } else { t("обычный", "standard") }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub name: String,
    pub url: Option<String>,
    pub ping: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DpiTarget {
    pub id: String,
    pub provider: String,
    pub country: String,
    pub host: String,
}

// ---------- список сайтов ----------

/// Те же сайты, что у Flowseal, если файла targets.txt нет.
const DEFAULT_TARGETS: [(&str, &str); 17] = [
    ("Discord Main", "https://discord.com"),
    ("Discord Gateway", "https://gateway.discord.gg"),
    ("Discord CDN", "https://cdn.discordapp.com"),
    ("Discord Updates", "https://updates.discord.com"),
    ("YouTube Web", "https://www.youtube.com"),
    ("YouTube Short", "https://youtu.be"),
    ("YouTube Image", "https://i.ytimg.com"),
    ("YouTube Video Redirect", "https://redirector.googlevideo.com"),
    ("Google Main", "https://www.google.com"),
    ("Google Gstatic", "https://www.gstatic.com"),
    ("Cloudflare Web", "https://www.cloudflare.com"),
    ("Cloudflare CDN", "https://cdnjs.cloudflare.com"),
    ("Cloudflare DNS 1.1.1.1", "PING:1.1.1.1"),
    ("Cloudflare DNS 1.0.0.1", "PING:1.0.0.1"),
    ("Google DNS 8.8.8.8", "PING:8.8.8.8"),
    ("Google DNS 8.8.4.4", "PING:8.8.4.4"),
    ("Quad9 DNS 9.9.9.9", "PING:9.9.9.9"),
];

/// Строки файла вида  КЛЮЧ = "https://…"  или  КЛЮЧ = "PING:1.2.3.4". Повторный ключ заменяет прежний.
pub fn parse_targets(text: &str) -> Vec<Target> {
    let mut res: Vec<Target> = Vec::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim();
        let Some(value) = value.trim().strip_prefix('"').and_then(|v| v.strip_suffix('"')).filter(|v| !v.is_empty()) else { continue };
        if key.is_empty() || !key.chars().all(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        res.retain(|t| t.name != key);
        res.push(target(key, value));
    }
    res
}

fn target(name: &str, value: &str) -> Target {
    match value.split_at_checked(5) {
        Some((p, ip)) if p.eq_ignore_ascii_case("ping:") => Target { name: name.into(), url: None, ping: ip.trim_start().into() },
        _ => Target { name: name.into(), url: Some(value.into()), ping: host_of(value).into() },
    }
}

/// Сайты из utils\targets.txt; None — файла нет или он пуст.
pub fn targets_from_file(z: &Zapret) -> Option<Vec<Target>> {
    let v = parse_targets(&read_text(&z.utils.join("targets.txt")).ok()?);
    (!v.is_empty()).then_some(v)
}

pub fn load_targets(z: &Zapret) -> Vec<Target> {
    targets_from_file(z).unwrap_or_else(|| DEFAULT_TARGETS.map(|(n, v)| target(n, v)).to_vec())
}

/// Записывает targets.txt; прежний файл остаётся рядом как .bak.
pub fn save_targets(path: &std::path::Path, list: &[(String, String)]) -> std::io::Result<()> {
    let mut s = String::from("# Сайты для проверки стратегий (utils\\test zapret.ps1 и ZapretGUI). Формат: ИМЯ = \"https://...\" или ИМЯ = \"PING:1.2.3.4\"\r\n");
    for (name, value) in list {
        // в имени — только буквы, цифры и «_», иначе строку не прочтёт ни программа, ни тест Flowseal
        let name: String = name.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect();
        s += &format!("{name} = \"{value}\"\r\n");
    }
    if path.is_file() {
        std::fs::copy(path, path.with_extension("txt.bak"))?;
    }
    std::fs::write(path, s)
}

/// Список серверов для режима DPI. Пустой — скачать не удалось.
fn load_dpi_suite() -> Vec<DpiTarget> {
    let text = net::download(DPI_SUITE, APP, "", Duration::from_secs(DPI_TIMEOUT), 4 << 20);
    parse_dpi_suite(&text.unwrap_or_default())
}

pub fn parse_dpi_suite(json: &str) -> Vec<DpiTarget> {
    fn walk(v: &serde_json::Value, out: &mut Vec<DpiTarget>) {
        if let Some(a) = v.as_array() {
            a.iter().for_each(|v| walk(v, out));
        }
        let Some(o) = v.as_object() else { return };
        let get = |k: &str| o.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty()).map(str::to_string);
        match get("host") {
            Some(host) => out.push(DpiTarget {
                id: get("id").unwrap_or_else(|| host.clone()),
                provider: get("provider").unwrap_or_default(),
                country: get("country").unwrap_or_default(),
                host,
            }),
            None => o.values().for_each(|v| walk(v, out)),
        }
    }
    let mut out = Vec::new();
    walk(&serde_json::from_str(json).unwrap_or_default(), &mut out);
    out
}

// ---------- curl и пинг ----------

fn curl_path() -> PathBuf {
    sys::system_dir().join("curl.exe")
}

/// На старых Windows 10 curl.exe нет: тогда одна проверка HTTPS средствами программы.
pub fn curl_available() -> bool {
    curl_path().is_file()
}

#[derive(Debug, Default)]
pub struct CurlResult {
    pub code: i32,
    pub out: String,
    pub err: String,
}

/// Проверка сайта: если есть дорога мимо VPN — с адреса сетевой карты и по адресам сайта, которые узнали через неё.
fn curl_site(way: &Way, url: &str, args: &str, timeout: u64) -> CurlResult {
    let Some(d) = way else { return run_curl(args, timeout) };
    let host = host_of(url);
    let port = url.split_once(host).and_then(|(_, tail)| tail.strip_prefix(':')).map(|p| p.split('/').next().unwrap_or(p));
    let port = port.unwrap_or(if url.starts_with("http:") { "80" } else { "443" });
    let ips = d.lookup(host).unwrap_or_default();
    if ips.is_empty() {
        return CurlResult { code: 6, out: String::new(), err: "Could not resolve host".into() };
    }
    let ips: Vec<String> = ips.iter().take(3).map(ToString::to_string).collect();
    run_curl(&format!("--interface {} --resolve \"{host}:{port}:{}\" {args}", d.ip(), ips.join(",")), timeout)
}

fn run_curl(args: &str, timeout: u64) -> CurlResult {
    // мимо системного прокси, как в тесте Flowseal: проверяется именно zapret
    let p = Command::new(curl_path())
        .raw_arg(format!("--noproxy \"*\" {args}"))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut p = match p {
        Ok(p) => p,
        Err(e) => return CurlResult { code: -1, out: String::new(), err: e.to_string() },
    };
    fn reader(r: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = r.map(|mut r| r.read_to_end(&mut b));
            String::from_utf8_lossy(&b).trim().into()
        })
    }
    let (out, err) = (reader(p.stdout.take()), reader(p.stderr.take()));
    let Some(code) = sys::wait(&mut p, Duration::from_secs(timeout * 3 + 5)) else {
        let _ = p.kill();
        let _ = p.wait();
        return CurlResult { code: -1, ..Default::default() };
    };
    CurlResult { code, out: out.join().unwrap_or_default(), err: err.join().unwrap_or_default() }
}

fn contains_any(text: &str, words: &[&str]) -> bool {
    let low = text.to_lowercase();
    words.iter().any(|w| low.contains(w))
}

const SSL: [&str; 5] = ["could not resolve host", "certificate", "self-signed", "self signed", "selfsigned"];
const UNSUPPORTED: [&str; 8] = [
    "does not support", "not supported", "unsupported protocol", "unrecognized option", "unknown option",
    "unsupported option", "unsupported feature", "schannel",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Ok,
    Error,
    Ssl,
    Unsupported,
    /// Не проверялось: стратегия уже показала, что не работает.
    Skipped,
}

/// Итог одной проверки обычного режима — по тем же правилам, что у Flowseal.
pub fn judge(r: &CurlResult) -> Verdict {
    if contains_any(&r.err, &SSL) {
        Verdict::Ssl
    } else if r.code == 35 || contains_any(&r.err, &UNSUPPORTED) {
        Verdict::Unsupported
    } else if r.code == 0 {
        Verdict::Ok
    } else {
        Verdict::Error
    }
}

/// Ответ на пинг в мс; None — не ответил за секунду.
pub fn ping(host: &str, way: &Way) -> Option<u32> {
    let ip = match way {
        Some(d) => *d.lookup(host).ok()?.first()?,
        None => (host, 0).to_socket_addrs().ok()?.find_map(|a| if let IpAddr::V4(ip) = a.ip() { Some(ip) } else { None })?,
    };
    unsafe {
        let h = IcmpCreateFile();
        if h == INVALID_HANDLE_VALUE {
            return None;
        }
        let data = [b'a'; 32];
        let mut reply = [0u64; 32];
        let (none, to, data, answer) = (std::ptr::null(), u32::from_ne_bytes(ip.octets()), data.as_ptr().cast(), reply.as_mut_ptr().cast());
        let n = match way {
            Some(d) => IcmpSendEcho2Ex(h, std::ptr::null_mut(), None, none, u32::from_ne_bytes(d.ip().octets()), to, data, 32, none.cast(), answer, 256, 1000),
            None => IcmpSendEcho(h, to, data, 32, none.cast(), answer, 256, 1000),
        };
        IcmpCloseHandle(h);
        let r = &*reply.as_ptr().cast::<ICMP_ECHO_REPLY>();
        (n > 0 && r.Status == IP_SUCCESS).then_some(r.RoundTripTime)
    }
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(8, |n| (n.get() * 2).clamp(8, 16))
}

// ---------- обычный режим ----------

pub fn run_standard(name: &str, targets: &[Target], way: &Way, cancelled: Cancel) -> PickResult {
    let curl = curl_available();
    let test = |url: &str, (label, args): (&'static str, &str)| {
        let args = format!(
            "-I -s -m {STD_TIMEOUT} --connect-timeout 2 -o NUL -w %{{http_code}} --show-error {args} \"{}\"",
            url.replace('"', "%22")
        );
        let mut r = curl_site(way, url, &args, STD_TIMEOUT);
        // YouTube WS (zapret 2) нарочно сбрасывает первое соединение с серверами видео, браузер просто повторяет запрос.
        // Так же и здесь: иначе то одна, то другая стратегия случайно теряет балл на googlevideo.com.
        if r.code != 0 && !cancelled() && host_of(url).to_lowercase().ends_with("googlevideo.com") {
            r = curl_site(way, url, &args, STD_TIMEOUT);
        }
        (label, judge(&r))
    };
    // сначала каждый сайт по одному разу: стратегию, с которой не открылось ничего нужного, дальше не мучаем
    let mut all = sys::parallel(targets, threads(), |t| {
        let first = match &t.url {
            Some(url) if curl && !cancelled() => vec![test(url, TESTS[0])],
            Some(url) if !cancelled() => {
                let ok = net::probe(url, Duration::from_secs(STD_TIMEOUT), way).is_some();
                vec![("HTTPS", if ok { Verdict::Ok } else { Verdict::Error })]
            }
            _ => Vec::new(),
        };
        (first, if cancelled() || t.ping.is_empty() { None } else { ping(&t.ping, way) })
    });
    let skip = curl && hopeless(targets, &all.iter().map(|(v, _)| v.first().map(|v| v.1)).collect::<Vec<_>>());
    if curl {
        let rest = sys::parallel(targets, threads(), |t| {
            let Some(url) = &t.url else { return Vec::new() };
            let left = TESTS[1..].iter().take_while(|_| !cancelled());
            left.map(|x| if skip { (x.0, Verdict::Skipped) } else { test(url, *x) }).collect()
        });
        all.iter_mut().zip(rest).for_each(|((v, _), rest)| v.extend(rest));
    }
    let mut r = PickResult { name: name.into(), mode: Mode::Standard.name().into(), ..Default::default() };
    for (t, (tests, ping)) in targets.iter().zip(&all) {
        let mut line = format!("  {} : ", t.name);
        for (label, v) in tests {
            let word = match v {
                Verdict::Ok => "OK   ",
                Verdict::Error => "ERROR",
                Verdict::Ssl => "SSL  ",
                Verdict::Unsupported => "UNSUP",
                Verdict::Skipped => "SKIP ",
            };
            *match v {
                Verdict::Ok => &mut r.ok,
                Verdict::Unsupported => &mut r.unsup,
                _ => &mut r.err,
            } += 1;
            let _ = write!(line, "{label}:{word} ");
        }
        if t.url.is_some() {
            r.total += if curl { TESTS.len() as i32 } else { 1 };
        }
        *if ping.is_some() { &mut r.ping_ok } else { &mut r.ping_fail } += 1;
        line += &ping.map_or("| Ping: Timeout".into(), |ms| format!("| Ping: {ms} ms"));
        r.details.push(line);
    }
    count_services(std::slice::from_mut(&mut r), targets);
    r
}

/// Ни YouTube, ни Discord не открылись с первого раза: такую стратегию всё равно не выберут, и ждать ещё восемь секунд незачем.
/// first — чем кончилась первая проверка каждого сайта.
pub fn hopeless(targets: &[Target], first: &[Option<Verdict>]) -> bool {
    let mut needed = targets.iter().zip(first).filter(|(t, _)| t.url.as_ref().is_some_and(|u| service(u).is_some())).peekable();
    needed.peek().is_some() && needed.all(|(_, v)| matches!(v, Some(Verdict::Error)))
}

/// Чей это адрес: YouTube (0), Discord (1) или другой.
fn service(url: &str) -> Option<usize> {
    let host = host_of(url).to_lowercase();
    let is = |all: &[&str]| all.iter().any(|d| host.strip_suffix(d).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')));
    [&YOUTUBE, &DISCORD].iter().position(|all| is(*all))
}

const YOUTUBE: [&str; 5] = ["youtube.com", "youtu.be", "ytimg.com", "googlevideo.com", "ggpht.com"];
const DISCORD: [&str; 5] = ["discord.com", "discord.gg", "discordapp.com", "discordapp.net", "discord.media"];

/// Считает проверки YouTube и Discord отдельно — по строкам сайтов, своим или из отчёта Flowseal.
/// targets — список, по которому шла проверка: имя сайта в нём человек мог выбрать любое, поэтому смотрим на адрес.
pub fn count_services(results: &mut [PickResult], targets: &[Target]) {
    for r in results.iter_mut().filter(|r| r.mode == Mode::Standard.name()) {
        (r.yt_ok, r.yt_max, r.dc_ok, r.dc_max) = (0, 0, 0, 0);
        for line in &r.details {
            let Some((name, rest)) = line.split_once(':') else { continue };
            let Some(url) = targets.iter().find(|t| t.name == name.trim()).and_then(|t| t.url.as_ref()) else { continue };
            let (ok, max) = match service(url) {
                Some(0) => (&mut r.yt_ok, &mut r.yt_max),
                Some(_) => (&mut r.dc_ok, &mut r.dc_max),
                None => continue,
            };
            // «HTTP:OK TLS1.2:ERROR TLS1.3:OK | Ping: 24 ms»
            for (_, word) in rest.split('|').next().unwrap_or_default().split_whitespace().filter_map(|w| w.rsplit_once(':')) {
                *max += 1;
                *ok += i32::from(word == "OK");
            }
        }
    }
}

// ---------- режим DPI (обрыв на 16–20 КБ) ----------

/// Случайные 64 КБ, которые отправляются серверам.
fn make_payload() -> std::io::Result<PathBuf> {
    use std::hash::{BuildHasher, RandomState};
    let seed = RandomState::new();
    let data: Vec<u8> = (0..DPI_BYTES / 8).flat_map(|i| seed.hash_one(i).to_ne_bytes()).collect();
    let f = std::env::temp_dir().join(format!("zapretgui-dpi-{}.bin", sys::random_name()));
    fs::write(&f, data)?;
    Ok(f)
}

/// Одна проверка режима DPI: статус и строка для отчёта.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DpiStatus {
    Ok,
    Fail,
    Unsupported,
    Blocked,
}

/// out — ответ curl на  -w "%{http_code} %{size_upload} %{size_download} %{time_total}".
pub fn judge_dpi(r: &CurlResult) -> (DpiStatus, String) {
    let p: Vec<&str> = r.out.split_whitespace().collect();
    let numbers = match p[..] {
        [code, up, down, time] if code.len() == 3 && code.bytes().all(|b| b.is_ascii_digit()) => {
            up.parse::<u64>().ok().zip(down.parse::<u64>().ok()).zip(time.parse::<f64>().ok()).map(|((u, d), t)| (code, u, d, t))
        }
        _ => None,
    };
    let text = format!("{} {}", r.out, r.err);
    let (code, up, down, time) = numbers.unwrap_or_else(|| {
        let ssl = r.code == 35 || contains_any(&text, &UNSUPPORTED) || contains_any(&text, &["ssl"]);
        (if ssl { "UNSUP" } else if text.trim().is_empty() { "NA" } else { "ERR" }, 0, 0, -1.0)
    });
    // отправили данные, а в ответ тишина до самого конца — обрыв на 16–20 КБ
    let (status, word) = if up > 0 && down == 0 && time >= DPI_TIMEOUT as f64 && r.code != 0 {
        (DpiStatus::Blocked, "LIKELY_BLOCKED")
    } else if code == "UNSUP" {
        (DpiStatus::Unsupported, "UNSUPPORTED")
    } else if r.code != 0 || code == "ERR" || code == "NA" {
        (DpiStatus::Fail, "FAIL")
    } else {
        (DpiStatus::Ok, "OK")
    };
    let kb = |b: u64| (b as f64 / 102.4).round_ties_even() / 10.0;
    (status, format!("code={code}  up={} KB  down={} KB  time={time}s  status={word}", kb(up), kb(down)))
}

fn run_dpi(name: &str, targets: &[DpiTarget], payload: &Path, way: &Way, cancelled: Cancel) -> PickResult {
    let all = sys::parallel(targets, threads(), |t| {
        let mut v = Vec::new();
        for (label, args) in TESTS {
            if cancelled() {
                break;
            }
            let args = format!(
                "--range 0-{} -m {DPI_TIMEOUT} --connect-timeout 3 -w \"%{{http_code}} %{{size_upload}} %{{size_download}} %{{time_total}}\" \
                 -o NUL -X POST --data-binary \"@{}\" -s {args} \"https://{}\"",
                DPI_BYTES - 1,
                payload.display(),
                t.host.replace('"', "")
            );
            v.push((label, judge_dpi(&curl_site(way, &format!("https://{}", t.host), &args, DPI_TIMEOUT))));
        }
        v
    });
    let mut r = PickResult { name: name.into(), mode: Mode::Dpi.name().into(), ..Default::default() };
    for (t, tests) in targets.iter().zip(&all) {
        let country = if t.country.is_empty() { String::new() } else { format!("[{}] ", t.country) };
        r.details.push(format!("  Target: {country}{} ({})", t.id, t.provider));
        for (label, (status, line)) in tests {
            r.total += 1;
            *match status {
                DpiStatus::Ok => &mut r.ok,
                DpiStatus::Fail => &mut r.err,
                DpiStatus::Unsupported => &mut r.unsup,
                DpiStatus::Blocked => &mut r.blocked,
            } += 1;
            r.details.push(format!("    {label}: {line}"));
        }
    }
    r
}

// ---------- IPSet на время режима DPI (те же файлы, что у скрипта Flowseal) ----------

fn ipset_file(z: &Zapret) -> PathBuf {
    z.lists.join("ipset-all.txt")
}
fn ipset_backup(z: &Zapret) -> PathBuf {
    z.lists.join("ipset-all.test-backup.txt")
}
fn ipset_flag(z: &Zapret) -> PathBuf {
    z.root.join("ipset_switched.flag")
}

/// IPSet сейчас переключён тестом (своим или Flowseal) в «все IP» и ещё не возвращён.
pub fn ipset_switched(z: &Zapret) -> bool {
    ipset_flag(z).is_file()
}

/// Прошлый тест прервался посреди режима DPI — вернуть IPSet (так делает и скрипт Flowseal при запуске).
pub fn restore_leftover_ipset(z: &Zapret) {
    if ipset_switched(z) {
        restore_ipset(z);
    }
}

/// true — IPSet переключён в «все IP», потом его надо вернуть.
pub fn switch_ipset_to_any(z: &Zapret) -> std::io::Result<bool> {
    if z.ipset_mode() == Ipset::Any {
        return Ok(false);
    }
    fs::copy(ipset_file(z), ipset_backup(z))?;
    fs::write(ipset_flag(z), "")?;
    fs::write(ipset_file(z), "")?;
    Ok(true)
}

pub fn restore_ipset(z: &Zapret) {
    let back = ipset_backup(z);
    if back.is_file() && fs::copy(&back, ipset_file(z)).and_then(|_| fs::remove_file(&back)).is_err() {
        return; // флаг остаётся: в следующий раз программа попробует ещё
    }
    let _ = fs::remove_file(ipset_flag(z));
}

// ---------- подбор ----------

/// Что происходит во время подбора — для окна и журнала.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    LoadingServers,
    /// Проверяется стратегия с этим номером (с нуля).
    Testing(usize, String),
    /// Что вышло у проверенной.
    Tested(PickResult),
    NotStarted(String, String),
    /// Тест Flowseal запустил столько стратегий.
    FlowsealStarted(usize),
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub results: Vec<PickResult>,
    pub error: Option<String>,
    /// Отчёт теста Flowseal.
    pub report: Option<PathBuf>,
    /// Проверки шли мимо VPN.
    pub past: bool,
}

/// Чем включать и выключать обход; в тестах — поддельные.
pub struct Bypass<'a> {
    pub start: &'a mut dyn FnMut(&str) -> Result<(), String>,
    pub stop: &'a mut dyn FnMut(),
    /// Пауза перед второй попыткой запуска.
    pub retry: Duration,
}

/// Встроенный подбор: включает стратегии по очереди и проверяет каждую. После него обход выключен: выбор за человеком.
pub fn pick(z: &Zapret, list: &[String], mode: Mode, way: &Way, cancelled: Cancel, on: &mut dyn FnMut(Event)) -> Outcome {
    let mut start = |s: &str| winws::start(z, s, false).map(drop);
    let mut stop = winws::stop;
    let bypass = Bypass { start: &mut start, stop: &mut stop, retry: Duration::from_secs(2) };
    if mode == Mode::Standard {
        let targets = load_targets(z);
        let out = pick_with(list, mode, bypass, cancelled, on, |name| {
            let mut r = run_standard(name, &targets, way, cancelled);
            // скорость решает только среди равных по проверкам и только если разница заметная (pick::rank)
            if r.works() && !cancelled() {
                r.speed_kbps = speed_sample(way, cancelled);
            }
            r
        });
        return Outcome { past: way.is_some(), ..out };
    }
    on(Event::LoadingServers);
    let targets = load_dpi_suite();
    let fail = |e: String| Outcome { error: Some(e), ..Default::default() };
    if targets.is_empty() {
        return fail(t("Не удалось скачать список серверов для проверки DPI", "Could not download the server list for the DPI check").into());
    }
    let payload = match make_payload() {
        Ok(p) => p,
        Err(e) => return fail(e.to_string()),
    };
    let switched = switch_ipset_to_any(z);
    let out = match &switched {
        Ok(_) => pick_with(list, mode, bypass, cancelled, on, |name| run_dpi(name, &targets, &payload, way, cancelled)),
        Err(e) => fail(e.to_string()),
    };
    if !matches!(switched, Ok(false)) {
        restore_leftover_ipset(z);
    }
    let _ = fs::remove_file(payload);
    Outcome { past: way.is_some(), ..out }
}

pub fn pick_with(
    list: &[String], mode: Mode, bypass: Bypass, cancelled: Cancel, on: &mut dyn FnMut(Event), mut test: impl FnMut(&str) -> PickResult,
) -> Outcome {
    let mut out = Outcome::default();
    for (i, name) in list.iter().enumerate() {
        if cancelled() {
            break;
        }
        on(Event::Testing(i, name.clone()));
        // не поднялась — ещё раз чуть позже: прошлый winws мог не успеть отпустить драйвер
        let started = (bypass.start)(name).or_else(|_| {
            std::thread::sleep(bypass.retry);
            (bypass.start)(name)
        });
        if let Err(e) = started {
            on(Event::NotStarted(name.clone(), e));
            out.results.push(PickResult { name: name.clone(), mode: mode.name().into(), failed: true, ..Default::default() });
            continue;
        }
        let r = test(name);
        if cancelled() {
            break; // недопроверенную не показываем
        }
        on(Event::Tested(r.clone()));
        out.results.push(r);
    }
    (bypass.stop)();
    out
}

/// Пинг 0 мс до YouTube и Google хотя бы в половине проверенных стратегий — отвечал VPN (подставные адреса), а не сайты.
pub fn picked_through_vpn(results: &[PickResult]) -> bool {
    let tested: Vec<_> = results.iter().filter(|r| !r.failed && !r.details.is_empty()).collect();
    let fake = |r: &PickResult| {
        let hits = r.details.iter().filter(|l| (l.contains("YouTube") || l.contains("Google")) && l.contains("Ping: 0 ms"));
        hits.count() >= 2
    };
    let zero = tested.iter().filter(|r| fake(r)).count();
    !tested.is_empty() && zero * 2 >= tested.len()
}

// ---------- подбор самим тестом Flowseal (utils\test zapret.ps1) ----------
// Тест спрашивает в консоли: тип теста, все стратегии или выбранные, номера. Программа отвечает тем, что человек выбрал
// в её окне: обёртка подменяет Read-Host (функция главнее команды PowerShell) и печатает ответ в консоль.

pub fn flowseal_script(z: &Zapret) -> PathBuf {
    z.utils.join("test zapret.ps1")
}

/// Ответы на вопросы теста. all — все стратегии в том же порядке, что у Flowseal (Zapret::strategies).
pub fn flowseal_answers(all: &[String], selected: &[String], mode: Mode) -> Vec<String> {
    let mut a = vec![if mode == Mode::Dpi { "2" } else { "1" }.to_string()];
    let idx: Vec<usize> = (1..=all.len()).filter(|i| selected.contains(&all[i - 1])).collect();
    if idx.len() == all.len() {
        a.push("1".into()); // все стратегии
        return a;
    }
    // номера через запятую, три и больше подряд — диапазоном: 1,3,5-8
    let parts: Vec<String> = idx
        .chunk_by(|a, b| a + 1 == *b)
        .map(|run| match run {
            [a, .., b] if run.len() > 2 => format!("{a}-{b}"),
            _ => run.iter().map(usize::to_string).collect::<Vec<_>>().join(","),
        })
        .collect();
    a.extend(["2".into(), parts.join(",")]);
    a
}

pub fn flowseal_wrapper(z: &Zapret, answers: &[String]) -> String {
    let q = |s: &str| format!("'{}'", s.replace('\'', "''"));
    let enqueue: String = answers.iter().map(|a| format!("$global:ZgAnswers.Enqueue({})\n", q(a))).collect();
    let text = format!(
        r#"# ZapretGUI: answers chosen in the app window are typed into Flowseal's test (utils\test zapret.ps1)
$Host.UI.RawUI.WindowTitle = 'zapret: strategy test (ZapretGUI)'
$global:ZgAnswers = New-Object System.Collections.Queue
{enqueue}function Read-Host {{
    param([Parameter(Position = 0)] $Prompt)
    if ($global:ZgAnswers.Count -gt 0) {{
        $a = [string]$global:ZgAnswers.Dequeue()
        Write-Host ('' + $Prompt + ': ' + $a + '   (ZapretGUI)') -ForegroundColor Green
        return $a
    }}
    if ($Prompt) {{ return Microsoft.PowerShell.Utility\Read-Host $Prompt }} else {{ return Microsoft.PowerShell.Utility\Read-Host }}
}}
Set-Location -LiteralPath {}
& {}
"#,
        q(&z.utils.to_string_lossy()),
        q(&flowseal_script(z).to_string_lossy())
    );
    text.replace('\n', "\r\n")
}

fn report_dir(z: &Zapret) -> PathBuf {
    z.utils.join("test results")
}

pub fn report_files(z: &Zapret) -> HashSet<PathBuf> {
    let is_report = |p: &PathBuf| p.file_name().is_some_and(|n| {
        let n = n.to_string_lossy().to_lowercase();
        n.starts_with("test_results_") && n.ends_with(".txt")
    });
    fs::read_dir(report_dir(z)).map(|rd| rd.flatten().map(|e| e.path()).filter(is_report).collect()).unwrap_or_default()
}

/// Отчёт, появившийся после before и записанный целиком (последняя строка — «Best strategy:»).
pub fn new_flowseal_report(z: &Zapret, before: &HashSet<PathBuf>) -> Option<PathBuf> {
    let mut new: Vec<PathBuf> = report_files(z).difference(before).cloned().collect();
    new.sort();
    new.into_iter().rev().find(|f| read_text(f).is_ok_and(|s| s.contains("Best strategy:")))
}

/// Подбор тестом Flowseal в его окне. Нужны права администратора. После него обход выключен.
pub fn pick_flowseal(z: &Zapret, list: &[String], mode: Mode, cancelled: Cancel, on: &mut dyn FnMut(Event)) -> Outcome {
    let answers = flowseal_answers(&z.strategies(), list, mode);
    // тест не запускается, если установлена служба zapret, и сам включает стратегии
    winws::stop();
    let before = report_files(z);
    let work = match folder_acl::new_work_dir(&z.root) {
        Ok(w) => w,
        Err(e) => return Outcome { error: Some(e), ..Default::default() },
    };
    let mut out = Outcome::default();
    let wrapper = work.join("run-test.ps1");
    let started = fs::write(&wrapper, format!("\u{feff}{}", flowseal_wrapper(z, &answers))).and_then(|()| {
        Command::new(sys::system_dir().join(r"WindowsPowerShell\v1.0\powershell.exe"))
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&wrapper)
            .current_dir(&z.utils)
            .creation_flags(CREATE_NEW_CONSOLE)
            .spawn()
    });
    match started {
        Err(e) => out.error = Some(e.to_string()),
        Ok(mut p) => {
            let mut seen = HashSet::new();
            let second = Duration::from_secs(1);
            loop {
                if cancelled() {
                    let _ = p.kill();
                    break;
                }
                // сначала узнать, закрылось ли окно, потом искать отчёт: иначе записанный между ними отчёт потерялся бы
                let closed = !matches!(p.try_wait(), Ok(None));
                out.report = new_flowseal_report(z, &before);
                if out.report.is_some() || closed {
                    break;
                }
                // тест запускает каждую стратегию заново — считаем, сколько разных winws он уже запустил
                seen.extend(winws::running());
                on(Event::FlowsealStarted(seen.len().min(list.len())));
                std::thread::sleep(second);
            }
            if let Some(report) = &out.report {
                // после отчёта тест сам гасит стратегию и возвращает IPSet — дождаться, чтобы не делать это одновременно
                for i in 0..20 {
                    std::thread::sleep(second);
                    let closed = !matches!(p.try_wait(), Ok(None));
                    if closed || i >= 2 && !ipset_switched(z) && winws::running().is_empty() {
                        break;
                    }
                }
                out.results = parse_flowseal_report(&read_text(report).unwrap_or_default(), list, mode);
                count_services(&mut out.results, &load_targets(z));
            } else if !cancelled() {
                out.error = Some(
                    t(
                        "Окно теста Flowseal закрылось без отчёта — подбор не завершён",
                        "The Flowseal test window closed without a report — the test didn't finish",
                    )
                    .into(),
                );
            }
        }
    }
    winws::stop();
    restore_leftover_ipset(z); // тест прервали посреди режима DPI
    let _ = fs::remove_dir_all(&work);
    out
}

/// «Best strategy: general (ALT11).bat» → «general (ALT11)».
pub fn flowseal_best(text: &str) -> Option<String> {
    let name = text.lines().find_map(|l| l.strip_prefix("Best strategy:"))?.trim();
    let name = strip_bat(name).unwrap_or(name).trim();
    (!name.is_empty()).then(|| name.into())
}

fn strip_bat(s: &str) -> Option<&str> {
    let (name, ext) = s.split_at_checked(s.len().checked_sub(4)?)?;
    ext.eq_ignore_ascii_case(".bat").then_some(name)
}

/// Лучшая по мнению Flowseal — первой, остальные в прежнем порядке.
pub fn put_first(mut ranked: Vec<PickResult>, name: Option<&str>) -> Vec<PickResult> {
    let same = |r: &PickResult| name.is_some_and(|n| r.name.to_lowercase() == n.to_lowercase()) && !r.failed;
    if let Some(i) = ranked.iter().position(same) {
        ranked[..=i].rotate_right(1);
    }
    ranked
}

/// Отчёт Flowseal → результаты. Выбранные стратегии, которых нет в итогах, — «не запустилась».
pub fn parse_flowseal_report(text: &str, selected: &[String], mode: Mode) -> Vec<PickResult> {
    let mut details: HashMap<String, Vec<String>> = HashMap::new();
    let mut found: HashMap<String, PickResult> = HashMap::new();
    let mut cur: Option<String> = None;
    let mut analytics = false;
    for line in text.lines() {
        if line.starts_with("=== ANALYTICS") {
            analytics = true;
        } else if analytics {
            if let Some(r) = parse_total(line.trim()) {
                found.insert(r.name.to_lowercase(), r);
            }
        } else if let Some((name, _)) = line.strip_prefix("Config:").and_then(|l| l.split_once(".bat")) {
            let key = name.trim().to_lowercase();
            details.insert(key.clone(), Vec::new());
            cur = Some(key);
        } else if line.trim().is_empty() {
            cur = None;
        } else if let Some(d) = cur.as_ref().filter(|_| line.starts_with("  ")).and_then(|c| details.get_mut(c)) {
            d.push(line.into());
        }
    }
    let result = |name: &String| {
        let key = name.to_lowercase();
        match found.get(&key) {
            Some(r) => PickResult { name: name.clone(), details: details.get(&key).cloned().unwrap_or_default(), ..r.clone() },
            None => PickResult { name: name.clone(), mode: mode.name().into(), failed: true, ..Default::default() },
        }
    };
    selected.iter().map(result).collect()
}

/// «имя.bat : HTTP OK: 35, ERR: 1, UNSUP: 0, Ping OK: 16, Fail: 0» или «имя.bat : OK: 1, FAIL: 2, UNSUP: 3, BLOCKED: 4».
fn parse_total(line: &str) -> Option<PickResult> {
    let at = line.to_ascii_lowercase().find(".bat")?;
    let rest = line[at + 4..].trim_start().strip_prefix(':')?;
    let mut keys = String::new();
    let mut n = Vec::new();
    for part in rest.split(',') {
        let (key, value) = part.split_once(':')?;
        keys += &(key.trim().to_uppercase() + ",");
        n.push(value.trim().parse::<i32>().ok()?);
    }
    let r = PickResult { name: line[..at].trim().into(), ok: n[0], ..Default::default() };
    match (keys.as_str(), &n[..]) {
        ("HTTP OK,ERR,UNSUP,PING OK,FAIL,", &[ok, err, unsup, ping_ok, ping_fail]) => {
            Some(PickResult { mode: "std".into(), err, unsup, ping_ok, ping_fail, total: ok + err + unsup, ..r })
        }
        ("OK,FAIL,UNSUP,BLOCKED,", &[ok, err, unsup, blocked]) => {
            Some(PickResult { mode: "dpi".into(), err, unsup, blocked, total: ok + err + unsup + blocked, ..r })
        }
        _ => None,
    }
}

// ---------- свой отчёт (как utils\test results\test_results_*.txt у Flowseal) ----------

pub fn windows_name() -> String {
    const KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let get = |n: &str| sys::reg_get(HKEY_LOCAL_MACHINE, KEY, n);
    let build = get("CurrentBuild").unwrap_or_default();
    let mut name = get("ProductName").unwrap_or_else(|| "Windows".into());
    if build.parse().is_ok_and(|b: u32| b >= 22000) {
        name = name.replace("Windows 10", "Windows 11"); // в реестре у Windows 11 остаётся «Windows 10»
    }
    format!("{name} (build {build})")
}

/// vpn — название включённого VPN: результаты с ним могут быть неверны.
pub fn save_report(z: &Zapret, results: &[PickResult], best: Option<&str>, vpn: Option<&str>) -> std::io::Result<PathBuf> {
    let now = dt::Dt::now().iso();
    let tested: Vec<_> = results.iter().filter(|r| !r.failed).collect();
    let kind = |r: &PickResult| if r.mode == "dpi" { "dpi" } else { "standard" };
    let mut s = format!(
        "\u{feff}=== ZAPRET TEST REPORT ===\nZapret     : {}\nFinished   : {now} {}\nTest type  : {}\nIPSet      : {}\nConfigs    : {} of {} tested\n",
        z.version(),
        dt::zone(),
        results.first().map_or("standard", kind),
        z.ipset_mode().name(),
        tested.len(),
        results.len()
    );
    if let Some(r) = tested.first() {
        s += &format!("Targets    : {} per config\n", r.details.len());
    }
    s += &format!("Windows    : {}\nTool       : ZapretGUI {}\n", windows_name(), env!("CARGO_PKG_VERSION"));
    let curl = run_curl("--version", 5);
    if curl.code == 0 {
        s += &format!("curl       : {}\n", curl.out.lines().next().unwrap_or("").replace("curl ", "").trim());
    }
    if let Some(v) = vpn {
        s += &format!("VPN        : {v} (results may be wrong)\n");
    }
    s.push('\n');
    for r in &tested {
        s += &format!("Config: {}.bat (Type: {})\n{}\n\n", r.name, kind(r), r.details.join("\n"));
    }
    s += "=== ANALYTICS ===\n";
    let w = tested.iter().map(|r| r.name.chars().count() + 4).max().unwrap_or(0);
    for r in &tested {
        let name = format!("{:<w$}", format!("{}.bat", r.name));
        s += &if r.mode == "dpi" {
            format!("{name} : OK: {:>3}, FAIL: {:>3}, UNSUP: {:>3}, BLOCKED: {:>3}\n", r.ok, r.err, r.unsup, r.blocked)
        } else {
            format!(
                "{name} : HTTP OK: {:>3}, ERR: {:>3}, UNSUP: {:>3}, Ping OK: {:>3}, Fail: {:>3}\n",
                r.ok, r.err, r.unsup, r.ping_ok, r.ping_fail
            )
        };
    }
    s += &format!("Best strategy: {}\n", best.map_or(String::new(), |b| format!("{b}.bat")));
    let dir = report_dir(z);
    fs::create_dir_all(&dir)?;
    let file = dir.join(format!("test_results_{}.txt", now.replace(' ', "_").replace(':', "-")));
    fs::write(&file, s.replace('\n', "\r\n"))?;
    Ok(file)
}

/// Строка журнала о начале подбора.
pub fn started_text(count: usize, mode: Mode, flowseal: bool) -> String {
    let what = if flowseal {
        t("Подбор стратегии начат в тесте Flowseal: ", "Strategy test started in Flowseal's test: ")
    } else {
        t("Подбор стратегии начат: ", "Strategy test started: ")
    };
    format!("{what}{count}{}{}", t(" шт., режим ", " strategies, mode "), mode.title())
}
