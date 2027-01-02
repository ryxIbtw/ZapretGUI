//! Диагностика (как service.bat → Run Diagnostics): что мешает обходу и как это исправить.
use super::direct::{self, Way};
use super::folder_acl;
use super::lang::t;
use super::net::{self, APP, Client, within};
use super::sys::{self, reg_get, reg_keys, reg_number, reg_set_dword};
use super::winws::{self, ServiceInfo};
use super::zapret::Zapret;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::path::Path;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::ERROR_BUFFER_OVERFLOW;
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

const PROXY_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
const DOH_KEY: &str = r"SYSTEM\CurrentControlSet\Services\Dnscache\InterfaceSpecificParameters";
const OTHER_BYPASS: [&str; 4] = ["GoodbyeDPI", "discordfix_zapret", "winws1", "winws2"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Ok,
    Warn,
    Bad,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub level: Level,
    pub title: String,
    pub detail: String,
    pub fix: Option<Fix>,
}

/// Исправление. Само ничего не делается: только по кнопке.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    ProxyOff,
    Timestamps,
    ProtectFolder,
    /// Только открыть окно Windows «Дата и время».
    TimeSettings,
    RemoveDriver,
    RemoveServices(Vec<String>),
}

impl Fix {
    /// Надпись на кнопке.
    pub fn text(&self) -> &'static str {
        match self {
            Fix::ProxyOff => t("Отключить", "Disable"),
            Fix::Timestamps => t("Включить", "Enable"),
            Fix::ProtectFolder => t("Защитить", "Protect"),
            Fix::TimeSettings => t("Настройки времени", "Time settings"),
            Fix::RemoveDriver | Fix::RemoveServices(_) => t("Удалить", "Remove"),
        }
    }

    pub fn apply(&self, z: &Zapret, app: Option<&Path>) -> Result<(), String> {
        match self {
            Fix::ProxyOff => reg_set_dword(HKEY_CURRENT_USER, PROXY_KEY, "ProxyEnable", 0).map_err(|e| e.to_string())?,
            Fix::Timestamps => {
                if sys::run("netsh.exe", "interface tcp set global timestamps=enabled") != Some(0) {
                    return Err(t(
                        "Не удалось включить метки времени TCP (нужны права администратора)",
                        "Could not enable TCP timestamps (administrator rights required)",
                    )
                    .into());
                }
            }
            Fix::ProtectFolder => folder_acl::harden(&z.root, app)?,
            Fix::TimeSettings => sys::open("ms-settings:dateandtime"),
            Fix::RemoveDriver => winws::remove_driver(),
            Fix::RemoveServices(names) => {
                names.iter().for_each(|n| winws::remove_service(n));
                winws::remove_driver();
            }
        }
        Ok(())
    }
}

fn item(level: Level, title: impl Into<String>, detail: impl Into<String>) -> Item {
    Item { level, title: title.into(), detail: detail.into(), fix: None }
}
fn ok(title: impl Into<String>) -> Item {
    item(Level::Ok, title, "")
}
fn warn(title: impl Into<String>, detail: impl Into<String>) -> Item {
    item(Level::Warn, title, detail)
}
fn bad(title: impl Into<String>, detail: impl Into<String>) -> Item {
    item(Level::Bad, title, detail)
}
impl Item {
    fn with(mut self, fix: Fix) -> Item {
        self.fix = Some(fix);
        self
    }
}

/// Вся диагностика, сначала проблемы. app — файл программы, accepted_vpn — VPN, про который человек сказал,
/// что ZapretGUI и curl в нём в исключениях.
pub fn run(z: &Zapret, app: &Path, accepted_vpn: &str) -> Vec<Item> {
    // сетевые проверки идут одновременно с остальными и не дольше 12 секунд
    // и мимо VPN, если он включён и пускает
    let way = direct::way().filter(|d| d.works());
    let past = way.is_some();
    let checks: [fn(&Way) -> Option<Item>; 4] = [dns_check, |_| clock_check(), |_| ipv6_check(), |way| Some(quic_check("www.youtube.com", way))];
    let network = std::thread::spawn(move || {
        sys::parallel(&checks, 4, |c| {
            let (c, way) = (*c, way.clone());
            within(Duration::from_secs(12), move || c(&way))
        })
    });
    let services = winws::services();
    let mut list = service_checks(&services);
    list.push(proxy_check());
    list.push(timestamps_item(winws::tcp_timestamps()));
    list.push(if sys::processes(&["AdguardSvc.exe"]).is_empty() {
        ok(t("AdGuard не мешает", "No AdGuard conflict"))
    } else {
        bad(t("Найден AdGuard", "AdGuard found"), t("Может мешать работе Discord", "May break Discord"))
    });
    if past {
        list.push(ok(t("VPN включён, сайты проверяются мимо него", "A VPN is on, the sites are checked past it")));
    } else {
        list.extend(vpn_item(tunnel_vpn(), fake_ip(), accepted_vpn));
    }
    list.push(if has_doh(DOH_KEY) {
        ok(t("Защищённый DNS настроен", "Secure DNS is configured"))
    } else {
        warn(
            t("Защищённый DNS не настроен", "Secure DNS is not configured"),
            t(
                "Включите DNS-over-HTTPS в браузере или в параметрах Windows 11",
                "Enable DNS-over-HTTPS in your browser or in Windows 11 settings",
            ),
        )
    });
    list.extend(folder_checks(z, app, std::env::var("OneDrive").ok().as_deref()));
    if let Ok(text) = super::read_text(&hosts_file()) {
        list.push(hosts_item(&text));
    }
    if winws::driver_loaded() && winws::running().is_empty() {
        list.push(
            warn(
                t("WinDivert активен, а обход zapret не запущен", "WinDivert is active but the zapret bypass is not running"),
                t("Остался от другой программы обхода", "Left over by another bypass tool"),
            )
            .with(Fix::RemoveDriver),
        );
    }
    list.extend(network.join().unwrap_or_default().into_iter().flatten());
    list.sort_by_key(|i| std::cmp::Reverse(i.level));
    list
}

