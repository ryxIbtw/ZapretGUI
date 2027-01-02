//! Открываются ли YouTube и Discord и с какой скоростью идёт YouTube.
use super::direct::Way;
use super::lang::t;
use super::net::{BROWSER, Client, download_by, probe, within};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const YOUTUBE: usize = 3;
pub const DISCORD: usize = 3;
/// Место сервера видео среди адресов YouTube.
pub const VIDEO: usize = 2;
const REDIRECTOR: &str = "https://redirector.googlevideo.com";
const WATCH: &str = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";
/// Три картинки разного размера (65, 180 и 80 КБ): одна слишком случайна.
const SPEED: [&str; 3] = [
    "https://i.ytimg.com/vi/dQw4w9WgXcQ/maxresdefault.jpg",
    "https://i.ytimg.com/vi/9bZkp7q19f0/maxresdefault.jpg",
    "https://i.ytimg.com/vi/kJQP7kiw5Fk/maxresdefault.jpg",
];
const MAX_BODY: usize = 4 * 1024 * 1024;

/// Сервер, с которого на самом деле идёт видео (rrN---sn-….googlevideo.com). Берётся со страницы видео.
#[derive(Default)]
struct Node {
    host: Option<String>,
    found: Option<Instant>,
    tried: Option<Instant>,
}

static NODE: Mutex<Node> = Mutex::new(Node { host: None, found: None, tried: None });

fn node() -> std::sync::MutexGuard<'static, Node> {
    NODE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Проверяемые адреса: сначала YouTube, потом Discord.
pub fn urls() -> [String; YOUTUBE + DISCORD] {
    let video = node().host.as_deref().map_or(REDIRECTOR.into(), node_url);
    [
        "https://www.youtube.com".into(),
        "https://i.ytimg.com".into(),
        video,
        "https://discord.com".into(),
        "https://gateway.discord.gg".into(),
        "https://cdn.discordapp.com".into(),
    ]
}

fn node_url(host: &str) -> String {
    format!("https://{host}/generate_204")
}

/// Имя сервера видео из текста страницы YouTube.
pub fn find_video_node(html: &str) -> Option<&str> {
    const END: &str = ".googlevideo.com";
    html.match_indices("---sn-").find_map(|(i, sep)| {
        let digits = html[..i].bytes().rev().take_while(u8::is_ascii_digit).count();
        let start = i.checked_sub(digits + 2)?;
        let name = &html[i + sep.len()..];
        let len = name.find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))?;
        let ok = html.get(start..start + 2) == Some("rr")
            && (1..=2).contains(&digits)
            && (4..=40).contains(&len)
            && name[len..].starts_with(END);
        ok.then(|| &html[start..i + sep.len() + len + END.len()])
    })
}

/// В фоне узнаёт сервер видео, если он неизвестен или устарел (раз в 6 часов; после неудачи — через 30 минут).
/// found вызывается, когда сервер сменился.
pub fn refresh_video_node(way: &Way, found: impl FnOnce(&str) + Send + 'static) {
    let fresh = |t: Option<Instant>, min: u64| t.is_some_and(|t| t.elapsed() < Duration::from_secs(min * 60));
    let mut n = node();
    if fresh(n.found, 6 * 60) || fresh(n.tried, 30) {
        return;
    }
    n.tried = Some(Instant::now());
    drop(n);
    let way = way.clone();
    std::thread::spawn(move || {
        let page = download_by(&way, WATCH, BROWSER, "Accept-Language: ru,en;q=0.8", Duration::from_secs(15), MAX_BODY);
        let Some(host) = page.ok().and_then(|p| find_video_node(&p).map(str::to_string)) else { return };
        if probe(&node_url(&host), Duration::from_secs(5), &way).is_none() {
            return;
        }
        let mut n = node();
        n.found = Some(Instant::now());
        if n.host.as_ref() != Some(&host) {
            n.host = Some(host.clone());
            drop(n);
            found(&host);
        }
    });
}

