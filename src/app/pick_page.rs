//! Окна подбора и страница «Стратегии»: состояние программы — в окно, кнопки — обратно.
use zcore::{lang::t, tf};
use super::engine::{App, with, with_app};
use super::home_page::{Same, put, tone};
use super::stats_page::model;
use super::tray;
use crate::{Choice, MainWindow, Own, Pick, PickCell, PickRow, Strategies, StrategyItem};
use slint::{ComponentHandle, Model};
use std::cell::{Cell, RefCell};
use zcore::control::{Control, EditKind, Results};
use zcore::dt::Dt;
use zcore::flow_test::Mode;
use zcore::sys;

thread_local! {
    /// Окно «Своя стратегия»: название, текст и что не так.
    static OWN: RefCell<Option<[String; 3]>> = const { RefCell::new(None) };
    /// При каком журнале и каких заметках заполнена страница «Стратегии».
    static SHOWN: Cell<Option<(u32, u32)>> = const { Cell::new(None) };
}

impl Same for PickRow {
    fn same(&self, b: &Self) -> bool {
        (&self.name, &self.place, self.tie, self.works, self.chosen) == (&b.name, &b.place, b.tie, b.works, b.chosen)
            && self.cells.iter().eq(b.cells.iter())
            && self.dots.iter().eq(b.dots.iter())
    }
}

/// Открыто окно «Своя стратегия».
pub fn own_open() -> bool {
    OWN.with_borrow(Option::is_some)
}

pub fn connect(ui: &MainWindow) {
    SHOWN.set(None);
    let p = ui.global::<Pick>();
    p.on_flip(|i| with(|c| c.setup_flip(i as usize)));
    p.on_all(|on| with(|c| c.setup_all(on)));
    p.on_only_quick(|| with(Control::setup_quick));
    p.on_mode(|dpi| with(|c| c.setup_mode(if dpi { Mode::Dpi } else { Mode::Standard })));
    p.on_show_details(|on| with(|c| c.setup_details(on)));
    p.on_set_inside(|on| with(|c| c.setup_inside(on)));
    p.on_accept_vpn(|| with(Control::accept_tunnel));
    p.on_start(|| with(Control::start_pick));
    p.on_close(|| with(Control::close_setup));
    p.on_choose(|i| with(|c| c.choose_result(i as usize)));
    p.on_apply(|| with(Control::apply_result));
    p.on_dismiss(|| with(Control::dismiss_results));
    p.on_open_report(|| {
        with(|c| {
            if let Some(r) = c.results().and_then(|r| r.report.as_ref()) {
                sys::open_unelevated(&r.to_string_lossy());
            }
        })
    });
    p.on_copy(|| {
        with_app(|a| {
            if let Some(text) = a.c.results().map(Results::share) {
                copy(a, &text, t("Результаты скопированы", "Results copied"));
            }
        })
    });
    let s = ui.global::<Strategies>();
    s.on_opened(|| with(|_| {}));
    s.on_favorite(|i| with(|c| c.flip_favorite(i as usize)));
    s.on_note(|i, text| with(|c| c.set_note(i as usize, &text)));
    s.on_do_more(|i| {
        with(|c| match i {
            0 => open_own(c),
            1 => c.open_editor(EditKind::Targets),
            2 => c.open_compare(Dt::now()),
            _ => c.restore_prev(),
        })
    });
    let o = ui.global::<Own>();
    o.on_close(|| {
        OWN.take();
        with(|_| {});
    });
    o.on_save(|name, body, use_it| {
        with(|c| match c.save_own(&name, &body, use_it) {
            Ok(()) => drop(OWN.take()),
            Err(e) => OWN.with_borrow_mut(|o| if let Some(o) = o { o[2] = e }),
        })
    });
    OWN.take();
    s.on_last_pick(|| with(Control::show_last_pick));
    s.on_select(|i| {
        with(|c| {
            if let Some(name) = c.strategies.get(i as usize).cloned() {
                c.select(&name);
            }
        })
    });
}

/// Своя копия выбранной стратегии; если выбрана уже своя, правится она сама.
fn open_own(c: &mut Control) {
    match c.z.strategy_text(&c.selected) {
        Ok(text) => {
            let name = if zcore::zapret::is_own(&text) { c.selected.clone() } else { c.z.own_name(&c.selected) };
            OWN.set(Some([name, text, String::new()]));
        }
        Err(e) => c.say(tf!("Стратегия не читается: {e}", "Could not read the strategy: {e}"), true),
    }
}

pub fn copy(a: &App, text: &str, done: &str) {
    let ok = sys::copy_text(tray::window_handle(), text);
    a.say(if ok { done } else { t("Не удалось скопировать: буфер обмена занят другой программой", "Could not copy: another program is using the clipboard") }, !ok);
}