// ---------- службы ----------

pub fn service_checks(all: &[ServiceInfo]) -> Vec<Item> {
    // работающие службы, в имени или названии которых есть все слова хотя бы одного набора
    let running = |sets: &[&[&str]]| -> Vec<&str> {
        let has = |s: &str| {
            let s = s.to_lowercase();
            sets.iter().any(|words| words.iter().all(|w| s.contains(w)))
        };
        all.iter().filter(|s| s.running && (has(&s.name) || has(&s.display))).map(|s| s.name.as_str()).collect()
    };
    let mut list = Vec::new();
    list.push(if all.iter().any(|s| s.running && s.name.eq_ignore_ascii_case("BFE")) {
        ok(t("Служба Base Filtering Engine работает", "Base Filtering Engine is running"))
    } else {
        bad(
            t("Base Filtering Engine не запущена", "Base Filtering Engine is not running"),
            t("Без этой службы zapret не работает", "zapret requires this service"),
        )
    });
    let conflicts: [(&str, &[&[&str]], &str); 4] = [
        ("Killer", &[&["killer"]], t("Сетевые службы Killer конфликтуют с zapret", "Killer network services conflict with zapret")),
        (
            "Intel Connectivity",
            &[&["intel", "connectivity", "network"]],
            t("Intel Connectivity Network Service конфликтует с zapret", "Intel Connectivity Network Service conflicts with zapret"),
        ),
        ("Check Point", &[&["tracsrvwrapper"], &["epwd"]], t("Попробуйте удалить Check Point", "Try uninstalling Check Point")),
        ("SmartByte", &[&["smartbyte"]], t("Отключите SmartByte в services.msc", "Disable SmartByte in services.msc")),
    ];
    for (name, words, detail) in conflicts {
        list.push(if running(words).is_empty() {
            ok(name.to_string() + t(" не мешает", ": no conflict"))
        } else {
            bad(t("Найдено: ", "Found: ").to_string() + name, detail)
        });
    }
    let vpn = running(&[&["vpn"], &["happservice"]]);
    list.push(if vpn.is_empty() {
        ok(t("VPN не мешает", "No VPN conflict"))
    } else {
        warn(t("Найдены службы VPN", "VPN services found"), vpn.join(", ") + t(
            ". Обычно это не мешает: программа проверяет сайты мимо VPN. Если обход не работает, выключите VPN и проверьте ещё раз",
            ". Usually this is fine: the app checks sites past the VPN. If the bypass doesn't work, turn the VPN off and check again",
        ))
    });
    let other: Vec<String> =
        OTHER_BYPASS.iter().filter(|n| all.iter().any(|s| s.name.eq_ignore_ascii_case(n))).map(|n| n.to_string()).collect();
    list.push(if other.is_empty() {
        ok(t("Других программ обхода нет", "No other bypass services"))
    } else {
        bad(t("Найдены другие программы обхода", "Other bypass services found"), other.join(", ")).with(Fix::RemoveServices(other))
    });
    list
}

// ---------- настройки Windows ----------

fn proxy_check() -> Item {
    if reg_number(HKEY_CURRENT_USER, PROXY_KEY, "ProxyEnable") != Some(1) {
        return ok(t("Системный прокси не используется", "No system proxy"));
    }
    let server = reg_get(HKEY_CURRENT_USER, PROXY_KEY, "ProxyServer").unwrap_or_default();
    warn(
        t("Включён системный прокси", "System proxy is enabled"),
        server + t(" — отключите, если не пользуетесь", " — disable it if you don't use one"),
    )
    .with(Fix::ProxyOff)
}

