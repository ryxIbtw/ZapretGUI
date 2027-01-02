//! Подбор стратегии и страница «Стратегии»: окно перед подбором, ход, результаты, возврат обхода. Обход поддельный.
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use zcore::control::*;
use zcore::dt::Dt;
use zcore::flow_test::{Event, Mode, Outcome};
use zcore::journal::{Kind, filter, kind};
use zcore::pick::{PickResult, Run, load_history, rank, save_history, when_text};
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
    assert_eq!(f.begin(), [Effect::Pick { list: all, mode: Mode::Standard, flowseal: false, past: false, prev: "general".into() }]);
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

/// YouTube и Discord из 12 проверок, остальные сайты открылись.
fn two(name: &str, yt: i32, dc: i32) -> PickResult {
    PickResult { yt_ok: yt, dc_ok: dc, yt_max: 12, dc_max: 12, ..res(name, yt + dc + 12) }
}

/// Сначала те, с которыми открываются оба сервиса, даже если всего проверок прошло меньше.
#[test]
fn both_services_matter_more() {
    let order = |list: &[PickResult], cur| rank(list, cur).into_iter().map(|r| r.name).collect::<Vec<_>>();
    assert_eq!(order(&[two("yt", 12, 0), two("both", 7, 6)], Some("yt")), ["both", "yt"]);
    assert_eq!(order(&[two("bits", 1, 1), two("yt", 12, 0), two("weak", 5, 5)], None), ["yt", "weak", "bits"], "по одной проверке — это не открылось");
    assert_eq!(order(&[two("a", 12, 12), two("b", 12, 12)], Some("b")), ["b", "a"]);
    // лучшая по мнению Flowseal открывает только YouTube
    let f = Fake::new("both", "", false);
    let report = f.dir.join("report.txt");
    fs::write(&report, "Best strategy: yt.bat\r\n").unwrap();
    let out = Outcome { results: vec![two("yt", 12, 3), two("both", 7, 6)], report: Some(report), ..Default::default() };
    assert_eq!(conclude(&f.c.z, out, "yt").ranked[0].name, "both");

    // обоих не открывает ни одна: программа называет лучшую для каждого
    let mut f = Fake::new("both2", "Strategy=general", false);
    f.begin();
    f.end(&[two("general", 12, 0), two("general (ALT)", 2, 9)], true);
    let lead = f.c.results().unwrap().lead();
    assert!(lead.contains("«general» открывает YouTube, а «general (ALT)» — Discord"), "{lead}");
    // по расписанию программа переключает на ту, что открывает оба
    let mut f = Fake::new("both3", "Strategy=general", true);
    f.c.scheduled_checked(f.now, &PickCheck { curl: true, ..Default::default() });
    assert!(f.c.is_picking());
    let e = f.end(&[two("general", 12, 0), two("general (ALT)", 7, 6)], false);
    assert!(e.contains(&start("general (ALT)")), "{e:?}");
}

