//! Слова и подписи страницы «Статистика».
use super::dt::Dt;
use super::lang::{is_en, t};
use super::stats::{Kind, Rec, Seg, Service, View, enough_to_compare};
use crate::tf;

/// Начало вкладки: 0 — сегодня, 1 — неделя, 2 — всё, что хранится.
pub fn range_from(range: i32, keep: i64, today: Dt) -> Dt {
    today.add_days(match range {
        0 => 0,
        1 => -6,
        _ => 1 - keep,
    })
}

/// Название третьей вкладки; None — при сроке 7 дней она то же самое, что «Неделя».
pub fn all_label(keep: i64) -> Option<&'static str> {
    match keep {
        30 => Some(t("Месяц", "Month")),
        90 => Some(t("90 дней", "90 days")),
        _ => None,
    }
}

pub fn long(sec: f64) -> String {
    let m = (sec / 60.0).round() as i64;
    match (m / 1440, m / 60 % 24, m % 60) {
        (0, 0, 0) => t("<1 мин", "<1 min").into(),
        (0, 0, m) => tf!("{m} мин", "{m} min"),
        (0, h, 0) => tf!("{h} ч", "{h} h"),
        (0, h, m) => tf!("{h} ч {m} мин", "{h} h {m} min"),
        (d, h, _) => tf!("{d} д {h} ч", "{d} d {h} h"),
    }
}

/// 99,7% — это ещё не «100%».
pub fn pct(v: Option<f64>) -> String {
    v.map_or("—".into(), |v| format!("{}%", if v > 99.0 && v < 100.0 { 99.0 } else { v.round() }))
}

/// Цвет процента: 1 — нет данных, 3 — хорошо, 4 — так себе, 5 — плохо.
pub fn pct_tone(v: Option<f64>) -> i32 {
    v.map_or(1, |v| if v >= 95.0 { 3 } else if v >= 70.0 { 4 } else { 5 })
}

/// Доля времени с перебоями.
pub fn share(v: Option<f64>) -> String {
    match v {
        None => t("нет данных", "no data").into(),
        Some(0.0) => t("без перебоев", "no problems").into(),
        Some(v) if v < 0.01 => t("перебои меньше 1% времени", "problems under 1% of the time").into(),
        Some(v) => {
            let n = (v * 100.0).round();
            tf!("перебои {n}% времени", "problems {n}% of the time")
        }
    }
}

fn hm(at: Dt) -> String {
    at.ru()[11..16].into()
}

/// «23.12 10:03»; без дня — «10:03».
fn moment(at: Dt, day: bool) -> String {
    if day { format!("{} {}", &at.ru()[..5], hm(at)) } else { hm(at) }
}

/// Подсказка к отрезку полосы.
pub fn segment(s: &Seg, strategy: bool, day: bool) -> String {
    let when = format!("{} – {}", moment(s.from, day), moment(s.to, day && s.to.date() != s.from.date()));
    if strategy {
        return format!("{when}\n{}", s.strategy);
    }
    let what = match s.kind {
        Kind::Vpn => t("проверка шла через VPN — не считается", "checked through a VPN — not counted"),
        Kind::NoData => t("нет данных", "no data"),
        Kind::Off => t("обход выключен", "bypass off"),
        Kind::NoNet => t("нет интернета", "no internet"),
        Kind::Works => t("работает", "working"),
        Kind::Partly => t("работает частично", "partly working"),
        Kind::Down => t("не открывается", "unreachable"),
    };
    let ms = s.avg_ms().map(|m| tf!("  ·  {m} мс", "  ·  {m} ms")).unwrap_or_default();
    format!("{when}\n{what}{ms}")
}

/// Когда был сбой: сегодняшний — без даты.
pub fn outage(s: &Seg, today: Dt) -> String {
    format!("{} – {}", moment(s.from, s.from.date() != today), hm(s.to))
}

