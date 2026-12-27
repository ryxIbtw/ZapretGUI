//! Пользовательские списки lists\*-user.txt: чтение, запись и проверка введённых доменов и IP.
//! Комментарии и заглушки сохраняются как были — service.bat не любит пустые файлы.
use super::read_text;
use std::collections::HashSet;
use std::path::Path;
use windows_sys::Win32::Globalization::IdnToAscii;

pub const IPSET_PLACEHOLDER: &str = "203.0.113.113/32";
pub const DOMAIN_PLACEHOLDER: &str = "domain.example.abc";

pub fn is_placeholder(s: &str) -> bool {
    s.eq_ignore_ascii_case(DOMAIN_PLACEHOLDER) || s == IPSET_PLACEHOLDER
}

#[derive(Default, Debug)]
pub struct UserList {
    /// Комментарии и заглушки.
    pub keep: Vec<String>,
    /// Записи без повторов.
    pub items: Vec<String>,
}

#[derive(Default, Debug)]
pub struct AddResult {
    pub added: usize,
    pub dup: usize,
    pub bad: Vec<String>,
}

fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl UserList {
    /// Нет файла — пустой список; файл есть, но не читается — ошибка (иначе запись стёрла бы его содержимое).
    pub fn load(path: &Path) -> std::io::Result<UserList> {
        let mut list = UserList::default();
        let text = match read_text(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(list),
            r => r?,
        };
        let mut seen = HashSet::new();
        for t in text.lines().map(str::trim).filter(|t| !t.is_empty()) {
            if t.starts_with('#') || is_placeholder(t) {
                list.keep.push(t.into());
            } else if seen.insert(t.to_lowercase()) {
                list.items.push(t.into());
            }
        }
        Ok(list)
    }

    pub fn write(&self, path: &Path, ip: bool) -> std::io::Result<()> {
        let mut lines: Vec<&str> = self.keep.iter().chain(&self.items).map(String::as_str).collect();
        // файл не должен остаться пустым: если записей нет, остаётся заглушка
        if lines.iter().all(|l| l.starts_with('#')) {
            lines.push(if ip { IPSET_PLACEHOLDER } else { DOMAIN_PLACEHOLDER });
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(path, lines.join("\r\n") + "\r\n")
    }

    /// Добавляет записи из строки ввода (через пробел, запятую, точку с запятой).
    pub fn add_from(&mut self, input: &str, ip: bool) -> AddResult {
        let mut res = AddResult::default();
        for part in parts(input) {
            match normalize(part, ip) {
                Err(problem) => res.bad.push(problem),
                Ok(v) if self.items.iter().any(|i| same(i, &v)) => res.dup += 1,
                Ok(v) => {
                    self.items.push(v);
                    res.added += 1;
                }
            }
        }
        res
    }
}

/// Сайты, которые обход не трогает. В zapret они сильнее всех остальных списков.
pub struct Excluded(HashSet<String>);

impl Excluded {
    /// Нет файла или не читается — считаем, что исключений нет: это только для подсказки.
    pub fn load(path: &Path) -> Excluded {
        let text = read_text(path).unwrap_or_default();
        let lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !is_placeholder(l));
        Excluded(lines.map(str::to_lowercase).collect())
    }

    /// Запись действует и на поддомены; с «^» впереди — только на сам сайт.
    pub fn has(&self, host: &str) -> bool {
        let host = host.to_lowercase();
        self.0.contains(&format!("^{host}"))
            || std::iter::successors(Some(host.as_str()), |h| h.split_once('.').map(|(_, up)| up)).any(|h| self.0.contains(h))
    }
}

/// Записи из строки ввода: через пробел, запятую, точку с запятой.
fn parts(input: &str) -> impl Iterator<Item = &str> {
    input.split(|c: char| c.is_whitespace() || c == ',' || c == ';').filter(|p| !p.is_empty())
}

