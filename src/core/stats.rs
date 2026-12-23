//! Статистика доступности: каждая проверка YouTube и Discord (раз в минуту) — одна строка stats.tsv.
//! Из записей строятся полосы и графики страницы «Статистика» и сводка по стратегиям.
use super::{append_line, dt::Dt, read_text};
use std::path::PathBuf;

/// Проверка раз в минуту; дольше — значит, программа не работала.
pub const MAX_GAP_SEC: i64 = 150;
/// Доля времени с перебоями, с которой час выделяется цветом: одна неудачная проверка — ещё не повод.
pub const NOTICEABLE: f64 = 0.02;

#[derive(Clone, Debug, PartialEq)]
pub struct Rec {
    pub t: Dt,
    /// Обход был включён.
    pub on: bool,
    pub strategy: String,
    pub yt: i32,
    pub yt_max: i32,
    pub dc: i32,
    pub dc_max: i32,
    /// Среднее время ответа, -1 — ни один адрес не открылся.
    pub yt_ms: i32,
    pub dc_ms: i32,
    /// Интернет вообще был.
    pub net: bool,
    /// Свои сервисы: «Twitch=120,Example=-1».
    pub extra: String,
    /// Какие адреса не ответили.
    pub fails: String,
    /// Проверка шла через VPN с подменой адресов: об обходе она ничего не говорит.
    pub vpn: bool,
}

impl Default for Rec {
    fn default() -> Self {
        Rec {
            t: Dt(0), on: false, strategy: String::new(), yt: 0, yt_max: 0, dc: 0, dc_max: 0, yt_ms: -1, dc_ms: -1,
            net: true, extra: String::new(), fails: String::new(), vpn: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    YouTube,
    Discord,
    /// Худшее из двух.
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Vpn = -1,
    NoData = 0,
    Off = 1,
    NoNet = 2,
    Works = 3,
    Partly = 4,
    Down = 5,
}

impl Kind {
    pub fn judged(self) -> bool {
        self >= Kind::Works
    }
    pub fn bad(self) -> bool {
        self > Kind::Works
    }
}

impl Rec {
    /// Запись годится, чтобы судить об обходе: он включён, интернет есть, проверка шла напрямую.
    pub fn judged(&self) -> bool {
        self.on && self.net && !self.vpn
    }

    fn services(&self) -> impl Iterator<Item = (&str, &str)> {
        self.extra.split(',').filter_map(|p| p.rsplit_once('=')).filter(|(n, _)| !n.is_empty())
    }

    /// Время ответа своего сервиса: мс, -1 — не открылся, None — его тогда не проверяли.
    pub fn service_ms(&self, name: &str) -> Option<i64> {
        self.services().filter(|(n, _)| *n == name).find_map(|(_, v)| v.parse().ok())
    }

    pub fn kind(&self, service: Service) -> Kind {
        if !self.on {
            return Kind::Off;
        }
        if self.vpn {
            return Kind::Vpn;
        }
        if !self.net {
            return Kind::NoNet;
        }
        let (ok, max) = match service {
            Service::Both => return self.kind(Service::YouTube).max(self.kind(Service::Discord)),
            Service::YouTube => (self.yt, self.yt_max),
            Service::Discord => (self.dc, self.dc_max),
        };
        match ok {
            _ if max <= 0 => Kind::NoData,
            _ if ok >= max => Kind::Works,
            _ if ok > 0 => Kind::Partly,
            _ => Kind::Down,
        }
    }

    pub fn parse(line: &str) -> Option<Rec> {
        let p: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
        if p.len() < 10 {
            return None;
        }
        let n = |i: usize| p[i].parse().unwrap_or(0);
        let s = |i: usize| p.get(i).copied().unwrap_or("").to_string();
        Some(Rec {
            t: Dt::parse_iso(p[0])?, on: p[1] == "1", strategy: s(2), yt: n(3), yt_max: n(4), dc: n(5), dc_max: n(6),
            yt_ms: n(7), dc_ms: n(8), net: p[9] == "1", extra: s(10), fails: s(11), vpn: s(12) == "1",
        })
    }

    pub fn to_line(&self) -> String {
        let tab = |s: &str| s.replace(['\t', '\r', '\n'], " ");
        let b = |v: bool| if v { "1" } else { "0" };
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            self.t.iso(), b(self.on), tab(&self.strategy), self.yt, self.yt_max, self.dc, self.dc_max, self.yt_ms,
            self.dc_ms, b(self.net), tab(&self.extra), tab(&self.fails), b(self.vpn)
        )
    }
}

/// Файл статистики. Уже прочитанное остаётся в памяти, с диска дочитываются только новые строки.
pub struct StatsFile {
    pub path: PathBuf,
    cache: Vec<Rec>,
    pos: u64,
    from: Option<Dt>,
    last_trim: Option<Dt>,
}

impl StatsFile {
    pub fn new(path: PathBuf) -> Self {
        StatsFile { path, cache: Vec::new(), pos: 0, from: None, last_trim: None }
    }

