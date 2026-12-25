//! Подбор стратегии и страница «Стратегии»: окно перед подбором, ход, результаты, возврат обхода. Обход поддельный.
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use zcore::control::*;
use zcore::dt::Dt;
use zcore::flow_test::{Event, Mode, Outcome};
use zcore::journal::{Kind, filter, kind};
use zcore::pick::{PickResult, Run, load_history, save_history, when_text};
use zcore::prefs::Prefs;
use zcore::zapret::Zapret;

struct Fake {
    dir: PathBuf,
    c: Control,
    seen: Seen,
    now: Dt,
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const ALL: [&str; 4] = ["general", "general (ALT)", "general (ALT2)", "general (ALT10)"];

impl Fake {
    fn new(name: &str, ini: &str, on: bool) -> Fake {
        let dir = std::env::temp_dir().join(format!("zapretgui-rs-p-{}-{name}", std::process::id()));
        for d in ["bin", "lists", "utils"] {
            fs::create_dir_all(dir.join(d)).unwrap();
        }
        ALL.iter().chain(&["service"]).for_each(|s| fs::write(dir.join(format!("{s}.bat")), "").unwrap());
        fs::write(dir.join("ZapretGUI.ini"), ini.replace('/', "\r\n")).unwrap();
        let seen = Seen { pids: if on { vec![7] } else { vec![] }, ..Default::default() };
        let mut c = Control::new(Prefs::open(&dir), Arc::new(Zapret::new(&dir)), &seen);
        c.effects();
        Fake { dir, c, seen, now: Dt::now() }
    }

    fn history(&self) -> PathBuf {
        self.c.prefs.data_dir().join("pick-history.tsv")
    }
    fn journal(&self) -> String {
        self.c.journal.read().join("\n")
    }

    /// Открыть окно подбора и начать со всеми стратегиями.
    fn begin(&mut self) -> Vec<Effect> {
        self.c.open_setup(self.now);
        assert_eq!(self.c.effects(), [Effect::CheckPick]);
        self.c.start_pick(); // пока не известно про VPN, не начинается
        assert!(!self.c.busy() && self.c.effects().is_empty());
        self.c.setup_checked(PickCheck { curl: true, ..Default::default() });
        self.c.start_pick();
        self.c.effects()
    }