pub fn weekday(d: usize) -> &'static str {
    let ru = ["Понедельник", "Вторник", "Среда", "Четверг", "Пятница", "Суббота", "Воскресенье"];
    let en = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
    if is_en() { en[d % 7] } else { ru[d % 7] }
}

/// Подписи под полосами: место от 0 до 1 и текст.
pub fn axis(range: i32, from: Dt, to: Dt) -> Vec<(f64, String)> {
    if range == 0 {
        return (0..=8).map(|i| (f64::from(i) / 8.0, format!("{:02}:00", i * 3))).collect();
    }
    let days = (to.since(from) / 86_400.0).round() as i64;
    let short = |d: Dt| {
        let ru = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"][d.weekday()];
        format!("{} {}", if is_en() { &weekday(d.weekday())[..3] } else { ru }, d.parts().2)
    };
    (0..days)
        .filter(|i| range == 1 || (days - i) % 5 == 1)
        .map(|i| {
            let d = from.add_days(i);
            ((i as f64 + 0.5) / days as f64, if range == 1 { short(d) } else { d.ru()[..5].into() })
        })
        .collect()
}

/// Сравнение с прошлой неделей и цвет; before — записи прошлой недели и позже. None — сравнивать не с чем.
pub fn week(v: View, before: &[Rec]) -> Option<(String, i32)> {
    let prev: Vec<Rec> = before.iter().filter(|r| r.t < v.from).cloned().collect();
    let p = View { recs: &prev, from: v.from.add_days(-7), to: v.from, now: v.now };
    let (was_yt, yt) = (p.up_pct(Service::YouTube)?, v.up_pct(Service::YouTube)?);
    if !enough_to_compare(&prev) {
        return None;
    }
    let was_dc = p.up_pct(Service::Discord);
    let dy = (yt - was_yt).round() as i64;
    let dd = was_dc.zip(v.up_pct(Service::Discord)).map(|(was, now)| (now - was).round() as i64);
    let diff = |d: i64| if d == 0 { t("так же", "same").into() } else { format!("{d:+}%") };
    let mut s = tf!("По сравнению с прошлой неделей: YouTube {}", "Compared to last week: YouTube {}", diff(dy));
    s += &dd.map(|d| format!(", Discord {}", diff(d))).unwrap_or_default();
    let was = pct(Some(was_yt)) + &was_dc.map(|d| format!(" / {}", pct(Some(d)))).unwrap_or_default();
    s += &tf!(" (было {was})", " (was {was})");
    let d = dd.unwrap_or(0);
    Some((s, if dy.min(d) < 0 { 4 } else if dy.max(d) > 0 { 3 } else { 1 }))
}

/// Линия графика: точки от 0 до 1 снизу вверх, None — разрыв. w и h — размер в точках экрана,
/// dots — отмечать каждую точку; иначе только те, у которых нет соседа слева.
pub fn line(points: &[Option<f64>], w: f64, h: f64, centered: bool, dots: bool) -> String {
    use std::fmt::Write;
    let n = points.len() as f64;
    let (step, first) = if centered { (w / n.max(1.0), 0.5) } else { (w / (n - 1.0).max(1.0), 0.0) };
    let mut s = String::new();
    let mut drawing = false;
    for (i, p) in points.iter().enumerate() {
        let Some(v) = p else {
            drawing = false;
            continue;
        };
        let (x, y) = (step * (i as f64 + first), 2.0 + (h - 4.0) * (1.0 - v.clamp(0.0, 1.0)));
        if drawing {
            let _ = write!(s, "L{x:.1} {y:.1}");
        }
        if dots || !drawing {
            // кружок, и перо возвращается в его середину
            let _ = write!(s, "M{:.1} {y:.1}a1.2 1.2 0 1 0 2.4 0a1.2 1.2 0 1 0 -2.4 0M{x:.1} {y:.1}", x - 1.2);
        }
        drawing = true;
    }
    s
}