    /// Записать проверку; раз в день убираются записи старше keep_days.
    pub fn add(&mut self, r: &Rec, keep_days: i64) -> std::io::Result<()> {
        append_line(&self.path, &r.to_line())?;
        let today = Dt::now().date();
        if self.last_trim != Some(today) {
            self.last_trim = Some(today);
            self.trim(today.add_days(-keep_days))?;
        }
        Ok(())
    }

    fn trim(&mut self, cut: Dt) -> std::io::Result<()> {
        let text = read_text(&self.path)?;
        let lines: Vec<&str> = text.lines().collect();
        let first = lines.iter().position(|l| Rec::parse(l).is_some_and(|r| r.t >= cut)).unwrap_or(lines.len());
        if first > 0 {
            let rest: String = lines[first..].iter().flat_map(|l| [l, "\r\n"]).collect();
            std::fs::write(&self.path, rest)?;
            self.forget();
        }
        Ok(())
    }

    fn forget(&mut self) {
        self.cache = Vec::new();
        self.pos = 0;
        self.from = None;
    }

    /// Записи начиная с from, по времени.
    pub fn load(&mut self, from: Dt) -> Vec<Rec> {
        use std::io::{Read, Seek, SeekFrom};
        let len = std::fs::metadata(&self.path).map_or(0, |m| m.len());
        if len < self.pos || self.from.is_none_or(|f| from < f) {
            self.forget();
            self.from = Some(from);
        }
        if len > self.pos {
            let mut buf = Vec::new();
            let read = std::fs::File::open(&self.path)
                .and_then(|mut f| f.seek(SeekFrom::Start(self.pos)).and_then(|_| f.read_to_end(&mut buf)));
            // недописанная последняя строка дочитается в следующий раз
            if read.is_ok() && let Some(end) = buf.iter().rposition(|b| *b == b'\n') {
                self.pos += end as u64 + 1;
                let start = self.from.unwrap_or(from);
                let text = String::from_utf8_lossy(&buf[..=end]);
                let new = text.lines().filter_map(|l| Rec::parse(l.trim_start_matches('\u{feff}')));
                self.cache.extend(new.filter(|r| r.t >= start));
                self.cache.sort_by_key(|r| r.t);
            }
        }
        self.cache.iter().filter(|r| r.t >= from).cloned().collect()
    }

    pub fn clear(&mut self) -> std::io::Result<()> {
        self.forget();
        if self.path.exists() { std::fs::write(&self.path, "") } else { Ok(()) }
    }
}

/// Отрезок на полосе.
#[derive(Clone, Debug, PartialEq)]
pub struct Seg {
    pub from: Dt,
    pub to: Dt,
    pub kind: Kind,
    pub strategy: String,
    ms_sum: i64,
    ms_n: i64,
}

impl Seg {
    pub fn avg_ms(&self) -> Option<i64> {
        (self.ms_n > 0).then(|| self.ms_sum / self.ms_n)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ByStrategy {
    pub name: String,
    pub on_sec: f64,
    yt: Share,
    dc: Share,
    ms_sum: i64,
    ms_n: i64,
}

impl ByStrategy {
    pub fn yt_pct(&self) -> Option<f64> {
        self.yt.pct()
    }
    pub fn dc_pct(&self) -> Option<f64> {
        self.dc.pct()
    }
    pub fn avg_ms(&self) -> Option<i64> {
        (self.ms_n > 0).then(|| self.ms_sum / self.ms_n)
    }
}

/// Доля времени: всего секунд и сколько из них подходит.
#[derive(Clone, Copy, Debug, Default)]
struct Share {
    all: f64,
    hit: f64,
}

impl Share {
    fn add(&mut self, sec: f64, hit: bool) {
        self.all += sec;
        if hit {
            self.hit += sec;
        }
    }
    fn part(self) -> Option<f64> {
        (self.all > 0.0).then(|| self.hit / self.all)
    }
    fn pct(self) -> Option<f64> {
        (self.all > 0.0).then(|| 100.0 * self.hit / self.all)
    }
}

/// Записи за выбранное время. now — чтобы последняя запись не уходила в будущее.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub recs: &'a [Rec],
    pub from: Dt,
    pub to: Dt,
    pub now: Dt,
}

impl<'a> View<'a> {
    /// Каждая запись и время, которое она покрывает: до следующей проверки, но не дольше MAX_GAP_SEC.
    fn spans(self) -> impl Iterator<Item = (&'a Rec, Dt, Dt, f64)> {
        self.recs.iter().enumerate().filter_map(move |(i, r)| {
            let a = r.t.max(self.from);
            let mut b = r.t.add_secs(MAX_GAP_SEC).min(self.to).min(self.now);
            if let Some(next) = self.recs.get(i + 1) {
                b = b.min(next.t);
            }
            (b > a).then(|| (r, a, b, b.since(a)))
        })
    }

