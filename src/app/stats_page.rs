//! Данные страницы «Статистика»: из записей — в полосы, графики и таблицы окна.
use super::engine::{with, with_app};
use super::tray;
use crate::{Axis, Bar, HourBar, LineName, MainWindow, Outage, Stats, StrategyRow, Tile};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use zcore::control::Control;
use zcore::dt::Dt;
use zcore::stats::{self, Kind, NOTICEABLE, Rec, Seg, Service, StatsFile, View};
use zcore::stats_text::{self as text, long, pct, pct_tone};
use zcore::{lang::t, sys, tf};

/// Цвета линий сравнения стратегий; больше пяти линий не разобрать.
const LINES: [u32; 5] = [0x34D399, 0x60A5FA, 0xFB923C, 0xF472B6, 0xA78BFA];

/// То, что показано: по нему рисуются линии и отвечают подсказки.
#[derive(Default)]
struct Shown {
    recs: Vec<Rec>,
    strips: [Vec<Seg>; 3],
    range: i32,
    span: Option<(Dt, Dt)>,
    hours: Vec<Option<f64>>,
    heat: Vec<Option<f64>>,
    ping: Vec<Option<f64>>,
    lines: Vec<Vec<Option<f64>>>,
}

/// Для чего заполнена страница: вкладка, срок хранения, проверка, журнал и день.
type Stamp = (i32, i64, Option<Dt>, u32, Dt);

thread_local! {
    static SHOWN: RefCell<Shown> = RefCell::default();
    static STAMP: Cell<Option<Stamp>> = const { Cell::new(None) };
    static FILE: RefCell<Option<StatsFile>> = const { RefCell::new(None) };
}

pub fn model<T: Clone + 'static>(it: impl IntoIterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from_iter(it))
}

/// Окно закрыто — прочитанные записи больше не нужны.
pub fn forget() {
    STAMP.set(None);
    SHOWN.take();
    FILE.take();
}

pub fn connect(ui: &MainWindow) {
    forget();
    let p = ui.global::<Stats>();
    p.on_reload(|| {
        STAMP.set(None);
        with(|_| {});
    });
    p.on_describe(|chart, x, y| SHOWN.with_borrow(|s| describe(s, chart, f64::from(x), f64::from(y))).into());
    p.on_line(|i, w, h, _| {
        SHOWN.with_borrow(|s| match usize::try_from(i) {
            Err(_) => text::line(&s.ping, w.into(), h.into(), true, false),
            Ok(i) => s.lines.get(i).map(|l| text::line(l, w.into(), h.into(), false, true)).unwrap_or_default(),
        })
        .into()
    });
    p.on_open_file(|| {
        with(|c| {
            if c.stats.path.exists() {
                sys::show_in_folder(&c.stats.path);
            } else {
                c.say(t("Записей пока нет", "No records yet"), false);
            }
        })
    });
    p.on_export(|| {
        with_app(|a| {
            let csv = SHOWN.with_borrow(|s| stats::csv(&s.recs));
            let (owner, name) = (tray::window_handle(), format!("zapretgui-stats-{}.csv", &Dt::now().iso()[..10]));
            a.work(
                move || {
                    let path = sys::ask_save_path(owner, &name)?;
                    Some(std::fs::write(&path, csv).map(|()| path).map_err(|e| e.to_string()))
                },
                |a, r| match r {
                    Some(Ok(path)) => {
                        a.c.log(tf!("Статистика выгружена: {}", "Statistics exported: {}", path.display()));
                        a.say(&tf!("Сохранено: {}", "Saved: {}", path.display()), false);
                    }
                    Some(Err(e)) => a.say(&tf!("Не сохранилось: {e}", "Could not save: {e}"), true),
                    None => {}
                },
            );
        })
    });
    p.on_clear(|| with(Control::ask_clear_stats));
    let weak = ui.as_weak();
    p.on_keep_for(move |days| {
        if let Some(ui) = weak.upgrade() {
            let p = ui.global::<Stats>();
            if days == 7 && p.get_period() == 2 {
                p.set_period(1); // третьей вкладки при таком сроке нет
            }
        }
        with(|c| c.keep_stats(days.into()));
    });
}