fn timestamps_item(on: Option<bool>) -> Item {
    let title = match on {
        Some(true) => return ok(t("Метки времени TCP включены", "TCP timestamps enabled")),
        Some(false) => t("Метки времени TCP выключены", "TCP timestamps are disabled"),
        None => t("Не удалось узнать, включены ли метки времени TCP", "Could not tell whether TCP timestamps are enabled"),
    };
    warn(
        title,
        t(
            "Они нужны стратегиям zapret; zapret и сам включает их при запуске",
            "zapret strategies need them; zapret also turns them on when it starts",
        ),
    )
    .with(Fix::Timestamps)
}

fn has_doh(key: &str) -> bool {
    reg_number(HKEY_LOCAL_MACHINE, key, "DohFlags").is_some_and(|v| v > 0)
        || reg_keys(HKEY_LOCAL_MACHINE, key).iter().any(|k| has_doh(&format!(r"{key}\{k}")))
}

pub fn hosts_item(text: &str) -> Item {
    let youtube = |l: &str| {
        let l = l.trim_start().to_lowercase();
        !l.starts_with('#') && (l.contains("youtube.com") || l.contains("youtu.be"))
    };
    if text.lines().any(youtube) {
        warn(
            t("В файле hosts есть записи YouTube", "hosts file has YouTube entries"),
            t("Они могут мешать открытию YouTube", "They may break YouTube"),
        )
    } else {
        ok(t("Файл hosts в порядке", "hosts file is fine"))
    }
}

/// Список Flowseal для hosts — тот же адрес, что в service.bat.
pub const HOSTS_URL: &str = "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/refs/heads/main/.service/hosts";

/// Чем файл hosts отличается от списка Flowseal. Программа только показывает: сам файл она не меняет.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostsDiff {
    /// Строки, которых не хватает, — в том виде, в каком их вставляют в файл.
    pub lines: Vec<String>,
    /// Для чего они и сколько там сайтов.
    pub missing: Vec<(&'static str, usize)>,
    /// Сайты, у которых в файле другие адреса: старые строки надо убрать.
    pub other: Vec<String>,
}

/// Строки «адрес сайт сайт…» без комментариев; всё непохожее пропускается.
pub(super) fn hosts_entries(text: &str) -> Vec<(IpAddr, String)> {
    let host = |h: &str| h.contains('.') && h.len() < 254 && h.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    let line = |l: &str| {
        let mut words = l.split('#').next().unwrap_or_default().split_whitespace();
        let ip: Option<IpAddr> = words.next().and_then(|w| w.parse().ok());
        let names: Vec<String> = words.filter(|w| host(w)).map(str::to_ascii_lowercase).collect();
        ip.into_iter().flat_map(move |ip| names.clone().into_iter().map(move |n| (ip, n))).collect::<Vec<_>>()
    };
    text.lines().flat_map(line).collect()
}

/// mine — файл этого компьютера, list — скачанный список. Сайту хватает любого адреса из списка.
pub fn hosts_diff(mine: &str, list: &str) -> Result<HostsDiff, String> {
    let (mine, list) = (hosts_entries(mine), hosts_entries(list));
    if list.is_empty() {
        return Err(t("в списке Flowseal нет ни одной понятной строки", "Flowseal's list has no readable lines").into());
    }
    let mut d = HostsDiff::default();
    let mut seen = std::collections::HashSet::new();
    for (_, name) in &list {
        if !seen.insert(name) {
            continue;
        }
        let want: Vec<IpAddr> = list.iter().filter(|(_, n)| n == name).map(|(ip, _)| *ip).collect();
        let have: Vec<IpAddr> = mine.iter().filter(|(_, n)| n == name).map(|(ip, _)| *ip).collect();
        // Windows берёт адреса по порядку: чужой адрес мешает, даже если правильный тоже есть
        let wrong = have.iter().any(|ip| !want.contains(ip));
        if !have.is_empty() && !wrong {
            continue;
        }
        if wrong {
            d.other.push(name.clone());
        }
        if !have.iter().any(|ip| want.contains(ip)) {
            d.lines.extend(want.iter().map(|ip| format!("{ip} {name}")));
            let group = match name.as_str() {
                n if n.contains("discord") => "Discord",
                n if ["telegram", "t.me", "telesco.pe"].iter().any(|w| n.contains(w)) => "Telegram",
                _ => t("другое", "other"),
            };
            match d.missing.iter_mut().find(|(g, _)| *g == group) {
                Some((_, n)) => *n += 1,
                None => d.missing.push((group, 1)),
            }
        }
    }
    Ok(d)
}

