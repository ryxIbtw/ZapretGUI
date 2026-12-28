//! Проверки мимо VPN. Соединения идут прямо через сетевую карту, и адреса сайтов узнаются через неё же:
//! иначе при включённом VPN отвечал бы он, а не обход.
//! WinHTTP не умеет выбирать сетевую карту, поэтому для него на время проверки открывается посредник на 127.0.0.1.
//! Защищённое соединение он передаёт как есть: сертификат по-прежнему проверяет сам WinHTTP.
use super::diag::{self, Card};
use super::list_file::to_ascii;
use super::net::{APP, Client};
use std::collections::HashMap;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::os::windows::io::FromRawSocket;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use windows_sys::Win32::Networking::WinSock::*;

/// Дорога мимо VPN; None — обычная, как решит Windows.
pub type Way = Option<Direct>;

/// Человек может вернуть прежние проверки.
static ON: AtomicBool = AtomicBool::new(true);

pub fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// Мимо VPN — только если он включён и видна настоящая сетевая карта.
pub fn way() -> Way {
    if !ON.load(Ordering::Relaxed) || diag::tunnel_vpn().is_none() {
        return None;
    }
    Direct::open(diag::real_card()?).ok()
}

#[derive(Clone)]
pub struct Direct {
    shared: Arc<Shared>,
    _guard: Arc<Guard>,
}

struct Shared {
    card: Card,
    port: u16,
    names: Mutex<HashMap<String, Vec<Ipv4Addr>>>,
    /// DNS сетевой карты молчит: некоторые VPN закрывают его для остальных программ.
    dns_dead: AtomicBool,
    stop: AtomicBool,
}

/// Последний, кому нужна дорога, закрывает и посредника.
struct Guard(Arc<Shared>);

impl Drop for Guard {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Relaxed);
        let me = SocketAddr::from((Ipv4Addr::LOCALHOST, self.0.port));
        let _ = TcpStream::connect_timeout(&me, Duration::from_secs(1)); // разбудить ожидание нового соединения
    }
}

const STACK: usize = 128 * 1024;
/// Сколько адресов сайта пробовать по очереди.
const ADDRESSES: usize = 4;

impl Direct {
    pub fn open(card: Card) -> Result<Direct> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let shared = Arc::new(Shared {
            card, port: listener.local_addr()?.port(), names: Mutex::default(), dns_dead: AtomicBool::new(false), stop: AtomicBool::new(false),
        });
        let s = shared.clone();
        std::thread::Builder::new().stack_size(STACK).spawn(move || {
            for c in listener.incoming() {
                if s.stop.load(Ordering::Relaxed) {
                    break;
                }
                let (Ok(c), s) = (c, s.clone()) else { continue };
                // не вышло — соединение просто закрывается: ответ с кодом ошибки программа приняла бы за ответ сайта
                let _ = std::thread::Builder::new().stack_size(STACK).spawn(move || s.serve(c));
            }
        })?;
        Ok(Direct { _guard: Arc::new(Guard(shared.clone())), shared })
    }

    /// Адрес посредника для WinHTTP.
    pub fn proxy(&self) -> String {
        format!("127.0.0.1:{}", self.shared.port)
    }

    /// Адрес компьютера на сетевой карте.
    pub fn ip(&self) -> Ipv4Addr {
        self.shared.card.ip
    }

    /// Адреса сайта: из файла hosts, от DNS сетевой карты, а если он молчит — по защищённому DNS.
    pub fn lookup(&self, name: &str) -> Result<Vec<Ipv4Addr>> {
        self.shared.lookup(name)
    }

    /// Что отвечает DNS сетевой карты; None — молчит.
    pub fn card_dns(&self, name: &str) -> Option<Vec<Ipv4Addr>> {
        ask_dns(&self.shared.card, name)
    }

    pub fn connect(&self, host: &str, port: u16, limit: Duration) -> Result<TcpStream> {
        self.shared.connect(host, port, limit)
    }

    /// Пускает ли VPN программы мимо себя: отвечает ли напрямую хоть один обычный сайт.
    pub fn works(&self) -> bool {
        let (tx, rx) = mpsc::channel();
        for (host, port) in [("ya.ru", 443), ("www.msftconnecttest.com", 80)] {
            let (s, tx) = (self.shared.clone(), tx.clone());
            let one = move || s.connect(host, port, Duration::from_secs(4)).is_ok().then(|| tx.send(()));
            let _ = std::thread::Builder::new().stack_size(STACK).spawn(one);
        }
        drop(tx);
        rx.recv_timeout(Duration::from_secs(7)).is_ok()
    }
}

