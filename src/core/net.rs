//! Запросы HTTP(S) встроенным в Windows WinHTTP. Проверки сайтов идут без прокси, скачивание — как настроено в Windows.
use super::direct::{self, Way};
use super::sys::{from_wide, wide};
use std::ffi::c_void;
use std::io::{Error, ErrorKind, Result};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::ptr::{null, null_mut};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::System::Time::SystemTimeToFileTime;

/// Для проверок сайтов — как у браузера, для GitHub и подобных — имя программы.
pub const BROWSER: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)";
pub const APP: &str = "ZapretGUI";

struct Handle(*mut c_void);

// WinHTTP разрешает пользоваться дескриптором из любого потока
unsafe impl Send for Handle {}

impl Handle {
    fn new(h: *mut c_void) -> Result<Handle> {
        if h.is_null() { Err(Error::last_os_error()) } else { Ok(Handle(h)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn check(ok: i32) -> Result<()> {
    if ok == 0 { Err(Error::last_os_error()) } else { Ok(()) }
}

fn option(h: &Handle, name: u32, value: u32) -> Result<()> {
    check(unsafe { WinHttpSetOption(h.0, name, (&raw const value).cast(), 4) })
}

/// Адрес по частям: https ли это, сайт, порт и остальное.
fn parts(url: &str) -> Option<(bool, &str, u16, &str)> {
    let (secure, rest) = match url.split_once("://")? {
        ("https", r) => (true, r),
        ("http", r) => (false, r),
        _ => return None,
    };
    let (host, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    let (host, port) = match host.rsplit_once(':') {
        Some((h, p)) if !p.ends_with(']') => (h, p.parse().ok()?),
        _ => (host, if secure { 443 } else { 80 }),
    };
    Some((secure, host, port, path))
}

/// Соединения одного клиента переиспользуются; новый клиент — всегда новое соединение.
pub struct Client {
    session: Handle,
    pub redirects: bool,
    /// Держать соединение открытым для следующего запроса.
    pub keep_alive: bool,
    /// Принимать любой сертификат: только чтобы узнать, в нём ли дело. Содержимое такого ответа не используется.
    any_cert: bool,
}

pub struct Response {
    // порядок важен: запрос закрывается раньше соединения
    request: Handle,
    _connection: Handle,
    pub status: u32,
}

impl Client {
    pub fn new(agent: &str, timeout: Duration) -> Result<Client> {
        Client::open(agent, timeout, WINHTTP_ACCESS_TYPE_NO_PROXY, None)
    }

    /// Для проверок: если есть дорога мимо VPN — по ней.
    pub fn by(way: &Way, agent: &str, timeout: Duration) -> Result<Client> {
        match way {
            Some(d) => Client::through(agent, timeout, &d.proxy()),
            None => Client::new(agent, timeout),
        }
    }

    /// Через посредника с этим адресом.
    pub fn through(agent: &str, timeout: Duration, proxy: &str) -> Result<Client> {
        Client::open(agent, timeout, WINHTTP_ACCESS_TYPE_NAMED_PROXY, Some(proxy))
    }

    fn open(agent: &str, timeout: Duration, access: u32, proxy: Option<&str>) -> Result<Client> {
        let (agent, proxy) = (wide(agent), proxy.map(wide));
        let proxy = proxy.as_ref().map_or(null(), |p| p.as_ptr());
        let s = Handle::new(unsafe { WinHttpOpen(agent.as_ptr(), access, proxy, null(), 0) })?;
        let ms = timeout.as_millis() as i32;
        check(unsafe { WinHttpSetTimeouts(s.0, ms, ms, ms, ms) })?;
        // та же версия TLS, что у программы на C#: время ответа в статистике остаётся сравнимым
        option(&s, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2)?;
        // Общий для всей программы запас открытых соединений выключен: иначе проверка пошла бы по чужому готовому соединению
        // и сайт показался бы рабочим. На старых Windows такого запаса нет, как и этой настройки.
        let _ = option(&s, WINHTTP_OPTION_DISABLE_GLOBAL_POOLING, 1);
        // оборванное соединение — это результат проверки, а не повод молча попробовать ещё
        let _ = option(&s, WINHTTP_OPTION_FAILED_CONNECTION_RETRIES, 0);
        Ok(Client { session: s, redirects: false, keep_alive: false, any_cert: false })
    }

    /// Возвращается, когда пришли заголовки ответа. Любой код (даже 404) — это ответ, а не ошибка.
    pub fn send(&self, method: &str, url: &str, headers: &str) -> Result<Response> {
        let (secure, host, port, path) = parts(url).ok_or_else(|| Error::new(ErrorKind::InvalidInput, format!("URL: {url}")))?;
        let path = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
        let (host, path, method, headers) = (wide(host), wide(&path), wide(method), wide(headers));
        unsafe {
            let c = Handle::new(WinHttpConnect(self.session.0, host.as_ptr(), port, 0))?;
            let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
            let r = Handle::new(WinHttpOpenRequest(c.0, method.as_ptr(), path.as_ptr(), null(), null(), null(), flags))?;
            if !self.redirects {
                option(&r, WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER)?;
            }
            if self.any_cert {
                let all = SECURITY_FLAG_IGNORE_UNKNOWN_CA | SECURITY_FLAG_IGNORE_CERT_CN_INVALID | SECURITY_FLAG_IGNORE_CERT_DATE_INVALID | SECURITY_FLAG_IGNORE_CERT_WRONG_USAGE;
                option(&r, WINHTTP_OPTION_SECURITY_FLAGS, all)?;
            }
            if !self.keep_alive {
                option(&r, WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_KEEP_ALIVE)?;
            }
            let len = headers.len() as u32 - 1;
            check(WinHttpSendRequest(r.0, if len == 0 { null() } else { headers.as_ptr() }, len, null(), 0, 0, 0))?;
            check(WinHttpReceiveResponse(r.0, null_mut()))?;
            let (mut status, mut size) = (0u32, 4u32);
            let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
            check(WinHttpQueryHeaders(r.0, what, null(), (&raw mut status).cast(), &mut size, null_mut()))?;
            Ok(Response { request: r, _connection: c, status })
        }
    }
}

impl Response {
    /// 0 — ответ закончился.
    pub fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        let mut n = 0;
        check(unsafe { WinHttpReadData(self.request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) })?;
        Ok(n as usize)
    }

    /// Ответ целиком, но не больше max байт (с точностью до последнего куска).
    pub fn body(&mut self, max: usize) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut buf = vec![0; 65536];
        while out.len() < max {
            match self.read(&mut buf)? {
                0 => break,
                n => out.extend_from_slice(&buf[..n]),
            }
        }
        Ok(out)
    }

    /// Время сервера из заголовка Date, в сотнях наносекунд от 1601 года.
    pub fn date(&self) -> Option<u64> {
        let mut st: SYSTEMTIME = unsafe { std::mem::zeroed() };
        let mut size = size_of::<SYSTEMTIME>() as u32;
        let mut ft = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let what = WINHTTP_QUERY_DATE | WINHTTP_QUERY_FLAG_SYSTEMTIME;
        let ok = unsafe {
            WinHttpQueryHeaders(self.request.0, what, null(), (&raw mut st).cast(), &mut size, null_mut()) != 0
                && SystemTimeToFileTime(&st, &mut ft) != 0
        };
        ok.then_some(u64::from(ft.dwHighDateTime) << 32 | u64::from(ft.dwLowDateTime))
    }
}

/// Выполняет работу в отдельном потоке и ждёт не дольше limit. Нужен, потому что WinHTTP считает время отдельно
/// для каждого шага и каждого адреса сайта. Опоздавший поток сам закончит чуть позже, его ответ не нужен.
pub fn within<T: Send + 'static>(limit: Duration, f: impl FnOnce() -> Option<T> + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().stack_size(256 * 1024).spawn(move || drop(tx.send(f()))).ok()?;
    rx.recv_timeout(limit).ok()?
}

/// Текст страницы (не больше max байт). Коды ошибок (404 и т. п.) — это ошибка.
pub fn download(url: &str, agent: &str, headers: &str, limit: Duration, max: usize) -> std::result::Result<String, String> {
    download_by(&None, url, agent, headers, limit, max)
}

pub fn download_by(way: &Way, url: &str, agent: &str, headers: &str, limit: Duration, max: usize) -> std::result::Result<String, String> {
    let (way, url, agent, headers) = (way.clone(), url.to_string(), agent.to_string(), headers.to_string());
    let get = move || -> Result<String> {
        let mut c = Client::by(&way, &agent, limit)?;
        c.redirects = true;
        let mut r = c.send("GET", &url, &headers)?;
        if r.status >= 400 {
            return Err(Error::other(format!("HTTP {}", r.status)));
        }
        Ok(String::from_utf8_lossy(&r.body(max)?).trim_start_matches('\u{feff}').into())
    };
    // чтение тела может быть дольше ожидания ответа, как и раньше: общий запас втрое больше
    match within(limit * 3, move || Some(get())) {
        Some(Ok(s)) => Ok(s),
        Some(Err(e)) => Err(message(&e)),
        None => Err(super::lang::t("Сервер не ответил вовремя", "The server did not answer in time").into()),
    }
}

/// Скачивает файл целиком. step — сколько ждать каждого шага, а не всего файла: на медленном интернете он идёт долго.
pub fn fetch(url: &str, step: Duration, max: usize, cancelled: &dyn Fn() -> bool) -> std::result::Result<Vec<u8>, String> {
    let get = || -> Result<Vec<u8>> {
        let mut c = Client::open(APP, step, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None)?;
        c.redirects = true;
        let mut r = c.send("GET", url, "Cache-Control: no-cache")?;
        if r.status >= 400 {
            return Err(Error::other(format!("HTTP {}", r.status)));
        }
        let (mut out, mut buf) = (Vec::new(), vec![0; 65536]);
        loop {
            if cancelled() {
                return Err(Error::other(super::lang::t("Отменено", "Cancelled")));
            }
            match r.read(&mut buf)? {
                0 => return Ok(out),
                n => out.extend_from_slice(&buf[..n]),
            }
            if out.len() > max {
                return Err(Error::other(super::lang::t("Файл слишком большой", "The file is too big")));
            }
        }
    };
    get().map_err(|e| message(&e))
}

/// Текст ошибки WinHTTP: обычная таблица Windows этих кодов не знает.
fn message(e: &Error) -> String {
    use windows_sys::Win32::System::Diagnostics::Debug::*;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    let Some(code @ 12000..=12999) = e.raw_os_error() else { return e.to_string() };
    let mut buf = [0u16; 512];
    unsafe {
        let module = GetModuleHandleW(wide("winhttp.dll").as_ptr());
        let flags = FORMAT_MESSAGE_FROM_HMODULE | FORMAT_MESSAGE_IGNORE_INSERTS;
        FormatMessageW(flags, module, code as u32, 0, buf.as_mut_ptr(), buf.len() as u32, null());
    }
    format!("{} ({code})", from_wide(&buf).trim())
}

/// На чём остановился сайт, который не открылся.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// Имя не нашлось: опечатка или DNS.
    Name,
    /// DNS не ответил вовремя: есть ли такой адрес, неизвестно.
    Dns,
    /// Имя ведёт на сам компьютер (127.0.0.1, 0.0.0.0): так сайты закрывают в hosts и в DNS.
    Local,
    /// Сервер не отвечает на соединение: не работает или закрыт по адресу.
    Address,
    /// Сервер отвечает, но сертификат у него неверный: просрочен или от другого сайта.
    Cert,
    /// Сервер отвечает, но договориться с ним о защите соединения не вышло.
    Secure,
    /// Сервер отвечает, а страница не приходит: так выглядит блокировка, которую снимает обход.
    Answer,
}

/// Где остановился сайт. limit — на каждый из двух шагов: найти адрес и соединиться.
pub fn where_stopped(url: &str, limit: Duration, way: &Way) -> Option<Stop> {
    let d = way.clone();
    stopped(url, limit, way, move |host, port| match d {
        Some(d) => Ok(d.lookup(host)?.into_iter().map(|ip| (ip, port).into()).collect()),
        None => Ok((host, port).to_socket_addrs()?.collect()),
    })
}

/// То же, но с любым способом узнать адрес сайта.
pub fn stopped(url: &str, limit: Duration, way: &Way, find: impl FnOnce(&str, u16) -> Result<Vec<SocketAddr>> + Send + 'static) -> Option<Stop> {
    const TRY_AGAIN: i32 = 11002; // WSATRY_AGAIN: сервер DNS не ответил
    let (_, host, port, _) = parts(url)?;
    let name = host.trim_matches(['[', ']']).to_string();
    let typed_ip = name.parse::<IpAddr>().is_ok();
    let all = match within(limit, move || Some(find(&name, port))) {
        None => return Some(Stop::Dns),
        Some(Err(e)) if e.raw_os_error() == Some(TRY_AGAIN) => return Some(Stop::Dns),
        Some(r) => r.unwrap_or_default(),
    };
    Some(if all.is_empty() {
        Stop::Name
    } else if !typed_ip && all.iter().all(|a| a.ip().is_loopback() || a.ip().is_unspecified()) {
        Stop::Local
    } else if way.as_ref().map_or_else(|| connects(&all, limit), |d| direct::connects(d, &all, limit)) {
        Stop::Answer
    } else {
        Stop::Address
    })
}

/// Отвечает ли хоть один адрес. Проверяются сразу все: первый может молчать, хотя второй работает.
fn connects(all: &[SocketAddr], limit: Duration) -> bool {
    let (tx, rx) = mpsc::channel();
    for &a in all.iter().take(8) {
        let tx = tx.clone();
        let one = move || TcpStream::connect_timeout(&a, limit).is_ok().then(|| tx.send(()));
        let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(one);
    }
    drop(tx); // никто не ответил — ждать больше некого
    rx.recv_timeout(limit + Duration::from_millis(500)).is_ok()
}

/// Время ответа в мс; None — не открылся за это время.
pub fn probe(url: &str, limit: Duration, way: &Way) -> Option<u32> {
    open(url, limit, way, false, false).ok()
}

/// Открывает сайт. any_tls — ещё и по TLS 1.3, any_cert — с любым сертификатом. Ошибка — её код; None — не дождались.
fn open(url: &str, limit: Duration, way: &Way, any_tls: bool, any_cert: bool) -> std::result::Result<u32, Option<i32>> {
    let (url, way) = (url.to_string(), way.clone());
    let start = Instant::now();
    let get = move || -> Result<u32> {
        let mut c = Client::by(&way, BROWSER, limit)?;
        c.any_cert = any_cert;
        if any_tls {
            // Windows 10 не умеет TLS 1.3 и отказывает — тогда остаётся прежнее
            let _ = option(&c.session, WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3);
        }
        c.send("GET", &url, "")?;
        Ok(start.elapsed().as_millis() as u32)
    };
    within(limit, move || Some(get())).ok_or(None)?.map_err(|e| e.raw_os_error())
}

/// Как `probe`, но и по TLS 1.3: обычные проверки идут по TLS 1.2, а сайту может быть нужен он — браузер такой сайт откроет.
pub fn probe_any(url: &str, limit: Duration, way: &Way) -> std::result::Result<u32, Option<i32>> {
    match open(url, limit, way, false, false) {
        // сервер ответил отказом или оборвал соединение; если молчал или не нашёлся, TLS ни при чём
        Err(Some(code)) if url.starts_with("https:") && ![SILENT, NO_NAME, NO_SERVER].contains(&code) => open(url, limit, way, true, false).map_err(|_| Some(code)),
        r => r,
    }
}

/// Для «Проверить сайт»: время ответа, а если не открылся — где остановился. step — сколько ждать адреса и соединения.
pub fn probe_site(url: &str, limit: Duration, step: Duration, way: &Way) -> (Option<u32>, Option<Stop>) {
    let code = match probe_any(url, limit, way) {
        Ok(ms) => return (Some(ms), None),
        Err(code) => code,
    };
    let stop = where_stopped(url, step, way);
    if stop != Some(Stop::Answer) || code != Some(BAD_TLS) {
        return (None, stop);
    }
    (None, Some(if open(url, limit, way, true, true).is_ok() { Stop::Cert } else { Stop::Secure }))
}

const SILENT: i32 = ERROR_WINHTTP_TIMEOUT as i32;
const NO_NAME: i32 = ERROR_WINHTTP_NAME_NOT_RESOLVED as i32;
const NO_SERVER: i32 = ERROR_WINHTTP_CANNOT_CONNECT as i32;
/// Плохой сертификат или сбой защищённого соединения: Windows их не различает.
const BAD_TLS: i32 = ERROR_WINHTTP_SECURE_FAILURE as i32;