pub fn hosts_file() -> std::path::PathBuf {
    sys::system_dir().join(r"drivers\etc\hosts")
}

/// Скачивает список и сверяет с файлом этого компьютера.
pub fn check_hosts() -> Result<HostsDiff, String> {
    let mine = match super::read_text(&hosts_file()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        r => r.map_err(|e| format!("{}{e}", t("файл hosts не читается: ", "the hosts file is unreadable: ")))?,
    };
    hosts_diff(&mine, &net::download(HOSTS_URL, "ZapretGUI", "", Duration::from_secs(15), 1_000_000)?)
}

// ---------- папка zapret ----------

pub fn folder_checks(z: &Zapret, app: &Path, onedrive: Option<&str>) -> Vec<Item> {
    let move_it = t("Перенесите, например, в C:\\zapret", "Move it, e.g. to C:\\zapret");
    let root = z.root.to_string_lossy();
    let mut list = Vec::new();
    let cyrillic = |c: char| matches!(c, 'а'..='я' | 'А'..='Я' | 'ё' | 'Ё');
    list.push(if root.contains(cyrillic) {
        warn(
            t("В пути к zapret есть кириллица", "The zapret path contains Cyrillic characters"),
            t("Если не работает — перенесите, например, в C:\\zapret", "If it doesn't work, move it, e.g. to C:\\zapret"),
        )
    } else {
        ok(t("Путь к zapret без кириллицы", "zapret path is fine"))
    });
    let inside = |dir: &str| {
        let dir = dir.trim_end_matches('\\').to_lowercase() + "\\";
        dir.len() > 1 && (root.to_lowercase() + "\\").starts_with(&dir)
    };
    list.push(if onedrive.is_some_and(inside) {
        bad(t("zapret лежит в папке OneDrive", "zapret is inside OneDrive"), move_it)
    } else {
        ok(t("zapret не в OneDrive", "zapret is not in OneDrive"))
    });
    // из этой папки служба запускается от имени SYSTEM
    list.push(match folder_acl::writable_by(&z.root, Some(app)) {
        None => ok(t("Папку zapret меняют только администраторы", "Only administrators can change the zapret folder")),
        Some(who) => bad(
            t("Папку zapret могут менять программы без прав администратора", "Programs without admin rights can change the zapret folder"),
            t("Запись есть у: ", "Write access: ").to_string()
                + &who
                + t(
                    ". Служба zapret запускается из этой папки от имени SYSTEM, поэтому вредоносная программа могла бы подменить winws или его скрипты. \
                     «Защитить» оставит запись только администраторам, как в Program Files.",
                    ". The zapret service runs from this folder as SYSTEM, so malware could replace winws or its scripts. \
                     “Protect” leaves write access to administrators only, like Program Files.",
                ),
        )
        .with(Fix::ProtectFolder),
    });
    // саму программу задачи планировщика запускают с наивысшими правами
    if let Some(who) = folder_acl::app_writable_by(app) {
        let dir = app.parent().unwrap_or(app).display();
        list.push(warn(
            t("Программу могут подменить программы без прав администратора", "Programs without admin rights could replace this app"),
            format!("{}{dir}{}{who}", t("Запись в папку ", "Write access to "), t(" есть у: ", ": "))
                + t(
                    ". Пока так, «Запуск с Windows» и подбор по расписанию не включаются. Перенесите ZapretGUI.exe в папку zapret.",
                    ". Until this is fixed, start with Windows and the scheduled test stay off. Move ZapretGUI.exe to the zapret folder.",
                ),
        ));
    }
    let driver = std::fs::read_dir(&z.bin)
        .is_ok_and(|rd| rd.flatten().any(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("sys"))));
    list.push(if driver {
        ok(t("Драйвер WinDivert на месте", "WinDivert driver present"))
    } else {
        bad(
            t("Не найден WinDivert64.sys", "WinDivert64.sys not found"),
            t("Перекачайте zapret или проверьте антивирус", "Re-download zapret or check your antivirus"),
        )
    });
    list
}

// ---------- VPN ----------

struct Adapter {
    name: String,
    description: String,
    loopback: bool,
    ipv6: Vec<std::net::Ipv6Addr>,
    /// Роутер, через который идёт интернет.
    gateway: Option<Ipv4Addr>,
    ipv4: Option<Ipv4Addr>,
    dns: Vec<Ipv4Addr>,
    /// Номер подключения в Windows.
    index: u32,
    /// Чем меньше, тем охотнее Windows пользуется этим подключением.
    metric: u32,
    kind: u32,
}

/// Настоящая сетевая карта: её адрес и DNS-серверы.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub ip: Ipv4Addr,
    pub dns: Vec<Ipv4Addr>,
}