fn no_dns() -> Error {
    Error::from_raw_os_error(WSATRY_AGAIN)
}

impl Shared {
    fn lookup(&self, name: &str) -> Result<Vec<Ipv4Addr>> {
        let name = name.trim_end_matches('.').to_lowercase();
        if let Ok(ip) = name.parse() {
            return Ok(vec![ip]);
        }
        let names = || self.names.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(ips) = names().get(&name) {
            return Ok(ips.clone());
        }
        let ips = match hosts_ip(&name) {
            Some(ip) => vec![ip],
            None => self.ask(&name)?,
        };
        names().insert(name, ips.clone());
        Ok(ips)
    }

    fn ask(&self, name: &str) -> Result<Vec<Ipv4Addr>> {
        if !self.dns_dead.load(Ordering::Relaxed) && let Some(ips) = ask_dns(&self.card, name) {
            return Ok(ips);
        }
        let ips = self.secure_dns(name).ok_or_else(no_dns)?;
        self.dns_dead.store(true, Ordering::Relaxed);
        Ok(ips)
    }

    /// DNS через HTTPS, тоже мимо VPN. Кто ответит первым; None — никто.
    fn secure_dns(&self, name: &str) -> Option<Vec<Ipv4Addr>> {
        let (tx, rx) = mpsc::channel();
        let limit = Duration::from_secs(3);
        for server in ["https://1.1.1.1/dns-query", "https://8.8.8.8/resolve"] {
            let (tx, url, proxy) = (tx.clone(), format!("{server}?name={}&type=A", to_ascii(name)?), format!("127.0.0.1:{}", self.port));
            let one = move || {
                let c = Client::through(APP, limit, &proxy).ok()?;
                let mut r = c.send("GET", &url, "Accept: application/dns-json").ok().filter(|r| r.status == 200)?;
                tx.send(diag::parse_doh(&String::from_utf8_lossy(&r.body(1 << 16).ok()?))).ok()
            };
            let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(one);
        }
        drop(tx);
        rx.recv_timeout(limit).ok()
    }