/// Новая запись появляется раз в минуту — открытая страница обновляется сама.
pub fn sync(ui: &MainWindow, c: &Control) {
    if ui.get_page() != 3 {
        return;
    }
    let p = ui.global::<Stats>();
    let now = Dt::now();
    let stamp = Some((p.get_period(), c.stats_keep(), c.checked_at(), c.journal_len, now.date()));
    if STAMP.replace(stamp) == stamp {
        return;
    }
    FILE.with_borrow_mut(|file| {
        // переносной режим мог перенести статистику в другую папку
        if file.as_ref().is_none_or(|f| f.path != c.stats.path) {
            *file = Some(StatsFile::new(c.stats.path.clone()));
        }
        if let Some(file) = file {
            fill(&p, file, c.stats_keep(), now);
        }
    });
}

fn describe(s: &Shown, chart: i32, x: f64, y: f64) -> String {
    let hour = |x: f64| (x * 24.0).clamp(0.0, 23.0) as usize;
    match chart {
        0..=2 => {
            let Some((from, to)) = s.span else { return String::new() };
            let (span, strategy) = (to.since(from), chart == 2);
            let near = span * 0.002; // узкую полоску в одну точку иначе не поймать
            let at = x * span;
            s.strips[chart as usize]
                .iter()
                .filter(|g| g.kind != Kind::NoData && (!strategy || g.kind == Kind::Works))
                .find(|g| at >= g.from.since(from) - near && at <= g.to.since(from) + near)
                .map(|g| text::segment(g, strategy, s.range > 0))
                .unwrap_or_default()
        }
        3 => {
            let h = hour(x);
            s.hours.get(h).map(|v| format!("{h:02}:00–{:02}:00\n{}", (h + 1) % 24, text::share(*v))).unwrap_or_default()
        }
        _ => {
            let (h, d) = (hour(x), (y * 7.0).clamp(0.0, 6.0) as usize);
            let v = s.heat.get(d * 24 + h);
            v.map(|v| format!("{}, {h:02}:00–{:02}:00\n{}", text::weekday(d), (h + 1) % 24, text::share(*v))).unwrap_or_default()
        }
    }
}

