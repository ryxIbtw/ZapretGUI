//! Подбор стратегии: результат проверки одной стратегии, порядок «от лучшей» и история подборов.
use super::dt::Dt;
use super::lang::{self, t};
use super::read_text;
use std::cmp::Reverse;
use std::path::Path;

/// Проверок YouTube (и столько же Discord) в старом подборе (до 2.1).
pub const OLD_EACH: i32 = 3 * 3;
const OLD_MAX: f64 = OLD_EACH as f64 * 2.0;
/// Разница в скорости меньше чем в полтора раза — это шум замера, а не разница стратегий.
pub const SPEED_MARGIN: f64 = 1.5;
/// Сколько подборов хранится в истории.
pub const KEEP: usize = 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PickResult {
    pub name: String,
    /// Стратегия не запустилась.
    pub failed: bool,
    /// "std" — HTTP и пинг, "dpi" — обрыв 16–20 КБ, "" — подбор старых версий программы.
    pub mode: String,
    pub ok: i32,
    pub err: i32,
    pub unsup: i32,
    pub ping_ok: i32,
    pub ping_fail: i32,
    pub blocked: i32,
    pub total: i32,
    /// Прошедшие проверки YouTube и Discord: в старом подборе (до 2.1) из OLD_EACH, в новом — из yt_max и dc_max.
    pub yt_ok: i32,
    pub dc_ok: i32,
    /// Сколько у YouTube и Discord было проверок. Нули — в списке нет таких сайтов, режим DPI или подбор до версии 4.5.
    pub yt_max: i32,
    pub dc_max: i32,
    // старый подбор (до 2.1) — нужен только для чтения истории
    pub rounds: i32,
    pub samples: i32,
    pub total_ms: i64,
    pub speed_kbps: f64,
    /// Строки проверок по каждому сайту, для отчёта. В истории не хранятся.
    pub details: Vec<String>,
}

impl PickResult {
    pub fn is_new(&self) -> bool {
        !self.mode.is_empty()
    }

    /// Доля успешных проверок, -1 — не запустилась.
    pub fn ratio(&self) -> f64 {
        if self.failed {
            -1.0
        } else if self.is_new() {
            if self.total > 0 { f64::from(self.ok) / f64::from(self.total) } else { 0.0 }
        } else {
            f64::from(self.yt_ok + self.dc_ok) / OLD_MAX
        }
    }

    /// YouTube и Discord посчитаны отдельно от остальных сайтов.
    pub fn split(&self) -> bool {
        self.is_new() && self.yt_max + self.dc_max > 0
    }

    /// Открылось то, ради чего нужен обход. Google и Cloudflare не в счёт: они открываются и без него.
    pub fn works(&self) -> bool {
        !self.failed && if self.is_new() && !self.split() { self.ok > 0 } else { self.yt_ok + self.dc_ok > 0 }
    }

    /// YouTube и Discord открываются: прошла хотя бы половина проверок. Нет, если они не посчитаны отдельно.
    pub fn both(&self) -> [bool; 2] {
        [(self.yt_ok, self.yt_max), (self.dc_ok, self.dc_max)].map(|(ok, max)| self.split() && max > 0 && ok * 2 >= max)
    }

    /// Сколько из них открывается.
    pub fn opened(&self) -> usize {
        self.both().iter().filter(|on| **on).count()
    }

    /// «YouTube 11/12, Discord 12/12», а если они не посчитаны отдельно — «успешно 35/36».
    pub fn score(&self) -> String {
        if !self.split() {
            return format!("{}{}/{}", t("успешно ", "passed "), self.ok, self.total);
        }
        let one = |name: &str, ok: i32, max: i32| (max > 0).then(|| format!("{name} {ok}/{max}"));
        let both = [one("YouTube", self.yt_ok, self.yt_max), one("Discord", self.dc_ok, self.dc_max)];
        both.into_iter().flatten().collect::<Vec<_>>().join(", ")
    }

    /// 2 — прошла все проверки, 1 — частично, 0 — не работала.
    pub fn level(&self) -> i32 {
        if self.ratio() >= 0.999 { 2 } else { self.works() as i32 }
    }

    fn avg_ms(&self) -> f64 {
        if self.samples > 0 { self.total_ms as f64 / f64::from(self.samples) } else { f64::MAX }
    }

    /// Тот же результат проверок без учёта скорости — «наравне».
    pub fn same_score(&self, b: &PickResult) -> bool {
        !self.failed && !b.failed && self.is_new() && b.is_new()
            && (self.ok, self.yt_ok, self.dc_ok, self.ping_ok, self.blocked) == (b.ok, b.yt_ok, b.dc_ok, b.ping_ok, b.blocked)
    }
}

/// Как у Flowseal: больше успешных проверок, при равенстве — больше ответов на пинг, потом заметно более быстрая. Но сначала
/// те, с которыми открываются и YouTube, и Discord, потом — только что-то одно: обход нужен ради обоих.
/// Близкие по скорости остаются в порядке списка, неудачный замер — в конце равных.
///
/// preferred — стратегия до подбора. Если у неё столько же успешных проверок, сколько у первой, первой идёт она:
/// менять рабочую на равную незачем. Пинг здесь не сравнивается: он не проходит через zapret.
pub fn rank(list: &[PickResult], preferred: Option<&str>) -> Vec<PickResult> {
    let mut res = rank_core(list);
    if let Some(name) = preferred
        && res.first().is_some_and(PickResult::is_new)
        && let Some(i) = res.iter().position(|r| r.name == name)
        && !res[i].failed
        && (res[i].ok, res[i].works(), res[i].opened()) == (res[0].ok, res[0].works(), res[0].opened())
    {
        let p = res.remove(i);
        res.insert(0, p);
    }
    res
}