/// Все домены из строки ввода в том виде, в каком они попадают в список.
pub fn domains_in(input: &str) -> Vec<String> {
    parts(input).filter_map(|p| normalize(p, false).ok()).collect()
}

/// Приводит ввод к виду, который понимает zapret: без http://, пути и порта; кириллические домены — в punycode.
/// Err — не похоже на домен или IP (что именно не подошло).
pub fn normalize(s: &str, ip: bool) -> Result<String, String> {
    let s = s.trim().trim_matches(['"', '\'']);
    if ip { normalize_ip(s).ok_or_else(|| s.to_string()) } else { normalize_domain(s) }
}

/// Введённый человеком адрес: полный (без указания схемы — https) и имя сайта. None — не похоже на сайт.
pub fn site_url(s: &str) -> Option<(String, String)> {
    let s = s.trim().trim_matches('"');
    if s.contains(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '"' | '|' | ';' | '<' | '>')) {
        return None;
    }
    let (scheme, rest) = s.split_once("://").unwrap_or(("https", s));
    let scheme = scheme.to_ascii_lowercase();
    let (at, tail) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let host = normalize(at, false).ok().filter(|_| matches!(scheme.as_str(), "http" | "https"))?;
    let port = at.rsplit_once(':').map(|(_, p)| p).filter(|p| p.parse::<u16>().is_ok()).map_or(String::new(), |p| format!(":{p}"));
    Some((format!("{scheme}://{host}{port}{tail}"), host))
}

fn normalize_ip(s: &str) -> Option<String> {
    let (addr, prefix) = match s.split_once('/') {
        Some((a, p)) => (a, Some(p)),
        None => (s, None),
    };
    let addr: std::net::IpAddr = addr.parse().ok()?;
    match prefix {
        None => Some(addr.to_string()),
        Some(p) => {
            let bits: u32 = p.parse().ok()?;
            (bits <= if addr.is_ipv6() { 128 } else { 32 }).then(|| format!("{addr}/{bits}"))
        }
    }
}

fn normalize_domain(s: &str) -> Result<String, String> {
    let lower = s.to_lowercase();
    let mut s = lower.as_str();
    if let Some((scheme, rest)) = s.split_once("://")
        && !scheme.is_empty()
        && scheme.bytes().all(|b| b.is_ascii_lowercase())
    {
        s = rest;
    }
    s = s.split(['/', '?', '#']).next().unwrap_or("");
    s = s.rsplit('@').next().unwrap_or("");
    s = s.split(':').next().unwrap_or("");
    s = s.trim_matches('.');
    s = s.strip_prefix("*.").unwrap_or(s);
    match to_ascii(s) {
        Some(a) if is_domain(&a) => Ok(a),
        Some(a) => Err(a),
        None => Err(s.into()),
    }
}

fn is_domain(s: &str) -> bool {
    let word = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
    let Some((head, tld)) = s.rsplit_once('.') else { return false };
    tld.len() >= 2
        && tld.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && head.split('.').all(|l| {
            let b = l.as_bytes();
            !b.is_empty() && word(b[0]) && word(b[b.len() - 1]) && b.iter().all(|c| word(*c) || *c == b'-')
        })
}

/// Кириллица и другие буквы — в вид xn--…, как это делает Windows.
pub(crate) fn to_ascii(s: &str) -> Option<String> {
    if s.is_ascii() {
        // метка домена — не длиннее 63 знаков
        return (!s.is_empty() && s.len() <= 255 && s.split('.').all(|l| (1..=63).contains(&l.len()))).then(|| s.into());
    }
    let src: Vec<u16> = s.encode_utf16().collect();
    let mut out = [0u16; 256];
    let n = unsafe { IdnToAscii(0, src.as_ptr(), src.len() as i32, out.as_mut_ptr(), out.len() as i32) };
    (n > 0).then(|| String::from_utf16_lossy(&out[..n as usize]).to_lowercase())
}