/// Через какую сетевую карту компьютер вышел бы в интернет без VPN; None — непонятно, и лучше не гадать.
pub fn real_card() -> Option<Card> {
    // у VPN бывает и обычное название, но такие виды подключений есть только у туннелей
    let virt = |a: &Adapter| a.loopback || [IF_TYPE_PPP, IF_TYPE_TUNNEL, IF_TYPE_PROP_VIRTUAL].contains(&a.kind) || a.is_tunnel();
    let own = |a: &Adapter| a.gateway.is_some() && a.ipv4.is_some_and(|ip| !is_fake(ip));
    let best = adapters().into_iter().filter(|a| !virt(a) && own(a)).min_by_key(|a| a.metric)?;
    // DNS на самом компьютере (AdGuard Home и другие) с сетевой карты недоступен
    let dns = best.dns.into_iter().filter(|ip| !ip.is_loopback() && !ip.is_unspecified() && !is_fake(*ip)).collect();
    Some(Card { ip: best.ipv4?, dns })
}

impl Adapter {
    fn is_tunnel(&self) -> bool {
        looks_like_tunnel(&format!("{} {}", self.description, self.name))
    }
}

/// Включённые сетевые подключения.
fn adapters() -> Vec<Adapter> {
    let mut size = 32 * 1024u32;
    let mut res = Vec::new();
    for _ in 0..3 {
        let mut buf = vec![0u64; size as usize / 8 + 1];
        let first = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_INCLUDE_GATEWAYS;
        match unsafe { GetAdaptersAddresses(u32::from(AF_UNSPEC), flags, std::ptr::null(), first, &mut size) } {
            ERROR_BUFFER_OVERFLOW => continue,
            0 => {}
            _ => return res,
        }
        let mut p = first.cast_const();
        while let Some(a) = unsafe { p.as_ref() } {
            p = a.Next;
            if a.OperStatus != IfOperStatusUp {
                continue;
            }
            let v4 = |sa: *const SOCKADDR| {
                let ok = !sa.is_null() && unsafe { (*sa).sa_family } == AF_INET;
                ok.then(|| Ipv4Addr::from(unsafe { (*sa.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr }.to_ne_bytes()))
            };
            let (mut ipv4, mut ipv6) = (None, Vec::new());
            let mut u = a.FirstUnicastAddress.cast_const();
            while let Some(addr) = unsafe { u.as_ref() } {
                u = addr.Next;
                let sa = addr.Address.lpSockaddr;
                ipv4 = ipv4.or_else(|| v4(sa));
                if !sa.is_null() && unsafe { (*sa).sa_family } == AF_INET6 {
                    ipv6.push(unsafe { (*sa.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte }.into());
                }
            }
            let mut dns = Vec::new();
            let mut d = a.FirstDnsServerAddress.cast_const();
            while let Some(addr) = unsafe { d.as_ref() } {
                d = addr.Next;
                dns.extend(v4(addr.Address.lpSockaddr));
            }
            let mut gateway = None;
            let mut g = a.FirstGatewayAddress.cast_const();
            while let Some(addr) = unsafe { g.as_ref() } {
                g = addr.Next;
                gateway = gateway.or(v4(addr.Address.lpSockaddr).filter(|ip| !ip.is_unspecified()));
            }
            res.push(Adapter {
                name: unsafe { sys::from_ptr(a.FriendlyName) },
                description: unsafe { sys::from_ptr(a.Description) },
                loopback: a.IfType == IF_TYPE_SOFTWARE_LOOPBACK,
                ipv6,
                gateway,
                ipv4,
                dns,
                index: unsafe { a.Anonymous1.Anonymous.IfIndex },
                metric: a.Ipv4Metric,
                kind: a.IfType,
            });
        }
        return res;
    }
    res
}

/// Первое подключение с роутером: его название и адрес роутера.
pub fn gateway() -> Option<(String, Ipv4Addr)> {
    adapters().into_iter().filter(|a| !a.loopback).find_map(|a| Some((a.name, a.gateway?)))
}

/// Похоже ли название подключения на VPN или прокси в режиме TUN. Системные туннели Windows — не VPN.
pub fn looks_like_tunnel(text: &str) -> bool {
    let s = text.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| s.contains(w));
    if any(&["teredo", "isatap", "6to4", "ip-https", "loopback", "hyper-v", "vethernet", "virtualbox", "vmware"]) {
        return false;
    }
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let after = |i: usize, w: &str| s[i + w.len()..].chars().next();
    any(&[
        "tunnel", "tap-windows", "wintun", "wireguard", "clash", "mihomo", "sing-box", "singbox", "happ", "v2ray", "xray", "hiddify",
        "nekoray", "nekobox", "outline", "amnezia", "vpn",
    ]) || s.match_indices("tun").any(|(i, w)| !word(after(i, w)))
        || s.match_indices("tap").any(|(i, w)| !word(after(i, w)) && !word(s[..i].chars().next_back()))
        || s.match_indices("wg").any(|(i, w)| after(i, w).is_some_and(|c| c.is_ascii_digit()))
}

/// Включённый VPN или прокси в режиме TUN (FlClashX, Happ, Clash, sing-box, WireGuard…): весь трафик идёт через него,
/// и проверки показывают, что работает любая стратегия.
pub fn tunnel_vpn() -> Option<String> {
    let found = adapters().into_iter().find(|a| !a.loopback && a.is_tunnel());
    found.map(|a| a.description).or_else(|| Some(format!("{}{})", t("подставные адреса (", "fake addresses ("), fake_ip()?)))
}

/// Windows ведёт YouTube или Discord через VPN. Одного включённого VPN мало: рабочий, например, бывает только для
/// адресов своей компании.
pub fn through_vpn() -> Option<String> {
    let tunnels: Vec<Adapter> = adapters().into_iter().filter(|a| !a.loopback && a.is_tunnel()).collect();
    if tunnels.is_empty() {
        return None;
    }
    let road = |host: &str| {
        let ip = ipv4_of(host)?.into_iter().next()?;
        let mut index = 0;
        (unsafe { GetBestInterface(u32::from_ne_bytes(ip.octets()), &mut index) } == 0).then_some(index)
    };
    let used: Vec<u32> = ["www.youtube.com", "discord.com"].into_iter().filter_map(road).collect();
    tunnels.into_iter().find(|a| used.contains(&a.index)).map(|a| a.description)
}

/// VPN выдаёт подставные адреса (198.18.0.0/15, так делают Clash, FlClashX, sing-box…). DNS общий для всех программ,
/// поэтому исключения по программам тут не помогают. Ответ — «www.youtube.com → 198.18.0.34».
pub fn fake_ip() -> Option<String> {
    ["www.youtube.com", "www.google.com"].into_iter().find_map(|host| {
        let ip = ipv4_of(host)?.into_iter().find(|ip| is_fake(*ip))?;
        Some(format!("{host} → {ip}"))
    })
}

pub(super) fn is_fake(ip: Ipv4Addr) -> bool {
    matches!(ip.octets(), [198, 18 | 19, ..])
}

/// Что сделать, если VPN подменяет адреса.
pub fn fake_ip_help() -> &'static str {
    t(
        "Переключите DNS в VPN с fake-ip на режим с настоящими адресами (redir-host / real-ip) или выключите TUN на время подбора.",
        "Switch the VPN DNS from fake-ip to a mode with real addresses (redir-host / real-ip) or turn TUN off while testing.",
    )
}