    /// Соединяется с сайтом прямо с сетевой карты; адреса пробует по очереди, как браузер.
    fn connect(&self, host: &str, port: u16, limit: Duration) -> Result<TcpStream> {
        let end = Instant::now() + limit;
        let mut last = Error::from(ErrorKind::NotFound);
        for ip in self.lookup(host)?.into_iter().take(ADDRESSES) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            match connect_from(self.card.ip, ip, port, left.min(Duration::from_secs(2))) {
                Ok(s) => return Ok(s),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn serve(&self, mut client: TcpStream) -> Option<()> {
        let limit = Duration::from_secs(10);
        client.set_read_timeout(Some(limit)).ok()?;
        let mut head = Vec::new();
        let mut buf = [0; 4096];
        let end = loop {
            if let Some(i) = head.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            match client.read(&mut buf).ok()? {
                0 => return None,
                _ if head.len() > 16 * 1024 => return None,
                n => head.extend_from_slice(&buf[..n]),
            }
        };
        let to = target(std::str::from_utf8(&head[..end]).ok()?)?;
        let mut site = self.connect(&to.host, to.port, limit).ok()?;
        for s in [&client, &site] {
            s.set_nodelay(true).ok()?;
            s.set_read_timeout(Some(Duration::from_secs(60))).ok()?;
        }
        match &to.request {
            None => client.write_all(b"HTTP/1.1 200 OK\r\n\r\n").ok()?,
            Some(r) => site.write_all(r.as_bytes()).ok()?,
        }
        site.write_all(&head[end..]).ok()?;
        let (from, into) = (client.try_clone().ok()?, site.try_clone().ok()?);
        std::thread::Builder::new().stack_size(STACK).spawn(move || pump(from, into)).ok()?;
        pump(site, client);
        Some(())
    }
}

/// Переносит всё, что пришло, и закрывает обе стороны, когда одна замолчала насовсем.
fn pump(mut from: TcpStream, mut into: TcpStream) {
    let mut buf = [0; 16 * 1024];
    while let Ok(n @ 1..) = from.read(&mut buf) {
        if into.write_all(&buf[..n]).is_err() {
            break;
        }
    }
    let _ = from.shutdown(Shutdown::Both);
    let _ = into.shutdown(Shutdown::Both);
}

/// Куда просят соединить посредника.
#[derive(Debug, PartialEq, Eq)]
pub struct To {
    pub host: String,
    pub port: u16,
    /// Для http:// — запрос, каким его ждёт сам сайт.
    pub request: Option<String>,
}

pub fn target(head: &str) -> Option<To> {
    let (line, rest) = head.split_once("\r\n")?;
    let mut words = line.split(' ');
    let (method, to, version) = (words.next()?, words.next()?, words.next()?);
    let split = |s: &str, port: u16| match s.rsplit_once(':') {
        Some((h, p)) => Some((h.to_string(), p.parse().ok()?)),
        None => Some((s.to_string(), port)),
    };
    if method == "CONNECT" {
        let (host, port) = split(to, 443)?;
        return Some(To { host, port, request: None });
    }
    let to = to.strip_prefix("http://")?;
    let (site, path) = to.split_at(to.find(['/', '?']).unwrap_or(to.len()));
    let (host, port) = split(site, 80)?;
    let slash = if path.starts_with('/') { "" } else { "/" };
    let own = |l: &&str| !l.to_ascii_lowercase().starts_with("proxy-");
    let rest: Vec<&str> = rest.split("\r\n").filter(own).collect();
    Some(To { host, port, request: Some(format!("{method} {slash}{path} {version}\r\n{}", rest.join("\r\n"))) })
}

/// Соединение с адреса сетевой карты: Windows ведёт его через неё, а не через VPN.
fn connect_from(from: Ipv4Addr, to: Ipv4Addr, port: u16, limit: Duration) -> Result<TcpStream> {
    let addr = |ip: Ipv4Addr, port: u16| SOCKADDR_IN {
        sin_family: AF_INET,
        sin_port: port.to_be(),
        sin_addr: IN_ADDR { S_un: IN_ADDR_0 { S_addr: u32::from_ne_bytes(ip.octets()) } },
        sin_zero: [0; 8],
    };
    let fail = || Error::from_raw_os_error(unsafe { WSAGetLastError() });
    let size = size_of::<SOCKADDR_IN>() as i32;
    unsafe {
        let raw = WSASocketW(i32::from(AF_INET), SOCK_STREAM, IPPROTO_TCP, std::ptr::null(), 0, WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT);
        if raw == INVALID_SOCKET {
            return Err(fail());
        }
        let s = TcpStream::from_raw_socket(raw as u64); // закроется сам
        let (from, to) = (addr(from, 0), addr(to, port));
        if bind(raw, (&raw const from).cast(), size) != 0 {
            return Err(fail());
        }
        s.set_nonblocking(true)?;
        if connect(raw, (&raw const to).cast(), size) != 0 && WSAGetLastError() != WSAEWOULDBLOCK {
            return Err(fail());
        }
        let mut one: FD_SET = std::mem::zeroed();
        (one.fd_count, one.fd_array[0]) = (1, raw);
        let (mut ready, mut failed) = (one, one);
        let wait = TIMEVAL { tv_sec: limit.as_secs() as i32, tv_usec: limit.subsec_micros() as i32 };
        match select(0, std::ptr::null_mut(), &mut ready, &mut failed, &wait) {
            0 => return Err(ErrorKind::TimedOut.into()),
            SOCKET_ERROR => return Err(fail()),
            _ if failed.fd_count > 0 => return Err(s.take_error()?.unwrap_or_else(|| ErrorKind::ConnectionRefused.into())),
            _ => {}
        }
        s.set_nonblocking(false)?;
        Ok(s)
    }
}

/// Отвечает ли хоть один адрес напрямую.
pub fn connects(way: &Direct, all: &[SocketAddr], limit: Duration) -> bool {
    let from = way.ip();
    let (tx, rx) = mpsc::channel();
    for a in all.iter().take(8) {
        let (IpAddr::V4(ip), port, tx) = (a.ip(), a.port(), tx.clone()) else { continue };
        let one = move || connect_from(from, ip, port, limit).is_ok().then(|| tx.send(()));
        let _ = std::thread::Builder::new().stack_size(STACK).spawn(one);
    }
    drop(tx);
    rx.recv_timeout(limit + Duration::from_millis(500)).is_ok()
}

// ---------- DNS ----------

/// Запись из файла hosts: Windows смотрит туда раньше, чем в DNS.
fn hosts_ip(name: &str) -> Option<Ipv4Addr> {
    let text = super::read_text(&diag::hosts_file()).ok()?;
    diag::hosts_entries(&text).into_iter().find_map(|(ip, host)| match ip {
        IpAddr::V4(ip) if host == name => Some(ip),
        _ => None,
    })
}

/// Спрашивает DNS-серверы сетевой карты; None — не ответили за полторы секунды или вместо них ответил VPN.
fn ask_dns(card: &Card, name: &str) -> Option<Vec<Ipv4Addr>> {
    use std::hash::{BuildHasher, RandomState};
    let id = RandomState::new().hash_one(name) as u16;
    let query = dns_query(id, &to_ascii(name)?)?;
    let udp = UdpSocket::bind((card.ip, 0)).ok()?;
    let start = Instant::now();
    let mut buf = [0; 1500];
    // запрос могли потерять по дороге — через полсекунды ещё раз
    for wait in [500, 1500].map(Duration::from_millis) {
        let sent = card.dns.iter().take(3).filter(|s| udp.send_to(&query, (**s, 53)).is_ok()).count();
        while sent > 0 && start.elapsed() < wait {
            udp.set_read_timeout(Some(wait.saturating_sub(start.elapsed()).max(Duration::from_millis(1)))).ok()?;
            let Ok((n, from)) = udp.recv_from(&mut buf) else { continue };
            let known = card.dns.iter().any(|s| IpAddr::V4(*s) == from.ip());
            if let Some(ips) = dns_answer(id, &buf[..n]).filter(|ips| known && !ips.iter().any(|ip| diag::is_fake(*ip))) {
                return Some(ips);
            }
        }
    }
    None
}

/// Вопрос «какой IPv4-адрес у этого сайта»; None — имя неправильное.
pub fn dns_query(id: u16, name: &str) -> Option<Vec<u8>> {
    let mut q = id.to_be_bytes().to_vec();
    q.extend([1, 0, 0, 1, 0, 0, 0, 0, 0, 0]); // обычный вопрос, один
    for part in name.split('.') {
        q.push(u8::try_from(part.len()).ok().filter(|n| (1..64).contains(n))?);
        q.extend(part.bytes());
    }
    q.extend([0, 0, 1, 0, 1]); // конец имени, A, IN
    Some(q)
}

/// Адреса из ответа. Пусто — такого имени нет; None — ответ чужой, испорченный или сервер не справился.
pub fn dns_answer(id: u16, a: &[u8]) -> Option<Vec<Ipv4Addr>> {
    let word = |i: usize| Some(u16::from_be_bytes([*a.get(i)?, *a.get(i + 1)?]));
    if word(0)? != id || a.get(2)? & 0x80 == 0 {
        return None;
    }
    match a.get(3)? & 15 {
        0 => {}
        3 => return Some(Vec::new()),
        _ => return None,
    }
    // имя: части с длиной, ноль в конце или ссылка из двух байт
    let skip = |mut i: usize| loop {
        match *a.get(i)? {
            0 => return Some(i + 1),
            n if n & 0xC0 == 0xC0 => return Some(i + 2),
            n => i += usize::from(n) + 1,
        }
    };
    let mut i = 12;
    for _ in 0..word(4)? {
        i = skip(i)? + 4;
    }
    let mut ips = Vec::new();
    for _ in 0..word(6)? {
        i = skip(i)?;
        let (kind, len) = (word(i)?, usize::from(word(i + 8)?));
        let data = a.get(i + 10..i + 10 + len)?;
        if let (1, &[a, b, c, d]) = (kind, data) {
            ips.push(Ipv4Addr::new(a, b, c, d));
        }
        i += 10 + len;
    }
    Some(ips)
}
