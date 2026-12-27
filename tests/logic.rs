//! Те же проверки, что в tests\run-tests.ps1 версии на C#, для уже перенесённой логики.
//! В реестр и настоящие файлы программы тесты не пишут.
use std::path::PathBuf;
use zcore::dt::Dt;
use zcore::journal::{Journal, SteadyValue};
use zcore::list_file::{UserList, normalize};
use zcore::pick::{self, PickResult, Run, rank};
use zcore::prefs::{Prefs, escape, unescape};
use zcore::profile::{self, Profile};
use zcore::recovery::{RestartGuard, WatchStep};
use zcore::stats::{self, Kind, Rec, Service, StatsFile, View};
use zcore::theme::{Accent, Mode, Rgb, Scheme, WHITE, colors};

/// Своя временная папка на тест; удаляется вместе с ним.
struct Tmp(PathBuf);
impl Tmp {
    fn new(name: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("zapretgui-rs-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn pick(name: &str, ok: i32, ping: i32, speed: f64) -> PickResult {
    PickResult { name: name.into(), mode: "std".into(), ok, total: 36, ping_ok: ping, speed_kbps: speed, ..Default::default() }
}
fn names(v: &[PickResult]) -> String {
    v.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(",")
}

#[test]
fn pick_order() {
    let list = [pick("slow", 36, 16, 300.0), pick("fast", 36, 16, 2400.0), pick("worse", 35, 16, 9000.0), pick("fewping", 36, 15, 9000.0)];
    let r = rank(&list, None);
    assert_eq!(names(&r), "fast,slow,fewping,worse");
    assert!(r[1].same_score(&r[0]) && !r[2].same_score(&r[0]));
    let list = [pick("first", 36, 16, 400.0), pick("zero", 36, 16, 0.0), pick("close", 36, 16, 450.0), pick("much", 36, 16, 900.0)];
    assert_eq!(names(&rank(&list, None)), "much,first,close,zero");
}

#[test]
fn current_strategy_stays_first() {
    let list = [pick("A", 35, 16, 900.0), pick("mine", 35, 16, 100.0), pick("C", 34, 16, 9000.0)];
    assert_eq!(names(&rank(&list, Some("mine"))), "mine,A,C");
    assert_eq!(rank(&list, Some("C"))[0].name, "A");
    // один пропавший пинг не мешает
    assert_eq!(rank(&[pick("A", 36, 16, 500.0), pick("mine", 36, 15, 535.0)], Some("mine"))[0].name, "mine");
}

#[test]
fn pick_history_keeps_last_ten() {
    let t = Tmp::new("pick");
    let f = t.file("pick-history.tsv");
    for i in 0..12 {
        let when = format!("2026-12-{:02}T10:00:00.0000000+03:00", i + 1);
        pick::save_history(&f, Run { when, results: vec![pick("A", 36, 16, 12.5), pick("B", 0, 16, 300.0)] }).unwrap();
    }
    let h = pick::load_history(&f);
    assert_eq!((h.len(), h[0].when.as_str()), (10, "2026-12-03T10:00:00.0000000+03:00"));
    assert_eq!(h[9].results[0], pick("A", 36, 16, 12.5));
    assert_eq!(pick::levels_for("B", &h, 2), [Some(0), Some(0)]);
    assert_eq!(pick::levels_for("нет", &h, 1), [None]);
}

fn day() -> Dt {
    Dt::ymd(2026, 12, 21)
}
/// Час проверок раз в минуту с десятиминутным сбоем YouTube.
fn hour() -> Vec<Rec> {
    (0..60)
        .map(|i| Rec {
            t: day().add_secs(10 * 3600 + i * 60), on: true, strategy: "A".into(), yt_max: 3, dc_max: 3, dc: 3,
            yt: if (30..40).contains(&i) { 0 } else { 3 }, yt_ms: 100, dc_ms: 80,
            extra: format!("Twitch={}", if i < 6 { -1 } else { 120 }), ..Default::default()
        })
        .collect()
}
fn view(recs: &[Rec]) -> View<'_> {
    View { recs, from: day(), to: day().add_days(1), now: day().add_days(2) }
}
fn near(v: Option<f64>, a: f64, b: f64) -> bool {
    v.is_some_and(|v| v > a && v < b)
}

#[test]
fn stats_reports() {
    let mut recs = hour();
    let v = view(&recs);
    assert!(near(v.up_pct(Service::YouTube), 80.0, 86.0));
    assert_eq!(v.up_pct(Service::Discord), Some(100.0));
    let segs = v.segments(Service::YouTube);
    assert_eq!(segs.iter().map(|s| s.kind).collect::<Vec<_>>(), [Kind::Works, Kind::Down, Kind::Works]);
    let out = v.outages(Service::YouTube);
    assert_eq!((out.len(), out[0].to.since(out[0].from), out[0].strategy.as_str()), (1, 600.0, "A"));
    let ping = v.ping_series(24);
    assert_eq!((ping[10], ping[3]), (Some(90.0), None));
    assert!(near(v.fail_by_hour()[10], 0.1, 0.25) && v.fail_by_hour()[5].is_none());
    // 21.12.2026 — понедельник
    assert!(near(v.fail_by_weekday_hour()[0][10], 0.1, 0.25) && v.fail_by_weekday_hour()[0][3].is_none());
    let per = View { to: day().add_days(1), ..v }.up_by_day_per_strategy();
    assert!(per.len() == 1 && per[0].0 == "A" && near(per[0].1[0], 80.0, 86.0));
    assert!(near(v.service_up_pct("Twitch"), 85.0, 95.0) && v.service_up_pct("нет").is_none());
    assert_eq!(stats::service_names(&recs), ["Twitch"]);
    assert_eq!(v.by_strategy()[0].avg_ms(), Some(90));
    assert_eq!(stats::csv(&recs).lines().count(), recs.len() + 1);
    // пропуск больше 150 секунд — новый отрезок
    recs.push(Rec { t: day().add_secs(12 * 3600), ..recs[0].clone() });
    assert_eq!(view(&recs).segments(Service::YouTube).len(), 4);
}

#[test]
fn stats_kinds() {
    let r = hour().remove(0);
    let k = |r: Rec| r.kind(Service::Both);
    assert_eq!(k(Rec { on: false, vpn: true, ..r.clone() }), Kind::Off);
    assert_eq!(k(Rec { vpn: true, ..r.clone() }), Kind::Vpn);
    assert_eq!(k(Rec { net: false, ..r.clone() }), Kind::NoNet);
    assert_eq!(k(Rec { dc: 1, ..r.clone() }), Kind::Partly);
    assert_eq!(k(Rec { yt_max: 0, dc_max: 0, ..r }), Kind::NoData);
}

#[test]
fn stats_file() {
    let t = Tmp::new("stats");
    let mut f = StatsFile::new(t.file("stats.tsv"));
    let now = Dt::now();
    let rec = |min: i64| Rec { t: now.add_secs(-min * 60), fails: "i.ytimg.com~".into(), ..hour().remove(0) };
    // старая запись другой версии (10 столбцов) и мусор
    let old = format!("\u{feff}{}\t1\tстарая\t3\t3\t3\t3\t90\t80\t1\r\nмусор\r\n", now.add_days(-40).iso());
    std::fs::write(&f.path, old).unwrap();
    assert_eq!(f.load(now.add_days(-90)).len(), 1);
    f.add(&rec(3), 30).unwrap(); // первая запись за день убирает старше 30 дней
    f.add(&rec(2), 30).unwrap();
    assert_eq!(f.load(now.add_days(-90)).len(), 2);
    f.add(&rec(1), 30).unwrap();
    let got = f.load(now.add_days(-90));
    assert_eq!((got.len(), got[2].fails.as_str()), (3, "i.ytimg.com~"));
    // недописанная строка не теряется
    let line = rec(0).to_line();
    let (a, b) = line.split_at(30);
    let append = |s: &str| {
        use std::io::Write;
        std::fs::OpenOptions::new().append(true).open(t.file("stats.tsv")).unwrap().write_all(s.as_bytes()).unwrap();
    };
    append(a);
    assert_eq!(f.load(now.add_days(-90)).len(), 3);
    append(&format!("{b}\r\n"));
    assert_eq!(f.load(now.add_days(-90)).len(), 4);
}

#[test]
fn dates() {
    assert_eq!(Dt::parse_iso("2024-02-29 23:59:58").unwrap().iso(), "2024-02-29 23:59:58");
    assert_eq!(Dt::ymd(2026, 12, 22).ru(), "22.12.2026 00:00:00");
    for bad in ["2026-02-29 10:00:00", "2026-13-01 10:00:00", "2026-12-01 24:00:00", "2026-12-01", "2026-12-01T10:00:00"] {
        assert!(Dt::parse_iso(bad).is_none(), "{bad}");
    }
}

#[test]
fn lists() {
    assert_eq!(normalize("https://Www.Example.COM/path?x=1", false).unwrap(), "www.example.com");
    assert_eq!(normalize("пример.рф", false).unwrap(), "xn--e1afmkfd.xn--p1ai");
    assert_eq!(normalize("*.site.com:443", false).unwrap(), "site.com");
    assert_eq!(normalize("1.2.3.0/24", true).unwrap(), "1.2.3.0/24");
    assert_eq!(normalize("2001:DB8::1/64", true).unwrap(), "2001:db8::1/64");
    for bad in ["1.2.3", "1.2.3.4/33", "example.com"] {
        assert!(normalize(bad, true).is_err(), "{bad}");
    }
    for bad in ["не домен вовсе", "localhost", "-a.com", "a..com", ""] {
        assert!(normalize(bad, false).is_err(), "{bad}");
    }
}

#[test]
fn list_file_round_trip() {
    let t = Tmp::new("list");
    let f = t.file("list-general-user.txt");
    std::fs::write(&f, "# мой список\r\nexample.com\r\nEXAMPLE.com\r\n\r\n").unwrap();
    let mut l = UserList::load(&f).unwrap();
    assert_eq!((l.keep.len(), l.items.len()), (1, 1));
    let r = l.add_from("test.org, example.com;мусор", false);
    assert_eq!((r.added, r.dup, r.bad.len()), (1, 1, 1));
    l.items.clear();
    l.write(&f, false).unwrap();
    assert_eq!(std::fs::read_to_string(&f).unwrap(), "# мой список\r\ndomain.example.abc\r\n");
    assert!(UserList::load(&t.file("нет.txt")).unwrap().items.is_empty());
    assert!(UserList::load(&t.0).is_err());
}

#[test]
fn portable_settings() {
    let t = Tmp::new("prefs");
    assert!(!Prefs::open(&t.0).portable());
    std::fs::write(t.file("ZapretGUI.ini"), "# test\r\nLang=en\r\nNote:general=лучшая вечером\r\n").unwrap();
    let mut p = Prefs::open(&t.0);
    assert!(p.portable() && p.data_dir() == t.file("ZapretGUI-data"));
    assert_eq!((p.get_or("Lang", "ru"), p.get_or("Note:general", "")), ("en".into(), "лучшая вечером".into()));
    p.set("Dir", "C:\\new\nстрока=2").unwrap();
    let again = Prefs::open(&t.0);
    assert_eq!(again.get("Dir").unwrap(), "C:\\new\nстрока=2");
    assert_eq!(again.all().len(), 3);
    assert_eq!(unescape(&escape("a\\n\\\\b\n")), "a\\n\\\\b\n");
    assert_eq!(unescape("C:\\zapret"), "C:\\zapret");
}

#[test]
fn journal() {
    let t = Tmp::new("journal");
    let j = Journal { path: t.file("events.log") };
    let line = j.add("Обход\r\nвключён");
    assert_eq!(j.read(), std::slice::from_ref(&line));
    assert!(line.ends_with("   Обход  включён"));
    std::fs::write(&j.path, format!("{}\r\n", "x".repeat(300)).repeat(600)).unwrap();
    j.add("последняя");
    let all = j.read();
    assert!(all.len() == 500 && all[499].ends_with("последняя"));
    assert!(std::fs::metadata(&j.path).unwrap().len() < 152_000);

    let mut s = SteadyValue::default();
    let got: Vec<bool> = ["a", "b", "a", "b", "b", "b"].iter().map(|v| s.changed(v)).collect();
    assert_eq!(got, [true, false, false, false, true, false]);
}

#[test]
fn watchdog() {
    let mut g = RestartGuard::default();
    let t = day();
    assert_eq!(g.next(t), WatchStep::None);
    g.expected = true;
    assert_eq!(g.next(t), WatchStep::Restart);
    g.restart_failed(t);
    assert_eq!(g.next(t.add_secs(5)), WatchStep::None);
    assert_eq!(g.next(t.add_secs(10)), WatchStep::Restart);
    assert_eq!(g.next(t.add_secs(20)), WatchStep::Restart);
    assert_eq!(g.next(t.add_secs(30)), WatchStep::GiveUp);
    assert_eq!(g.next(t.add_secs(40)), WatchStep::None);
    g.expected = true;
    assert_eq!(g.next(t.add_secs(400)), WatchStep::Restart);
}

#[test]
fn profiles() {
    let list = profile::load("Дом|general (ALT)|all|loaded;битый|x;Игры|general|tcp|any", "Дом|auto");
    assert_eq!((list.len(), list[0].ws.as_str(), list[1].ws.as_str()), (2, "auto", ""));
    assert_eq!(profile::save_main(&list), "Дом|general (ALT)|all|loaded;Игры|general|tcp|any");
    assert_eq!(profile::save_ws(&list), "Дом|auto");
    assert_eq!(Profile::from_line(&list[0].to_line()).unwrap(), list[0]);
    for bad in ["# x|a|all|any", "x|a|foo|any", "x|a|all|foo", "|a|all|any", "x|a|all"] {
        assert!(Profile::from_line(bad).is_none(), "{bad}");
    }
}

#[test]
fn theme_is_readable() {
    for mode in Mode::ALL {
        for a in [Accent::Auto, Accent::Green, Accent::Blue, Accent::Purple, Accent::Orange, Accent::Pink, Accent::Free(Rgb(0xFFFF00)), Accent::Free(Rgb(0x000080))] {
            let c = colors(mode, a);
            assert!(c.text.contrast(c.surface) >= 7.0, "{mode:?} {a:?}");
            for back in [c.bg, c.surface, c.surface_hover] {
                assert!(c.muted.contrast(back) >= 5.5, "{mode:?} muted {}", c.muted.contrast(back));
                assert!(c.dim.contrast(back) >= 4.5, "{mode:?} dim {}", c.dim.contrast(back));
            }
            assert!(c.on_accent.contrast(c.accent) >= 2.9, "{mode:?} {a:?}: {}", c.on_accent.contrast(c.accent));
            assert!(c.knob_on.contrast(c.accent) >= 1.8, "{mode:?} {a:?}");
        }
    }
    assert!((WHITE.contrast(Rgb(0)) - 21.0).abs() < 0.01);
}

#[test]
fn own_scheme_is_always_readable() {
    let s = Scheme::parse("14171C, #1d2127,F1F3F5,34D399").unwrap();
    assert_eq!((s.to_text().as_str(), Scheme::parse(&s.to_text())), ("14171C,1D2127,F1F3F5,34D399", Some(s)));
    assert_eq!((s.colors().bg, s.colors().text, s.colors().accent), (s.bg, s.text, s.accent));
    for bad in ["", "14171C", "1,2,3,4", "14171C,1D2127,F1F3F5,34D39Z", "14171C,1D2127,F1F3F5,34D399,000000"] {
        assert_eq!(Scheme::parse(bad), None, "{bad}");
    }
    let some: [u32; 8] = [0x000000, 0xFFFFFF, 0x808080, 0x7F7F00, 0x0000FF, 0xFF0000, 0x00FF00, 0x777788];
    for i in 0..some.len().pow(4) {
        let [a, b, c, d] = [0, 1, 2, 3].map(|n| some[i / some.len().pow(n) % some.len()]);
        let k = Scheme { bg: Rgb(a), surface: Rgb(b), text: Rgb(c), accent: Rgb(d) }.colors();
        for back in [k.bg, k.surface] {
            assert!(k.text.contrast(back) >= 7.0 && k.muted.contrast(back) >= 5.5 && k.dim.contrast(back) >= 4.5 && k.accent.contrast(back) >= 3.0, "{a:06X} {b:06X} {c:06X} {d:06X}: {k:?}");
        }
        assert!(k.on_accent.contrast(k.accent) >= 4.5 && k.knob_on.contrast(k.accent) >= 1.8, "{k:?}");
    }
}

#[test]
fn statistics_texts() {
    use zcore::stats_text::*;
    assert_eq!([20.0, 60.0, 3600.0, 3900.0, 90_000.0].map(long), ["<1 мин", "1 мин", "1 ч", "1 ч 5 мин", "1 д 1 ч"]);
    assert_eq!([None, Some(99.7), Some(100.0), Some(94.6)].map(pct), ["—", "99%", "100%", "95%"]);
    assert_eq!([None, Some(0.0), Some(0.004), Some(0.25)].map(share), ["нет данных", "без перебоев", "перебои меньше 1% времени", "перебои 25% времени"]);
    let today = Dt::ymd(2026, 12, 23);
    assert_eq!([0, 1, 2].map(|r| range_from(r, 90, today)), [today, today.add_days(-6), today.add_days(-89)]);
    assert_eq!([7, 30, 90].map(all_label), [None, Some("Месяц"), Some("90 дней")]);
    let to = today.add_days(1);
    assert_eq!(axis(0, today, to).len(), 9);
    let week_axis = axis(1, today.add_days(-6), to);
    assert_eq!((week_axis.len(), week_axis[6].1.as_str()), (7, "ср 23"));
    assert_eq!(axis(2, today.add_days(-29), to).last().unwrap().1, "23.12");
    // разрыв линии: три точки, вторая пустая — два кружка и ни одного отрезка
    let l = line(&[Some(0.0), None, Some(1.0)], 100.0, 64.0, false, false);
    assert_eq!((l.matches('L').count(), l.matches('a').count()), (0, 4));
    assert_eq!(line(&[Some(0.0), Some(1.0)], 100.0, 64.0, false, false).matches('L').count(), 1);
}

#[test]
fn week_is_compared_with_the_previous_one() {
    use zcore::stats_text::week;
    let from = day();
    let rec = |d: i64, m: i64, yt: i32| Rec { t: from.add_days(d).add_secs(m * 60), yt, ..hour().remove(0) };
    // прошлая неделя: YouTube работал половину времени, эта — всё время
    let before: Vec<Rec> = (-7..0).flat_map(|d| (0..60).map(move |m| (d, m))).map(|(d, m)| rec(d, m, if m < 30 { 3 } else { 0 })).collect();
    let recs: Vec<Rec> = (0..60).map(|m| rec(0, m, 3)).collect();
    let v = View { recs: &recs, from, to: from.add_days(7), now: from.add_days(7) };
    let (text, tone) = week(v, &before).unwrap();
    assert!(text.contains("YouTube +") && text.contains("(было "), "{text}");
    assert_eq!(tone, 3);
    assert!(week(v, &before[..120]).is_none(), "двух дней мало для сравнения");
}

/// Запущенные программы с окном: только имена файлов, без повторов и без частей Windows.
#[test]
fn running_programs() {
    let all = zcore::sys::window_programs();
    assert!(all.iter().all(|(n, title)| n.contains('.') && !n.contains('\\') && !title.is_empty()), "{all:?}");
    let names: Vec<String> = all.iter().map(|(n, _)| n.to_lowercase()).collect();
    let mut once = names.clone();
    once.sort();
    once.dedup();
    assert_eq!(names, once);
    assert!(!names.iter().any(|n| n == "explorer.exe" || n == "zapretgui.exe"));
}