pub fn vpn_item(tun: Option<String>, fake: Option<String>, accepted: &str) -> Option<Item> {
    if let Some(fake) = fake {
        return Some(warn(
            t("VPN подменяет адреса сайтов (fake-ip)", "The VPN fakes site addresses (fake-ip)"),
            fake + t(
                ". Проверки программы идут через VPN даже с исключениями по программам, поэтому плашки и подбор неверны. ",
                ". The app's checks go through the VPN even with per-app exclusions, so the cards and the test are wrong. ",
            ) + fake_ip_help(),
        ));
    }
    let tun = tun?;
    if tun == accepted {
        return Some(ok(t(
            "VPN в режиме TUN: ZapretGUI и curl в исключениях (по вашим словам)",
            "TUN-mode VPN: ZapretGUI and curl are excluded (as you said)",
        )));
    }
    Some(warn(
        t("Работает VPN или прокси в режиме TUN", "A VPN or proxy in TUN mode is running"),
        tun + t(
            ". Проверки программы идут через него, а не через zapret: плашки и подбор покажут, что работает любая стратегия. \
             Добавьте ZapretGUI.exe и curl.exe в исключения VPN (как браузер) или выключайте его на время подбора.",
            ". The app's checks go through it, not through zapret: the cards and the test will show that any strategy works. \
             Exclude ZapretGUI.exe and curl.exe in the VPN (like your browser) or turn it off while testing.",
        ),
    ))
}

// ---------- сеть ----------

fn ipv4_of(host: &str) -> Option<Vec<Ipv4Addr>> {
    let all = (host, 0).to_socket_addrs().ok()?;
    Some(all.filter_map(|a| if let IpAddr::V4(ip) = a.ip() { Some(ip) } else { None }).collect())
}

/// Часы компьютера: если они сильно ошибаются, HTTPS-сайты не открываются.
fn clock_check() -> Option<Item> {
    use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    let server = ["http://www.msftconnecttest.com/connecttest.txt", "https://www.google.com/generate_204"]
        .into_iter()
        .find_map(|url| Client::new(APP, Duration::from_secs(5)).ok()?.send("HEAD", url, "").ok()?.date())?;
    let mut now = unsafe { std::mem::zeroed() };
    unsafe { GetSystemTimeAsFileTime(&mut now) };
    let now = u64::from(now.dwHighDateTime) << 32 | u64::from(now.dwLowDateTime);
    Some(clock_item((now as f64 - server as f64) / 600_000_000.0))
}