fn fill(page: &Stats, file: &mut StatsFile, keep: i64, now: Dt) {
    let range = page.get_period();
    let to = now.date().add_days(1);
    let from = text::range_from(range, keep, now.date());
    let before = if range == 1 { file.load(from.add_days(-7)) } else { Vec::new() };
    let recs = file.load(from);
    let v = View { recs: &recs, from, to, now };
    let span = to.since(from);
    let days = (span / 86_400.0).round() as i64;

    page.set_all_label(text::all_label(keep).unwrap_or_default().into());
    page.set_keep(keep as i32);
    page.set_axis(model(text::axis(range, from, to).into_iter().map(|(x, s)| Axis { x: x as f32, text: s.into() })));
    page.set_days(if range == 0 { 0 } else { days as i32 });
    let strips = [v.segments(Service::YouTube), v.segments(Service::Discord), v.strategy_segments()];
    page.set_strips(model(strips.iter().enumerate().map(|(row, segs)| {
        model(segs.iter().map(|s| {
            let w = (s.to.since(s.from) / span) as f32;
            // название стратегии — только там, где ему есть место
            let name = if row == 2 && s.kind == Kind::Works && w > 0.12 { s.strategy.as_str() } else { "" };
            Bar { x: (s.from.since(from) / span) as f32, w, kind: s.kind as i32, name: name.into() }
        }))
    })));

    let (yt, dc) = (v.up_pct(Service::YouTube), v.up_pct(Service::Discord));
    let mut out: Vec<(&str, Seg)> = v.outages(Service::YouTube).into_iter().map(|s| ("YouTube", s)).collect();
    out.extend(v.outages(Service::Discord).into_iter().map(|s| ("Discord", s)));
    out.sort_by_key(|(_, s)| std::cmp::Reverse(s.from));
    let by = v.by_strategy();
    let on: f64 = by.iter().map(|s| s.on_sec).sum();
    let unknown = yt.is_none() && dc.is_none();
    let tile = |name: &str, value: String, tone| Tile { name: name.into(), value: value.into(), tone };
    page.set_tiles(model([
        tile(t("YouTube работал", "YouTube up"), pct(yt), pct_tone(yt)),
        tile(t("Discord работал", "Discord up"), pct(dc), pct_tone(dc)),
        tile(t("Сбоев", "Outages"), if unknown { "—".into() } else { out.len().to_string() }, if out.is_empty() { 0 } else { 4 }),
        tile(t("Обход включён", "Bypass on"), if on > 0.0 { long(on) } else { "—".into() }, 0),
    ]));
    let (week, tone) = text::week(v, &before).filter(|_| range == 1).unwrap_or_default();
    page.set_week(week.into());
    page.set_week_tone(tone);
    let own: Vec<String> = stats::service_names(&recs).iter().map(|n| format!("{n} {}", pct(v.service_up_pct(n)))).collect();
    page.set_own(if own.is_empty() { "".into() } else { tf!("Свои сервисы: {}", "Own services: {}", own.join(",  ")).into() });
    page.set_empty(match (recs.is_empty(), by.is_empty()) {
        (true, _) => t("За этот период данных нет. Статистика собирается, пока программа запущена — в окне или в трее.", "No data for this period. Statistics are collected while the app is running — in the window or in the tray."),
        (_, true) => t("Обход за этот период не включался.", "The bypass was not on during this period."),
        _ => "",
    }.into());
    page.set_has_data(!recs.is_empty());

    // пинг: сутки — по 15 минут, неделя — по часу, дольше — по 4 часа
    let ping = v.ping_series(match range { 0 => 96, 1 => 168, _ => (days * 6).max(1) as usize });
    let top = (ping.iter().flatten().fold(0.0, |a: f64, b| a.max(*b)) * 1.15).max(50.0);
    let all: Vec<i64> = recs.iter().filter(|r| r.judged()).flat_map(|r| [r.yt_ms, r.dc_ms]).filter(|m| *m >= 0).map(i64::from).collect();
    page.set_ping_half(tf!("{:.0} мс", "{:.0} ms", top / 2.0).into());
    page.set_ping_note(if all.is_empty() {
        "".into()
    } else {
        tf!("в среднем {} мс", "average {} ms", all.iter().sum::<i64>() / all.len() as i64).into()
    });

    let hours = v.fail_by_hour().to_vec();
    page.set_hours(model(hours.iter().map(|h| match h {
        None => HourBar { part: 0.0, tone: -1 },
        Some(v) if *v < NOTICEABLE => HourBar { part: 0.0, tone: 3 },
        // четверть времени с перебоями — полный столбик
        Some(v) => HourBar { part: (v * 4.0).min(1.0) as f32, tone: if *v >= 0.1 { 5 } else { 4 } },
    })));
    let heat: Vec<_> = v.fail_by_weekday_hour().into_iter().flatten().collect();
    page.set_heat(model(heat.iter().map(|f| match f {
        None => -1.0,
        Some(f) if *f < NOTICEABLE => 0.0,
        Some(f) => (f * 3.0).min(1.0) as f32,
    })));

    // сравнение имеет смысл за неделю и дольше, если стратегий было хотя бы две
    let mut lines = if range == 0 { Vec::new() } else { v.up_by_day_per_strategy() };
    lines.sort_by_key(|(_, d)| std::cmp::Reverse(d.iter().flatten().count()));
    lines.truncate(LINES.len());
    if lines.len() < 2 {
        lines.clear();
    }
    page.set_lines(model(lines.iter().zip(LINES).map(|((name, _), c)| LineName {
        name: name.as_str().into(),
        ink: slint::Color::from_argb_encoded(0xFF00_0000 | c),
    })));

    page.set_outages(model(out.iter().take(8).map(|(name, s)| Outage {
        service: (*name).into(),
        down: s.kind == Kind::Down,
        time: text::outage(s, now.date()).into(),
        long: long(s.to.since(s.from)).into(),
        strategy: s.strategy.as_str().into(),
    })));
    page.set_strategies(model(by.iter().take(6).map(|s| StrategyRow {
        name: s.name.as_str().into(),
        time: long(s.on_sec).into(),
        yt: pct(s.yt_pct()).into(),
        yt_tone: pct_tone(s.yt_pct()),
        dc: pct(s.dc_pct()).into(),
        dc_tone: pct_tone(s.dc_pct()),
        ping: s.avg_ms().map_or(SharedString::from("—"), |m| tf!("{m} мс", "{m} ms").into()),
    })));
    page.set_more(if by.len() > 6 { tf!("и ещё {} — реже", "and {} more, used less", by.len() - 6).into() } else { "".into() });

    SHOWN.set(Shown {
        strips,
        range,
        span: Some((from, to)),
        hours,
        heat,
        ping: ping.into_iter().map(|p| p.map(|p| p / top)).collect(),
        lines: lines.into_iter().map(|(_, d)| d.into_iter().map(|p| p.map(|p| p / 100.0)).collect()).collect(),
        recs,
    });
    page.set_rev(page.get_rev() + 1);
}