/// Подбор можно не ждать: лучшая из проверенных видна и включается кнопкой.
#[test]
fn take_the_best_so_far() {
    let mut f = Fake::new("take", "Strategy=general", true);
    f.begin();
    f.c.pick_event(Event::Testing(0, "general".into()));
    f.c.pick_event(Event::Tested(two("general", 0, 0)));
    assert!(!f.c.can_take());
    f.c.take_best();
    assert!(f.c.effects().is_empty(), "брать нечего");
    f.c.pick_event(Event::Tested(two("general (ALT)", 12, 12)));
    f.c.pick_event(Event::Tested(two("general (ALT2)", 12, 0)));
    f.c.pick_event(Event::Testing(3, "general (ALT10)".into()));
    assert_eq!(f.c.headline().sub, "general (ALT10)\nпока лучшая: general (ALT) — YouTube 12/12, Discord 12/12");
    f.c.take_best();
    f.c.take_best();
    assert_eq!(f.c.effects(), [Effect::CancelPick]);
    assert!(!f.c.can_take() && f.c.headline().title.contains("Включаю лучшую"));
    let e = f.end(&[two("general", 0, 0), two("general (ALT)", 12, 12), two("general (ALT2)", 12, 0)], true);
    assert!(e.contains(&start("general (ALT)")) && f.c.results().is_none(), "{e:?}");
    assert_eq!((f.c.prefs.get_or("Strategy", ""), f.c.prefs.get_or("PrevStrategy", "")), ("general (ALT)".into(), "general".into()));
    assert_eq!(load_history(&f.history()).len(), 1, "по нему потом работает «Быстро»");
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
    fs::write(f.dir.join("service.bat"), "set \"LOCAL_VERSION=1.9.0\"\r\n").unwrap();
    f.c.z.refresh();
    f.begin();
    let e = f.end(&[res("general", 0), PickResult { failed: true, ..res("general (ALT)", 0) }], true);
    assert!(f.c.results().is_none() && e.contains(&start("general")));

    // вместо строки внизу — окно с шагами; проверены не все, поэтому первый шаг — остальные
    let titles = |f: &Fake| f.c.steps().unwrap().iter().map(|s| (s.title.clone(), s.button)).collect::<Vec<_>>();
    let all = titles(&f);
    assert_eq!((all[0].0.as_str(), all[0].1), ("Проверьте остальные стратегии", "Подобрать"));
    assert!(f.c.steps().unwrap()[0].text.contains("2 из 4") && all[1].0.contains("VPN") && all[2].0.contains("файлы"), "{all:?}");
    f.c.press_step(f.now, 0);
    assert!(f.c.setup().is_none(), "прежний обход ещё включается");
    f.seen.pids = vec![7];
    f.c.finished(f.now, Ok(Some(7)), &f.seen);
    assert!(!f.c.nothing_open());

    // файлы и обновление — поверх шагов, диагностика — вместо них
    f.c.press_step(f.now, 2);
    assert!(f.c.dialog().is_some() && f.c.steps().is_some());
    f.c.answer(f.now, 0);
    // файлы уже вернули — ответ прямо в шаге
    for n in f.c.z.missing_for("general") {
        fs::create_dir_all(f.dir.join(&n).parent().unwrap()).unwrap();
        fs::write(f.dir.join(n), "x").unwrap();
    }
    f.c.press_step(f.now, 2);
    let s = &f.c.steps().unwrap()[2];
    assert!(f.c.dialog().is_none() && s.text.contains("на месте") && s.button.is_empty(), "{}", s.text);
    let i = all.iter().position(|(t, _)| t.contains("новая версия")).unwrap();
    f.c.effects();
    f.c.press_step(f.now, i);
    assert!(f.c.effects().contains(&Effect::FindRelease(Target::Zapret, false)));
    assert!(f.c.steps().unwrap()[i].text.contains("Проверяю") && f.c.steps().unwrap()[i].button.is_empty());
    // GitHub не ответил: ошибка видна в шаге, и её можно повторить
    f.c.release_found(Target::Zapret, false, Err("нет сети".into()));
    assert!(f.c.steps().unwrap()[i].text.contains("нет сети") && f.c.steps().unwrap()[i].button == "Повторить");
    f.c.press_step(f.now, i);
    f.c.release_found(Target::Zapret, false, Ok(zcore::update::Release { version: "0.0.1".into(), url: String::new(), sum: zcore::update::Sum::None }));
    assert!(f.c.steps().unwrap()[i].text.contains("последняя версия") && f.c.steps().unwrap()[i].button.is_empty());
    f.c.effects();
    f.c.press_step(f.now, 1);
    assert_eq!(f.c.effects(), [Effect::ShowDiagnostics]);
    assert!(f.c.steps().is_none() && f.c.nothing_open());

    // без окна — уведомление, шаги ждут; закрыли окно — больше не показываются
    f.begin();
    let e = f.end(&ALL.map(|n| res(n, 0)), false);
    assert!(e.iter().any(|e| matches!(e, Effect::Notify(_, _, s) if s.contains("Откройте программу"))));
    f.c.window_opened();
    assert!(!titles(&f)[0].0.contains("остальные"));
    f.c.window_closed();
    assert!(f.c.steps().is_none());
}

/// Как у людей в жалобах: YouTube и Discord закрыты, а Google и Cloudflare открываются с любой стратегией.
fn split(name: &str, yt: i32, dc: i32) -> PickResult {
    PickResult { yt_ok: yt, dc_ok: dc, yt_max: 12, dc_max: 12, ..res(name, yt + dc + 12) }
}

#[test]
fn google_alone_is_not_success() {
    let mut f = Fake::new("google", "Strategy=general", true);
    f.begin();
    let e = f.end(&ALL.map(|n| split(n, 0, 0)), true);
    assert!(f.c.results().is_none() && e.contains(&start("general")));
    assert!(f.c.steps().is_some() && f.journal().contains("рабочих нет"), "{}", f.journal());
    f.c.close_steps();
    f.seen.pids = vec![7];
    f.c.finished(f.now, Ok(Some(7)), &f.seen);

    // открылся только YouTube: лучшая есть, но про Discord сказано прямо; пустышка — в конце
    f.now = f.now.add_secs(600);
    f.begin();
    f.end(&[split("general", 0, 0), split("general (ALT)", 5, 0), split("general (ALT2)", 11, 0)], true);
    let r = f.c.results().unwrap();
    assert_eq!(r.chosen.as_deref(), Some("general (ALT2)"));
    assert_eq!(r.columns()[..3], ["YouTube", "Discord", "Всего"]);
    let rows = r.rows();
    let texts = |i: usize| rows[i].cells.iter().map(|c| c.text.as_str()).take(3).collect::<Vec<_>>();
    assert_eq!((texts(0), texts(2)), (vec!["11/12", "0/12", "23/36"], vec!["0/12", "0/12", "12/36"]));
    assert!(rows[1].works && !rows[2].works);
    assert!(r.lead().starts_with("Discord не открылся ни с одной стратегией.") && !r.lead().contains("YouTube не открылся"), "{}", r.lead());
    assert!(r.share().contains("23/36 успешно, YouTube 11/12, Discord 0/12, пинг 16/16"), "{}", r.share());
    assert!(f.journal().contains("лучшая — general (ALT2) (YouTube 11/12, Discord 0/12)"));
    f.c.dismiss_results();

    // история помнит оба счёта, а страница «Стратегии» не показывает пустышку как «12/36»
    let h = load_history(&f.history());
    assert_eq!(h[1].results.iter().find(|r| r.name == "general (ALT)"), Some(&PickResult { err: 19, ..split("general (ALT)", 5, 0) }));
    let lines = f.c.strategy_lines(f.now);
    let last = |n: &str| lines.iter().find(|l| l.name == n).unwrap().last.clone();
    assert!(last("general").starts_with("не помогла") && last("general (ALT2)").starts_with("23/36"));
}