    fn end(&mut self, results: &[PickResult], visible: bool) -> Vec<Effect> {
        self.seen.pids.clear(); // после подбора обход всегда выключен
        let ranked = zcore::pick::rank(results, Some(&self.c.selected));
        self.c.picked(self.now, Picked { ranked, ..Default::default() }, &self.seen, visible);
        self.c.effects()
    }
}

fn res(name: &str, ok: i32) -> PickResult {
    PickResult { name: name.into(), mode: "std".into(), ok, err: 36 - ok, total: 36, ping_ok: 16, ..Default::default() }
}

fn start(name: &str) -> Effect {
    Effect::Start(name.into(), false)
}

#[test]
fn apply_and_cancel() {
    let mut f = Fake::new("apply", "Strategy=general", true);
    let all: Vec<String> = f.c.strategies.clone();
    assert_eq!(f.begin(), [Effect::Pick { list: all, mode: Mode::Standard, flowseal: false, prev: "general".into() }]);
    assert!(f.c.is_picking() && f.c.setup().is_none());
    f.c.pick_event(Event::Testing(2, "general (ALT2)".into()));
    assert_eq!((f.c.headline().title.as_str(), f.c.pick_progress()), ("Подбор: 3 / 4", Some(0.5)));
    // пока идёт подбор, ничего другого не включается
    f.c.toggle();
    f.c.select("general (ALT)");
    f.c.tick(f.now.add_secs(600), &Seen::default(), || false);
    assert!(f.c.effects().is_empty());

    assert!(f.end(&[res("general", 20), res("general (ALT)", 36), res("general (ALT2)", 36), res("general (ALT10)", 0)], true).is_empty());
    let r = f.c.results().unwrap();
    assert_eq!(r.chosen.as_deref(), Some("general (ALT)"));
    let rows = r.rows();
    assert_eq!(rows.iter().map(|r| (r.place.as_str(), r.works)).collect::<Vec<_>>(), [("1", true), ("=1", true), ("3", true), ("4", false)]);
    assert_eq!((rows[0].cells.len(), r.columns().len()), (5, 5));
    assert!(r.share().contains("1. general (ALT) — 36/36 успешно, пинг 16/16"));
    // обход ждёт выбора: сторож и кнопка молчат
    assert!(f.c.busy());
    f.c.toggle();
    assert!(f.c.effects().is_empty());
    f.c.choose_result(3); // не работает — выбрать нельзя
    f.c.choose_result(1);
    f.c.apply_result();
    assert_eq!(f.c.effects()[0], start("general (ALT2)"));
    assert_eq!((f.c.prefs.get_or("Strategy", ""), f.c.prefs.get_or("PrevStrategy", "")), ("general (ALT2)".into(), "general".into()));
    assert_eq!(load_history(&f.history()).len(), 1);
}

#[test]
fn cancel_returns_what_was_running() {
    let ranked = [res("general (ALT)", 36), res("general", 20)];
    let mut f = Fake::new("cancel", "Strategy=general", true);
    f.begin();
    f.end(&ranked, true);
    f.c.dismiss_results();
    assert_eq!(f.c.effects(), [start("general")]);
    // обход не работал — и после отмены не включается
    let mut f = Fake::new("cancel-off", "Strategy=general", false);
    f.begin();
    f.end(&ranked, true);
    f.c.window_closed(); // закрыть окно — тоже отмена
    assert!(f.c.effects().is_empty() && !f.c.busy() && f.c.selected == "general");
}

#[test]
fn stopped_pick() {
    let mut f = Fake::new("stop", "Strategy=general", true);
    f.begin();
    f.c.cancel_pick();
    f.c.cancel_pick();
    assert_eq!(f.c.effects(), [Effect::CancelPick]);
    // ничего не успели проверить: обход возвращается, в историю не пишется
    let e = f.end(&[], true);
    assert!(e.contains(&start("general")) && f.c.results().is_none());
    assert!(!f.history().exists() && f.journal().contains("Подбор прерван"));
    // ошибка подбора видна и тоже возвращает обход
    let mut f = Fake::new("error", "Strategy=general", true);
    f.begin();
    f.seen.pids.clear();
    f.c.picked(f.now, Picked { error: Some("нет списка".into()), ..Default::default() }, &f.seen, true);
    let e = f.c.effects();
    assert!(e.contains(&Effect::Say("нет списка".into(), true)) && e.contains(&start("general")));
}

#[test]
fn finished_without_window() {
    let mut f = Fake::new("tray", "Strategy=general", true);
    f.begin();
    let e = f.end(&[res("general", 20), res("general (ALT)", 36)], false);
    assert!(e.contains(&start("general")), "{e:?}");
    assert!(e.iter().any(|e| matches!(e, Effect::Notify(_, _, text) if text.contains("general (ALT)"))));
    f.seen.pids = vec![8];
    f.c.finished(f.now, Ok(Some(8)), &f.seen);
    // открыли окно — результаты на месте, обход при этом работает и не ждёт
    f.c.window_opened();
    let r = f.c.results().unwrap();
    assert!(r.old.is_some() && !r.waiting() && r.chosen.as_deref() == Some("general (ALT)"));
    assert!(!f.c.busy());
    f.c.dismiss_results();
    f.c.window_opened();
    assert!(f.c.results().is_none(), "показывается один раз");
}

#[test]
fn nothing_works() {
    let mut f = Fake::new("none", "Strategy=general", true);
    f.begin();
    let e = f.end(&[res("general", 0), PickResult { failed: true, ..res("general (ALT)", 0) }], true);
    assert!(f.c.results().is_none() && e.contains(&start("general")));
    assert!(e.iter().any(|e| matches!(e, Effect::Say(s, true) if s.contains("диагностику"))));
}

#[test]
fn setup_window() {
    let mut f = Fake::new("setup", "Strategy=general/Favorites=general (ALT10)", false);
    let old = Run { when: when_text(f.now.add_days(-1)), results: vec![res("general (ALT2)", 36), res("удалённая", 36), res("general", 0)] };
    save_history(&f.history(), old).unwrap();
    f.c.open_setup(f.now);
    assert_eq!(f.c.setup().unwrap().quick, ["general (ALT2)", "general (ALT10)"]);
    f.c.setup_quick();
    f.c.setup_mode(Mode::Dpi);
    assert_eq!(f.c.setup_count(), (2, 1));
    // VPN: можно сказать, что исключения настроены; при подмене адресов — нельзя
    let vpn = |fake: Option<&str>| PickCheck { curl: true, tun: Some("Happ".into()), fake: fake.map(Into::into) };
    f.c.setup_checked(vpn(Some("www.youtube.com → 198.18.0.1")));
    assert!(!f.c.setup_warning().unwrap().1);
    f.c.setup_checked(vpn(None));
    assert!(f.c.setup_warning().unwrap().1);
    f.c.accept_tunnel();
    assert_eq!((f.c.setup_warning(), f.c.prefs.get_or("TunAccepted", "")), (None, "Happ".into()));
    f.c.effects();
    f.c.start_pick();
    assert!(matches!(&f.c.effects()[0], Effect::Pick { list, mode: Mode::Dpi, .. } if list.len() == 2));
    // без curl режима DPI нет; ничего не отмечено — не начинается
    let mut f = Fake::new("nocurl", "", false);
    f.c.open_setup(f.now);
    f.c.setup_mode(Mode::Dpi);
    f.c.setup_checked(PickCheck::default());
    assert!(f.c.setup_warning().is_some());
    f.c.setup_all(false);
    f.c.start_pick();
    assert!(!f.c.busy());
    f.c.setup_flip(0);
    f.c.effects();
    f.c.start_pick();
    assert!(matches!(&f.c.effects()[0], Effect::Pick { mode: Mode::Standard, .. }));
}

/// Простой вид: «Проверить все» или «Быстро»; режимы и список — под «Подробнее», и это запоминается.
#[test]
fn simple_setup_window() {
    let mut f = Fake::new("simple", "Strategy=general/Favorites=general (ALT10)|general (ALT2)", false);
    f.c.open_setup(f.now);
    assert!(!f.c.setup().unwrap().details);
    assert_eq!(f.c.setup_choice(), (true, false), "сначала — все");
    f.c.setup_quick();
    assert_eq!((f.c.setup_choice(), f.c.setup_count().0), ((false, true), 2));
    f.c.setup_flip(0);
    assert_eq!(f.c.setup_choice(), (false, false), "свой набор — ни то ни другое");
    f.c.setup_all(true);
    assert_eq!(f.c.setup_choice(), (true, false));
    assert_eq!((f.c.setup_minutes(24), f.c.setup_minutes(1)), (6, 1));
    f.c.setup_mode(Mode::Dpi);
    assert_eq!(f.c.setup_minutes(24), 7);
    f.c.setup_details(true);
    f.c.close_setup();
    f.c.open_setup(f.now);
    assert!(f.c.setup().unwrap().details, "запомнилось");
    f.c.setup_details(false);
    f.c.close_setup();
    // для сравнения вторую стратегию выбирают в списке: он открыт, но это не запоминается
    f.c.open_compare(f.now);
    assert!(f.c.setup().unwrap().details);
    f.c.close_setup();
    f.c.open_setup(f.now);
    assert!(!f.c.setup().unwrap().details);
}

#[test]
fn strategies_page() {
    let mut f = Fake::new("page", "Strategy=general/Favorites=пропавшая|general", false);
    save_history(&f.history(), Run { when: "2026-12-07T23:04:44.4860256+03:00".into(), results: vec![res("general", 35)] }).unwrap();
    f.c.flip_favorite(1);
    f.c.flip_favorite(0);
    assert_eq!(f.c.prefs.get_or("Favorites", ""), format!("пропавшая|{}", f.c.strategies[1]));
    let i = f.c.strategies.iter().position(|s| s == "general").unwrap();
    f.c.set_note(i, "  лучшая вечером ");
    let l = &f.c.strategy_lines(f.now)[i];
    assert_eq!((l.note.as_str(), l.last.as_str(), l.month.text.as_str(), l.current), ("лучшая вечером", "35/36  ·  07.12", "—", true));
}

/// Дату подбора должна прочитать и версия на C# (вид «o»), а эта — её дату.
#[test]
fn history_date() {
    let at = Dt::parse_iso("2026-12-07 23:04:44").unwrap();
    let s = when_text(Dt(at.0 + 486));
    assert!(s.starts_with("2026-12-07T23:04:44.4860000") && s.len() == 33, "{s}");
    assert_eq!(Run { when: s, results: vec![] }.time(), Some(at));
}

/// Настоящий отчёт теста Flowseal: первой — та, которую лучшей назвал он.
#[test]
fn flowseal_best_goes_first() {
    let f = Fake::new("best", "", false);
    let report = f.dir.join("r.txt");
    fs::write(&report, "Best strategy: general (ALT2).bat\r\n").unwrap();
    let out = Outcome { results: vec![res("general", 36), res("general (ALT2)", 36)], report: Some(report.clone()), error: None };
    let p = conclude(&Zapret::new(&f.dir), out, "general");
    assert_eq!((p.ranked[0].name.as_str(), p.report), ("general (ALT2)", Some(report)));
}

#[test]
fn journal_filter() {
    let lines = ["1   Обход включён: general", "2   Доступность: YouTube 1/3", "3   Ошибка (Запуск): нет", "4   Программа закрыта"];
    assert_eq!(lines.map(kind), [Kind::Good, Kind::Warn, Kind::Bad, Kind::Plain]);
    let all: Vec<String> = lines.map(String::from).to_vec();
    assert_eq!(filter(all.clone(), "", true).len(), 2);
    assert_eq!(filter(all.clone(), " ОБХОД ", false), all[..1]);
    assert_eq!(filter(all.clone(), "", false), all);
}