/// Проверяет адреса одновременно. Время ответа в мс, None — не открылся.
pub fn probe_all(urls: &[String], limit: Duration, way: &Way) -> Vec<Option<u32>> {
    std::thread::scope(|s| {
        let all: Vec<_> = urls.iter().map(|u| s.spawn(move || probe(u, limit, way))).collect();
        all.into_iter().map(|h| h.join().ok().flatten()).collect()
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub ms: Vec<Option<u32>>,
    /// «i.ytimg.com~» — ответил со второй попытки, «discord.com!» — не ответил и со второй.
    pub fails: String,
}

/// Проверка с перепроверкой: одиночный тайм-аут не считается сбоем.
pub fn run_checked(limit: Duration, way: &Way) -> Checked {
    check_with(&urls(), |u| probe_all(u, limit, way), Duration::from_secs(1))
}

pub fn check_with(urls: &[String], probe: impl Fn(&[String]) -> Vec<Option<u32>>, pause: Duration) -> Checked {
    let mut ms = probe(urls);
    let bad: Vec<usize> = (0..ms.len()).filter(|i| ms[*i].is_none()).collect();
    // не открылось ничего — перепроверять нечего, это не одиночный сбой
    if !bad.is_empty() && bad.len() < ms.len() {
        std::thread::sleep(pause);
        let again: Vec<String> = bad.iter().map(|i| urls[*i].clone()).collect();
        for (i, r) in bad.iter().zip(probe(&again)) {
            ms[*i] = r;
        }
    }
    let fails: Vec<String> = bad.iter().map(|i| format!("{}{}", host_of(&urls[*i]), if ms[*i].is_some() { '~' } else { '!' })).collect();
    Checked { ms, fails: fails.join(",") }
}

pub fn host_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', ':']).next().unwrap_or(rest)
}

// ---------- скорость ----------

/// Скорость для подбора, КБ/с; 0 — замер не удался. Всё идёт по одному соединению: первая картинка прогревает его,
/// остальные показывают чистую скорость. Не вышло — середина из трёх отдельных замеров.
pub fn speed_sample(way: &Way, cancelled: &(dyn Fn() -> bool + Sync)) -> f64 {
    let one = speed_one_connection(way, cancelled).unwrap_or(0.0);
    if one > 0.0 || cancelled() { one } else { speed_separate(way, cancelled) }
}

/// Скачивает картинку и возвращает её размер. Коды ошибок — неудача: страница ошибки скорости не показывает.
fn fetch(c: &Client, url: &str) -> Option<usize> {
    let mut r = c.send("GET", url, "").ok()?;
    if r.status >= 400 { None } else { r.body(MAX_BODY).ok().map(|b| b.len()) }
}

fn speed_one_connection(way: &Way, cancelled: &dyn Fn() -> bool) -> Option<f64> {
    let limit = Duration::from_secs(8);
    let mut client = Client::by(way, BROWSER, limit).ok()?;
    client.keep_alive = true;
    let mut client = Some(client);
    let mut get = |url: &'static str| -> Option<usize> {
        if cancelled() {
            return None;
        }
        let c = client.take()?;
        let (n, c) = within(limit * 2, move || fetch(&c, url).map(|n| (n, c)))?;
        client = Some(c);
        Some(n)
    };
    get(SPEED[0])?;
    let start = Instant::now();
    let total = get(SPEED[1])? + get(SPEED[2])? + get(SPEED[0])?;
    let speed = total as f64 / 1024.0 / start.elapsed().as_secs_f64().max(0.001);
    (total >= 64 * 1024).then_some(speed)
}

fn speed_separate(way: &Way, cancelled: &dyn Fn() -> bool) -> f64 {
    let limit = Duration::from_secs(8);
    let mut v = Vec::new();
    for u in SPEED {
        if cancelled() {
            return 0.0;
        }
        v.extend(speed_kbps(u, limit, way).or_else(|| speed_kbps(u, limit, way)));
    }
    v.sort_by(f64::total_cmp);
    match v[..] {
        [a, b] => (a + b) / 2.0,
        [_, b, _] => b,
        _ => 0.0,
    }
}

/// Скорость скачивания одного файла новым соединением, КБ/с.
pub fn speed_kbps(url: &str, limit: Duration, way: &Way) -> Option<f64> {
    let (url, way) = (url.to_string(), way.clone());
    let start = Instant::now();
    let n = within(limit * 2, move || fetch(&Client::by(&way, BROWSER, limit).ok()?, &url))?;
    (n >= 1024).then(|| n as f64 / 1024.0 / start.elapsed().as_secs_f64().max(0.001))
}

/// Что значит такая скорость картинок. Нужно, Мбит/с: 720p — около 3, 1080p — около 6, и запас. Больше обещать нельзя:
/// само видео провайдер может замедлять отдельно, а измерить его без ссылок из плеера YouTube не выйдет.
pub fn speed_words(kbps: f64) -> &'static str {
    let mbit = kbps * 8.0 / 1024.0;
    if mbit >= 8.0 {
        t(
            "Это быстро. Если видео всё равно останавливается, провайдер может замедлять само видео: попробуйте другую стратегию, режим YouTube WS или качество ниже",
            "That's fast. If videos still stop, your provider may be slowing the video itself: try another strategy, another YouTube WS mode or a lower quality",
        )
    } else if mbit >= 4.0 {
        t("Для 720p этого хватит, а 1080p может останавливаться", "That's enough for 720p, but 1080p may keep stopping")
    } else {
        t("Этого мало: видео будет останавливаться. Попробуйте другую стратегию или режим YouTube WS", "That's too slow: videos will keep stopping. Try another strategy or YouTube WS mode")
    }
}

/// Скорость с серверов YouTube по нескольким картинкам, КБ/с; None — не ответили.
pub fn youtube_speed(way: &Way) -> Option<f64> {
    const IDS: [&str; 6] = ["dQw4w9WgXcQ", "jNQXAC9IVRw", "9bZkp7q19f0", "kJQP7kiw5Fk", "OPf0YbXqDm0", "RgKAFK5djSk"];
    let one = |id: &str| speed_kbps(&format!("https://i.ytimg.com/vi/{id}/maxresdefault.jpg"), Duration::from_secs(8), way);
    let v: Vec<f64> = IDS.iter().filter_map(|id| one(id)).collect();
    (!v.is_empty()).then(|| v.len() as f64 / v.iter().map(|s| 1.0 / s).sum::<f64>())
}