    fn segs(self, of: impl Fn(&Rec) -> (Kind, &str, i32), split_by_strategy: bool) -> Vec<Seg> {
        let mut segs: Vec<Seg> = Vec::new();
        for (r, a, b, _) in self.spans() {
            let (kind, strategy, ms) = of(r);
            let same = segs.last().is_some_and(|l| {
                l.kind == kind && a.since(l.to).abs() < 1.0 && (!split_by_strategy || l.strategy == strategy)
            });
            if !same {
                segs.push(Seg { from: a, to: b, kind, strategy: strategy.into(), ms_sum: 0, ms_n: 0 });
            }
            let last = segs.last_mut().unwrap();
            last.to = b;
            if ms >= 0 && kind.judged() {
                last.ms_sum += i64::from(ms);
                last.ms_n += 1;
            }
        }
        segs
    }

    pub fn segments(self, service: Service) -> Vec<Seg> {
        self.segs(
            |r| {
                let ms = match service {
                    Service::YouTube => r.yt_ms,
                    Service::Discord => r.dc_ms,
                    Service::Both => -1,
                };
                (r.kind(service), if r.on { &r.strategy } else { "" }, ms)
            },
            false,
        )
    }

    /// Полоса «Стратегия»: Works — обход включён.
    pub fn strategy_segments(self) -> Vec<Seg> {
        self.segs(|r| if r.on { (Kind::Works, &r.strategy, -1) } else { (Kind::Off, "", -1) }, true)
    }

    /// Процент времени, когда сервис работал полностью; None — нет данных.
    pub fn up_pct(self, service: Service) -> Option<f64> {
        let mut s = Share::default();
        for (r, _, _, sec) in self.spans() {
            let k = r.kind(service);
            if k.judged() {
                s.add(sec, k == Kind::Works);
            }
        }
        s.pct()
    }

    /// Перебои: рядом меньше 10 минут — один перебой.
    pub fn outages(self, service: Service) -> Vec<Seg> {
        let mut res: Vec<Seg> = Vec::new();
        for s in self.segments(service).into_iter().filter(|s| s.kind.bad()) {
            match res.last_mut() {
                Some(l) if s.from.since(l.to) < 600.0 => {
                    l.to = s.to;
                    l.kind = l.kind.max(s.kind);
                }
                _ => res.push(s),
            }
        }
        res
    }

    /// Средний пинг (YouTube и Discord вместе) по равным отрезкам времени.
    pub fn ping_series(self, buckets: usize) -> Vec<Option<f64>> {
        let mut acc = vec![(0.0, 0u32); buckets];
        let span = self.to.since(self.from).max(1.0);
        for r in self.recs.iter().filter(|r| r.t >= self.from && r.t < self.to && r.judged()) {
            let b = (r.t.since(self.from) / span * buckets as f64) as usize;
            if let Some(slot) = acc.get_mut(b) {
                for ms in [r.yt_ms, r.dc_ms].into_iter().filter(|m| *m >= 0) {
                    slot.0 += f64::from(ms);
                    slot.1 += 1;
                }
            }
        }
        acc.into_iter().map(|(sum, n)| (n > 0).then(|| sum / f64::from(n))).collect()
    }

    /// Доля времени с перебоями «день недели × час»; [0] — понедельник.
    pub fn fail_by_weekday_hour(self) -> [[Option<f64>; 24]; 7] {
        let mut acc = [[Share::default(); 24]; 7];
        self.each_judged(|a, sec, bad| acc[a.weekday()][a.hour()].add(sec, bad));
        acc.map(|d| d.map(Share::part))
    }