/// Историю новой версии читает и прежняя: ей хватает первых 17 столбцов.
#[test]
fn history_stays_readable() {
    let f = Fake::new("columns", "", false);
    save_history(&f.history(), Run { when: when_text(f.now), results: vec![split("general", 11, 12)] }).unwrap();
    let line = fs::read_to_string(f.history()).unwrap();
    let p: Vec<&str> = line.trim_end().split('\t').collect();
    assert_eq!((p.len(), p[9], p[10], p[16], p[17], p[18]), (19, "std", "35", "36", "12", "12"));
    fs::write(f.history(), p[..17].join("\t") + "\r\n").unwrap();
    let old = &load_history(&f.history())[0].results[0];
    assert!(!old.split() && old.works() && old.ok == 35);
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
    let vpn = |fake: Option<&str>| PickCheck { curl: true, tun: Some("Happ".into()), fake: fake.map(Into::into), past: false };
    f.c.setup_checked(vpn(Some("www.youtube.com → 198.18.0.1")));
    assert!(!f.c.setup_warning().unwrap().1);
    f.c.setup_checked(vpn(None));
    assert!(f.c.setup_warning().unwrap().1);
    f.c.accept_tunnel();
    assert_eq!((f.c.setup_warning(), f.c.prefs.get_or("TunAccepted", "")), (None, "Happ".into()));
    f.c.effects();
    f.c.start_pick();
    assert!(matches!(&f.c.effects()[0], Effect::Pick { list, mode: Mode::Dpi, .. } if list.len() == 2));
    // проверки пойдут мимо VPN: предупреждать не о чем, подбор свой, а не окно Flowseal
    let mut f = Fake::new("pastvpn", "", false);
    f.c.open_setup(f.now);
    f.c.setup_checked(PickCheck { past: true, ..vpn(Some("a → 198.18.0.1")) });
    assert!(f.c.setup_warning().is_none() && f.c.setup_past());
    f.c.effects();
    f.c.start_pick();
    assert!(matches!(&f.c.effects()[0], Effect::Pick { flowseal: false, past: true, .. }));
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

/// Проверять можно в самой программе или в окне теста Flowseal; выбор запоминается.
#[test]
fn test_inside_the_app() {
    let mut f = Fake::new("inside", "Strategy=general", false);
    let check = |curl: bool, past: bool| PickCheck { curl, past, ..Default::default() };
    assert!(!f.c.can_flowseal(Some(&check(true, false))), "теста Flowseal нет — выбирать не из чего");
    fs::write(f.dir.join(r"utils\test zapret.ps1"), "x").unwrap();
    assert!(f.c.can_flowseal(None) && f.c.can_flowseal(Some(&check(true, false))));
    assert!(!f.c.can_flowseal(Some(&check(false, false))) && !f.c.can_flowseal(Some(&check(true, true))));

    let mut go = |inside: Option<bool>, check: PickCheck| {
        f.c.open_setup(f.now);
        if let Some(on) = inside {
            f.c.setup_inside(on);
        }
        f.c.setup_checked(check);
        f.c.effects();
        f.c.start_pick();
        let Some(Effect::Pick { flowseal, .. }) = f.c.effects().pop() else { panic!() };
        f.end(&[res("general", 0)], true);
        f.c.close_steps();
        flowseal
    };
    assert!(go(None, check(true, false)), "сначала — как раньше, в окне Flowseal");
    assert!(!go(Some(true), check(true, false)));
    assert!(!go(None, check(true, false)), "запомнилось");
    assert!(go(Some(false), check(true, false)));
    assert!(!go(None, check(true, true)), "мимо VPN — только сама программа");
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
    let out = Outcome { results: vec![res("general", 36), res("general (ALT2)", 36)], report: Some(report.clone()), ..Default::default() };
    let p = conclude(&Zapret::new(&f.dir), out, "general");
    assert_eq!((p.ranked[0].name.as_str(), p.report), ("general (ALT2)", Some(report.clone())));
    // а если с его «лучшей» не открылся ни YouTube, ни Discord — она не первая
    let out = Outcome { results: vec![split("general (ALT2)", 0, 0), split("general", 1, 0)], report: Some(report), ..Default::default() };
    assert_eq!(conclude(&Zapret::new(&f.dir), out, "general (ALT2)").ranked[0].name, "general");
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