pub fn sync(ui: &MainWindow, c: &mut Control) {
    let p = ui.global::<Pick>();
    p.set_setup(c.setup().is_some());
    if let Some(s) = c.setup() {
        let curl = s.check.as_ref().is_none_or(|c| c.curl);
        let (n, min) = c.setup_count();
        p.set_ready(s.check.is_some());
        p.set_dpi(s.mode == Mode::Dpi && curl);
        p.set_can_dpi(curl);
        p.set_note(if c.setup_past() {
            t("Включён VPN. Проверки пойдут мимо него, поэтому он не помешает, а подбор пройдёт прямо в программе.", "A VPN is on. The checks will go past it, so it won't get in the way, and the test will run inside the app.")
        } else {
            ""
        }.into());
        let can = c.can_flowseal(s.check.as_ref());
        p.set_can_inside(can);
        p.set_inside(s.inside);
        p.set_lead(if can && !s.inside {
            t("Откроется окно теста Flowseal: он по очереди включит выбранные стратегии и проверит каждую. Ничего нажимать в нём не нужно. \
             Интернет может ненадолго прерываться.", "Flowseal's test window will open: it turns on the chosen strategies one by one and checks each. You don't need to press anything there. The connection may drop briefly.")
        } else {
            t("Программа по очереди включит выбранные стратегии и проверит каждую. Интернет может ненадолго прерываться.", "The app turns on the chosen strategies one by one and checks each. The connection may drop briefly.")
        }.into());
        let (sites, own) = s.sites;
        p.set_sites(tf!("{}: {sites}. HTTP, TLS 1.2, TLS 1.3 и пинг", "{}: {sites}. HTTP, TLS 1.2, TLS 1.3 and ping", if own { t("сайты из targets.txt", "sites from targets.txt") } else { t("стандартные сайты Flowseal", "Flowseal's default sites") }).into());
        p.set_selected(n as i32);
        let dpi = if p.get_dpi() && !s.details { t("  ·  режим DPI", "  ·  DPI mode") } else { "" };
        p.set_count(tf!("Выбрано: {n}  ·  примерно до {min} мин{dpi}", "Selected: {n}  ·  up to about {min} min{dpi}").into());
        p.set_details(s.details);
        let (all, quick) = c.setup_choice();
        p.set_all_on(all);
        p.set_quick_on(quick);
        let (n, min) = (c.strategies.len(), c.setup_minutes(c.strategies.len()));
        p.set_all_hint(tf!("стратегий: {n}, примерно до {min} мин. Самый точный выбор", "{n} strategies, up to about {min} min. The most accurate choice").into());
        let (n, min) = (s.quick.len(), c.setup_minutes(s.quick.len()));
        p.set_quick_hint(if n >= 2 {
            tf!("{n} лучших по прошлым подборам, статистике и избранному, примерно до {min} мин", "{n} best by past tests, statistics and favorites, up to about {min} min")
        } else {
            t("появится, когда программа узнает, какие стратегии у вас работают", "appears once the app knows which strategies work for you").into()
        }.into());
        p.set_quick(s.quick.len() as i32);
        let (text, accept) = c.setup_warning().unwrap_or_default();
        p.set_warning(text.into());
        p.set_can_accept(accept);
        let items = c.strategies.iter().zip(&s.on).map(|(n, on)| Choice { text: n.as_str().into(), on: *on }).collect();
        put(p.get_items(), |m| p.set_items(m), items);
    }
    p.set_results(c.results().is_some());
    if let Some(r) = c.results() {
        p.set_title(r.title().into());
        p.set_result_lead(r.lead().into());
        p.set_vpn(if r.via_vpn {
            t("Похоже, проверки шли через VPN: пинг до YouTube и Google — 0 мс. Тогда рабочими выглядят почти все стратегии. \
             Лучше выключить VPN и подобрать заново.", "It looks like the checks went through a VPN: ping to YouTube and Google is 0 ms. Then almost every strategy seems to work. Better turn the VPN off and test again.")
        } else {
            ""
        }.into());
        put(p.get_columns(), |m| p.set_columns(m), r.columns().into_iter().map(Into::into).collect());
        let row = |x: zcore::control::ResultRow| PickRow {
            chosen: r.chosen.as_ref() == Some(&x.name),
            name: x.name.into(),
            place: x.place.into(),
            tie: x.tie,
            works: x.works,
            cells: model(x.cells.into_iter().map(|c| PickCell { text: c.text.into(), tone: tone(c.tone) })),
            dots: model(x.dots.into_iter().map(|d| d.unwrap_or(-1))),
        };
        put(p.get_rows(), |m| p.set_rows(m), r.rows().into_iter().map(row).collect());
        p.set_has_choice(r.chosen.is_some());
        p.set_has_report(r.report.is_some());
        p.set_old(r.old.is_some());
    }
    let o = ui.global::<Own>();
    OWN.with_borrow(|x| {
        if let Some([name, body, error]) = x {
            o.set_name(name.as_str().into());
            o.set_body(body.as_str().into());
            o.set_error(error.as_str().into());
        }
        o.set_open(x.is_some());
    });
    if ui.get_page() == 1 {
        let s = ui.global::<Strategies>();
        let mut more = vec![t("Своя стратегия…", "Own strategy…").to_string(), t("Сайты для проверки…", "Test sites…").into(), tf!("Сравнить «{}» с другой…", "Compare “{}” with another…", c.selected)];
        more.extend(c.prev_strategy().map(|p| tf!("Вернуть прошлую: {p}", "Back to the previous: {p}")));
        put(s.get_more(), |m| s.set_more(m), more.into_iter().map(|t| Choice { text: t.into(), on: false }).collect());
    }
    let now = Some((c.journal_len, c.pages_rev));
    if ui.get_page() == 1 && SHOWN.replace(now) != now {
        let s = ui.global::<Strategies>();
        let lines = c.strategy_lines(Dt::now()).into_iter().map(|l| StrategyItem {
            name: l.name.into(),
            favorite: l.favorite,
            current: l.current,
            month: l.month.text.into(),
            month_tone: tone(l.month.tone),
            last: l.last.into(),
            note: l.note.into(),
        });
        put(s.get_items(), |m| s.set_items(m), lines.collect());
    }
}