fn rank_core(list: &[PickResult]) -> Vec<PickResult> {
    let mut all: Vec<(usize, &PickResult)> = list.iter().enumerate().collect();
    if !list.iter().any(PickResult::is_new) {
        let key = |r: &PickResult| (r.ratio() * 1000.0).round_ties_even();
        all.sort_by(|(_, a), (_, b)| {
            key(b).total_cmp(&key(a)).then(b.speed_kbps.total_cmp(&a.speed_kbps)).then(a.avg_ms().total_cmp(&b.avg_ms()))
        });
        return all.into_iter().map(|(_, r)| r.clone()).collect();
    }
    let score = |r: &PickResult| (r.failed, !r.works(), Reverse(r.opened()), Reverse(r.ok), Reverse(r.ping_ok));
    all.sort_by(|(_, a), (_, b)| score(a).cmp(&score(b)).then(b.speed_kbps.total_cmp(&a.speed_kbps)));
    let mut res = Vec::with_capacity(all.len());
    for equal in all.chunk_by(|(_, a), (_, b)| score(a) == score(b)) {
        let mut rest = equal;
        while let Some((_, first)) = rest.first() {
            let top = first.speed_kbps;
            let close = |r: &PickResult| top <= 0.0 || r.speed_kbps > 0.0 && r.speed_kbps * SPEED_MARGIN >= top;
            let n = rest.iter().take_while(|(_, r)| close(r)).count();
            let mut group = rest[..n].to_vec();
            group.sort_by_key(|(i, _)| *i);
            res.extend(group.into_iter().map(|(_, r)| r.clone()));
            rest = &rest[n..];
        }
    }
    res
}

pub fn format_speed(kbps: f64) -> String {
    if kbps <= 0.0 {
        "—".into()
    } else if kbps >= 1024.0 {
        let v = format!("{:.1}", kbps / 1024.0);
        if lang::is_en() { v + " MB/s" } else { v.replace('.', ",") + " МБ/с" }
    } else {
        format!("{}{}", kbps as i64, lang::t(" КБ/с", " KB/s"))
    }
}

/// Один подбор. when — дата в том виде, в каком она записана в файле.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub when: String,
    pub results: Vec<PickResult>,
}

impl Run {
    /// Когда был подбор, по часам того места.
    pub fn time(&self) -> Option<Dt> {
        Dt::parse_iso(&self.when.get(..19)?.replace('T', " "))
    }
}

/// Дата в том виде, в каком её пишет и читает версия на C#: «2026-12-07T23:04:44.4860000+03:00».
pub fn when_text(at: Dt) -> String {
    format!("{}.{:03}0000{}", at.iso().replace(' ', "T"), at.0.rem_euclid(1000), super::dt::zone())
}

pub fn load_history(path: &Path) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for line in read_text(path).unwrap_or_default().lines() {
        let p: Vec<&str> = line.split('\t').collect();
        let Some(r) = parse_result(&p) else { continue };
        if runs.last().is_none_or(|l| l.when != p[0]) {
            runs.push(Run { when: p[0].into(), results: Vec::new() });
        }
        runs.last_mut().unwrap().results.push(r);
    }
    runs
}

fn parse_result(p: &[&str]) -> Option<PickResult> {
    if p.len() < 9 {
        return None;
    }
    let n = |i: usize| p[i].parse::<i32>().ok();
    let mut r = PickResult {
        name: p[1].into(), failed: p[2] == "1", yt_ok: n(3)?, dc_ok: n(4)?, rounds: n(5)?, samples: n(6)?,
        total_ms: p[7].parse().ok()?, speed_kbps: p[8].parse().ok()?, ..Default::default()
    };
    if p.len() >= 17 && !p[9].is_empty() {
        r.mode = p[9].into();
        (r.ok, r.err, r.unsup) = (n(10)?, n(11)?, n(12)?);
        (r.ping_ok, r.ping_fail, r.blocked, r.total) = (n(13)?, n(14)?, n(15)?, n(16)?);
        if p.len() >= 19 {
            (r.yt_max, r.dc_max) = (n(17)?, n(18)?); // с версии 4.5; прежние версии эти столбцы не читают
        }
    }
    Some(r)
}

/// Добавляет подбор в историю; остаются последние KEEP.
pub fn save_history(path: &Path, run: Run) -> std::io::Result<()> {
    let mut runs = load_history(path);
    runs.push(run);
    let mut s = String::new();
    for run in &runs[runs.len().saturating_sub(KEEP)..] {
        for r in &run.results {
            let speed = format!("{:.1}", r.speed_kbps);
            s += &format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\r\n",
                run.when, r.name.replace('\t', " "), r.failed as u8, r.yt_ok, r.dc_ok, r.rounds, r.samples, r.total_ms,
                speed.trim_end_matches(".0"), r.mode, r.ok, r.err, r.unsup, r.ping_ok, r.ping_fail, r.blocked, r.total,
                r.yt_max, r.dc_max
            );
        }
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, s)
}

/// Уровни стратегии в прошлых подборах, от старых к новым; None — в том подборе её не было.
pub fn levels_for(name: &str, past: &[Run], max: usize) -> Vec<Option<i32>> {
    past[past.len().saturating_sub(max)..]
        .iter()
        .map(|run| run.results.iter().find(|r| r.name == name).map(PickResult::level))
        .collect()
}