/// diff — на сколько минут часы спешат (меньше нуля — отстают).
pub fn clock_item(diff: f64) -> Item {
    let min = diff.abs();
    if min < 5.0 {
        return ok(t("Часы компьютера точные", "The PC clock is accurate"));
    }
    let (n, unit) = match min {
        m if m < 120.0 => (m, t(" мин", " min")),
        m if m < 2880.0 => (m / 60.0, t(" ч", " h")),
        m => (m / 1440.0, t(" дн.", " days")),
    };
    let way = if diff > 0.0 { t("спешат", "ahead") } else { t("отстают", "behind") };
    bad(
        format!("{}{way}{}{:.0}{unit}", t("Часы компьютера ", "The PC clock is "), t(" на ", " by "), n),
        t(
            "Из-за этого HTTPS-сайты могут не открываться. Включите «Устанавливать время автоматически».",
            "HTTPS sites may fail because of it. Turn on “Set time automatically”.",
        ),
    )
    .with(Fix::TimeSettings)
}

/// IPv6: если он есть, но не работает, сайты открываются с долгой задержкой.
fn ipv6_check() -> Option<Item> {
    let public = |ip: &std::net::Ipv6Addr| {
        let s = ip.segments()[0];
        !(ip.is_loopback() || ip.is_unspecified() || s & 0xffc0 == 0xfe80 || s & 0xffc0 == 0xfec0 || s & 0xfe00 == 0xfc00)
    };
    if !adapters().iter().any(|a| a.ipv6.iter().any(public)) {
        return Some(ok(t("IPv6 не используется", "IPv6 is not used")));
    }
    let target = ("www.google.com", 443).to_socket_addrs().ok().and_then(|mut a| a.find(SocketAddr::is_ipv6));
    let Some(target) = target else {
        return Some(ok(t("IPv6 есть, DNS отвечает только IPv4", "IPv6 present, DNS answers IPv4 only")));
    };
    Some(if TcpStream::connect_timeout(&target, Duration::from_secs(3)).is_ok() {
        ok(t("IPv6 работает", "IPv6 works"))
    } else {
        warn(
            t("IPv6 есть, но не работает", "IPv6 is present but doesn't work"),
            t(
                "Сайты могут открываться с задержкой. Если это мешает, отключите IPv6 в свойствах сетевого подключения.",
                "Sites may open slowly. If it bothers you, turn IPv6 off in the network connection properties.",
            ),
        )
    })
}

/// QUIC (UDP 443) — по нему YouTube отдаёт видео.
fn quic_check(host: &str, way: &Way) -> Item {
    if quic_probe(host, Duration::from_secs(3), way).is_some() {
        ok(t("QUIC (UDP) до YouTube проходит", "QUIC (UDP) to YouTube works"))
    } else {
        warn(
            t("QUIC (UDP) до YouTube не проходит", "QUIC (UDP) to YouTube is blocked"),
            t(
                "Видео всё равно пойдёт по TCP, но может грузиться медленнее. Помогает другая стратегия.",
                "Video still goes over TCP but may load slower. Another strategy may help.",
            ),
        )
    }
}

/// Отправляет пакет с выдуманной версией QUIC: по правилам протокола сервер обязан ответить списком версий.
/// Ответ — время в мс; None — UDP не проходит.
pub fn quic_probe(host: &str, limit: Duration, way: &Way) -> Option<u32> {
    use std::hash::{BuildHasher, RandomState};
    let (from, ips) = match way {
        Some(d) => (d.ip(), d.lookup(host).ok()?),
        None => (Ipv4Addr::UNSPECIFIED, ipv4_of(host)?),
    };
    let ip = *ips.first()?;
    let id = RandomState::new();
    let mut pkt = [0u8; 1200]; // Initial-пакеты QUIC не короче 1200 байт
    pkt[..6].copy_from_slice(&[0xC0, 0x1A, 0x2A, 0x3A, 0x4A, 8]); // длинный заголовок, версия, которой нет, длина номера
    pkt[6..14].copy_from_slice(&id.hash_one(0).to_ne_bytes());
    pkt[14] = 8;
    pkt[15..23].copy_from_slice(&id.hash_one(1).to_ne_bytes());
    let udp = UdpSocket::bind((from, 0)).ok()?;
    udp.set_read_timeout(Some(limit)).ok()?;
    udp.connect((ip, 443)).ok()?;
    let start = Instant::now();
    udp.send(&pkt).ok()?;
    let mut buf = [0u8; 2048];
    let n = udp.recv(&mut buf).ok()?;
    // Version Negotiation: длинный заголовок и версия 0
    (n >= 7 && buf[0] & 0x80 != 0 && buf[1..5] == [0; 4]).then(|| start.elapsed().as_millis() as u32)
}