    /// Доля времени с перебоями по часам суток.
    pub fn fail_by_hour(self) -> [Option<f64>; 24] {
        let mut acc = [Share::default(); 24];
        self.each_judged(|a, sec, bad| acc[a.hour()].add(sec, bad));
        acc.map(Share::part)
    }

    fn each_judged(self, mut f: impl FnMut(Dt, f64, bool)) {
        for (r, a, _, sec) in self.spans() {
            let k = r.kind(Service::Both);
            if k.judged() {
                f(a, sec, k.bad());
            }
        }
    }

    /// Процент времени без перебоев по дням для каждой стратегии; меньше 10 минут за день — мало данных.
    pub fn up_by_day_per_strategy(self) -> Vec<(String, Vec<Option<f64>>)> {
        let days = (self.to.since(self.from) / 86_400.0).round() as usize;
        let mut res: Vec<(String, Vec<Share>)> = Vec::new();
        for (r, a, _, sec) in self.spans() {
            let k = r.kind(Service::Both);
            let d = (a.date().since(self.from.date()) / 86_400.0) as usize;
            if !k.judged() || r.strategy.is_empty() || d >= days {
                continue;
            }
            let i = res.iter().position(|(n, _)| *n == r.strategy).unwrap_or_else(|| {
                res.push((r.strategy.clone(), vec![Share::default(); days]));
                res.len() - 1
            });
            res[i].1[d].add(sec, k == Kind::Works);
        }
        res.into_iter().map(|(n, v)| (n, v.into_iter().map(|s| if s.all > 600.0 { s.pct() } else { None }).collect())).collect()
    }

    /// Процент времени, когда свой сервис открывался.
    pub fn service_up_pct(self, name: &str) -> Option<f64> {
        let mut s = Share::default();
        for (r, _, _, sec) in self.spans().filter(|x| x.0.judged()) {
            if let Some(ms) = r.service_ms(name) {
                s.add(sec, ms >= 0);
            }
        }
        s.pct()
    }

    /// Сводка по стратегиям, от самой долгой.
    pub fn by_strategy(self) -> Vec<ByStrategy> {
        let mut res: Vec<ByStrategy> = Vec::new();
        for (r, _, _, sec) in self.spans().filter(|x| x.0.on && !x.0.strategy.is_empty()) {
            let i = res.iter().position(|s| s.name == r.strategy).unwrap_or_else(|| {
                res.push(ByStrategy { name: r.strategy.clone(), ..Default::default() });
                res.len() - 1
            });
            let st = &mut res[i];
            st.on_sec += sec;
            if !r.judged() {
                continue;
            }
            if r.yt_max > 0 {
                st.yt.add(sec, r.yt >= r.yt_max);
            }
            if r.dc_max > 0 {
                st.dc.add(sec, r.dc >= r.dc_max);
            }
            for ms in [r.yt_ms, r.dc_ms].into_iter().filter(|m| *m >= 0) {
                st.ms_sum += i64::from(ms);
                st.ms_n += 1;
            }
        }
        res.sort_by(|a, b| b.on_sec.total_cmp(&a.on_sec));
        res
    }
}

/// Имена своих сервисов, которые встречаются в записях.
pub fn service_names(recs: &[Rec]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (n, _) in recs.iter().flat_map(Rec::services) {
        if !names.iter().any(|x| x == n) {
            names.push(n.into());
        }
    }
    names
}

/// Хватает ли записей для сравнения недель: хотя бы три разных дня.
pub fn enough_to_compare(recs: &[Rec]) -> bool {
    let days: std::collections::HashSet<Dt> = recs.iter().filter(|r| r.judged()).map(|r| r.t.date()).collect();
    days.len() >= 3
}

/// Записи в CSV для Excel.
pub fn csv(recs: &[Rec]) -> String {
    let mut s = String::from("\u{feff}time;bypass_on;strategy;youtube_ok;youtube_total;discord_ok;discord_total;youtube_ms;discord_ms;internet;own_services;failed_hosts;via_vpn\r\n");
    for r in recs {
        s += &format!(
            "{};{};{};{};{};{};{};{};{};{};{};{};{}\r\n",
            r.t.iso(), r.on as u8, r.strategy.replace(';', ","), r.yt, r.yt_max, r.dc, r.dc_max, r.yt_ms, r.dc_ms,
            r.net as u8, r.extra.replace(';', " "), r.fails, r.vpn as u8
        );
    }
    s
}