/// Подменяет ли DNS провайдера адреса YouTube: сравнить ответ системного DNS с ответом Cloudflare (DNS через HTTPS).
fn dns_check(way: &Way) -> Option<Item> {
    const HOST: &str = "www.youtube.com";
    let system = match way {
        // VPN может закрывать DNS сетевой карты: тогда судить не о чем
        Some(d) => Some(d.card_dns(HOST)?),
        None => ipv4_of(HOST),
    };
    let need_doh = system.as_ref().is_some_and(|ips| !ips.iter().any(is_google));
    let doh = if need_doh { doh_youtube() } else { Vec::new() };
    Some(dns_item(system, &doh))
}

fn doh_youtube() -> Vec<Ipv4Addr> {
    let url = "https://cloudflare-dns.com/dns-query?name=www.youtube.com&type=A";
    let text = net::download(url, APP, "Accept: application/dns-json", Duration::from_secs(5), 1 << 20).unwrap_or_default();
    parse_doh(&text)
}

pub fn parse_doh(json: &str) -> Vec<Ipv4Addr> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let answers = v["Answer"].as_array().map(Vec::as_slice).unwrap_or_default();
    answers.iter().filter_map(|a| a["data"].as_str()?.parse().ok()).collect()
}

/// У YouTube адреса Google: при любом честном DNS они из этих диапазонов.
fn is_google(ip: &Ipv4Addr) -> bool {
    matches!(
        ip.octets(),
        [142, 250 | 251, ..] | [172, 217 | 253, ..] | [216, 58 | 239, ..] | [173, 194, ..] | [74, 125, ..] | [64, 233, ..]
            | [108, 177, ..] | [209, 85, ..] | [192, 178, ..]
    )
}

/// system — ответ системного DNS (None — не ответил), doh — ответ Cloudflare.
pub fn dns_item(system: Option<Vec<Ipv4Addr>>, doh: &[Ipv4Addr]) -> Item {
    let Some(system) = system else {
        return warn(
            t("DNS не ответил про youtube.com", "DNS did not resolve youtube.com"),
            t("Проверьте подключение или DNS-сервер", "Check the connection or the DNS server"),
        );
    };
    let list = |ips: &[Ipv4Addr]| ips.iter().map(Ipv4Addr::to_string).collect::<Vec<_>>().join(", ");
    if system.iter().all(|ip| ip.octets()[0] == 0 || ip.is_loopback() || ip.is_private()) {
        return bad(
            t("DNS подменяет адрес YouTube", "DNS spoofs the YouTube address"),
            t("Системный DNS вернул ", "System DNS returned ").to_string()
                + &if system.is_empty() { "—".into() } else { list(&system) }
                + t(". Включите DNS через HTTPS в Windows или в браузере.", ". Turn on DNS over HTTPS in Windows or the browser."),
        );
    }
    if system.iter().any(|ip| is_google(ip) || doh.contains(ip)) {
        return ok(format!("{}{})", t("DNS отвечает честно (youtube.com → ", "DNS answers honestly (youtube.com → "), system[0]));
    }
    let cloudflare = doh.first().map_or(String::new(), |ip| format!("{}{ip}", t(", а Cloudflare отвечает ", ", while Cloudflare says ")));
    warn(
        t("DNS может подменять адреса", "DNS may be spoofing addresses"),
        format!("youtube.com → {}{cloudflare}", list(&system[..system.len().min(3)]))
            + t(". Если сайты не открываются, включите DNS через HTTPS.", ". If sites don't open, turn on DNS over HTTPS."),
    )
}

// ---------- Discord ----------

/// Чистит кэш всех установленных Discord (обычный, PTB, Canary, Development). close закрывает программу перед чисткой.
/// Возвращает, сколько установок нашлось.
pub fn clear_discord_cache(appdata: &Path, close: impl Fn(&str)) -> usize {
    let mut found = 0;
    for exe in ["Discord", "DiscordPTB", "DiscordCanary", "DiscordDevelopment"] {
        let dir = appdata.join(exe.to_lowercase());
        if !dir.is_dir() {
            continue;
        }
        found += 1;
        close(&format!("{exe}.exe"));
        for cache in ["Cache", "Code Cache", "GPUCache"] {
            let _ = std::fs::remove_dir_all(dir.join(cache));
        }
    }
    found
}

/// Закрывает все процессы с таким именем файла.
pub fn close_program(exe: &str) {
    sys::processes(&[exe]).into_iter().for_each(sys::kill);
}
