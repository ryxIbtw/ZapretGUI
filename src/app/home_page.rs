//! Данные главной страницы: из состояния программы — в карточки окна, и кнопки окна — обратно.
use super::engine::{with, with_app};
use super::pick_page;
use super::stats_page::model;
use zcore::{lang::t, sys, tf};
use crate::{Bar, Choice, DiagRow, Event, Home, HomeTile, JournalRow, Site, StepItem, StrategyItem};
use slint::{ComponentHandle, Model, ModelRc};
use std::cell::Cell;
use zcore::control::{BannerAction, Control, EditKind, Tile, Tone};
use zcore::dt::Dt;
use zcore::stats::{Service, View};

thread_local! {
    /// Что уже показано на медленно меняющихся карточках: запись журнала и проверка.
    static SHOWN: Cell<(u32, Option<Dt>)> = const { Cell::new((0, None)) };
}

/// Меняет список в окне, только если он стал другим: иначе открытое меню перерисовывалось бы каждые две секунды.
pub fn put<T: Same + Clone + 'static>(old: ModelRc<T>, set: impl FnOnce(ModelRc<T>), new: Vec<T>) {
    if old.row_count() != new.len() || !old.iter().zip(&new).all(|(a, b)| a.same(b)) {
        set(model(new));
    }
}

fn rows<T>(it: impl IntoIterator<Item = T>) -> Vec<T> {
    it.into_iter().collect()
}

pub trait Same {
    fn same(&self, b: &Self) -> bool;
}
macro_rules! same {
    ($($t:ty),*) => { $(impl Same for $t { fn same(&self, b: &Self) -> bool { self == b } })* };
}
same!(i32, Bar, Choice, Event, Site, DiagRow, JournalRow, StrategyItem, StepItem, slint::SharedString);
impl Same for HomeTile {
    fn same(&self, b: &Self) -> bool {
        (&self.name, self.on, &self.value) == (&b.name, b.on, &b.value) && self.choices.iter().eq(b.choices.iter())
    }
}

/// Показать заново и то, что меняется редко: открыли окно или сменили язык.
pub fn forget() {
    SHOWN.set((0, None));
}

pub fn connect(h: &Home) {
    forget();
    h.on_power(|| with(Control::toggle));
    h.on_step(|d| with(|c| c.step(d > 0)));
    h.on_check(|| with(Control::check_now));
    h.on_choose_strategy(|i| {
        with(|c| {
            if let Some((name, _)) = c.menu_order().get(i as usize).cloned() {
                c.select(&name);
            }
        })
    });
    h.on_flip(|i| with(|c| if let Some(t) = c.tiles().get(i as usize) { c.flip(*t) }));
    h.on_choose(|i, n| with(|c| if let Some(t) = c.tiles().get(i as usize) { c.choose(*t, n as usize) }));
    h.on_close_banner(|| with(Control::close_banner));
    h.on_banner_action(|| with(|c| c.banner_action(Dt::now())));
    h.on_pick(|| with(|c| c.open_setup(Dt::now())));
    h.on_flip_theme(|| with(|c| c.flip_theme(sys::windows_light())));
    h.on_press_version(|| with(Control::press_version));
    h.on_stop_pick(|| with(Control::cancel_pick));
    h.on_take_best(|| with(Control::take_best));
    h.on_choose_profile(|i| {
        with(|c| match c.profiles().get(i.max(0) as usize) {
            Some(p) => c.apply_profile(&p.name.clone()),
            None => c.open_editor(EditKind::Profiles),
        })
    });
    h.on_error_button(|i| {
        with_app(|a| match i {
            0 => {
                let text = a.window().map(|ui| ui.global::<Home>().get_error_text()).unwrap_or_default();
                pick_page::copy(a, &text, t("Причина скопирована", "The reason is copied"));
            }
            1 => a.window().into_iter().for_each(|ui| ui.set_page(4)),
            _ => a.c.open_setup(Dt::now()),
        })
    });
    h.on_pause(|i| with(|c| c.choose_pause(Dt::now(), i.max(0) as usize)));
}

pub fn tone(t: Tone) -> i32 {
    match t {
        Tone::Plain => 0,
        Tone::Muted => 1,
        Tone::Accent => 2,
        Tone::Good => 3,
        Tone::Warn => 4,
        Tone::Danger => 5,
    }
}

/// То, что есть и в окне, и в мини-панели.
pub fn sync_common(h: &Home, c: &Control) {
    let head = c.headline();
    h.set_title(head.title.into());
    h.set_testing(head.sub.lines().next().unwrap_or_default().into());
    h.set_subtitle(head.sub.into());
    h.set_title_tone(tone(head.tone));
    h.set_on(c.running());
    h.set_busy(c.busy());
    h.set_checking(c.checking() || c.check_soon());
    h.set_progress(c.pick_progress().unwrap_or(-1.0));
    h.set_can_take(c.can_take());
    h.set_strategy(c.selected.as_str().into());
    put(h.get_strategies(), |m| h.set_strategies(m), rows(c.menu_order().into_iter().map(|(name, fav)| Choice {
        on: name == c.selected,
        text: if fav { format!("★  {name}") } else { name }.into(),
    })));

    let site = |s: Service, name: &str| match c.site_card(s) {
        Some((part, text)) => Site { name: name.into(), text: text.into(), tone: if part >= 0.99 { 3 } else if part > 0.0 { 4 } else { 5 } },
        None => Site { name: name.into(), text: "".into(), tone: 1 },
    };
    put(h.get_sites(), |m| h.set_sites(m), rows([site(Service::YouTube, "YouTube"), site(Service::Discord, "Discord")]));
}

pub fn sync(h: &Home, c: &mut Control) {
    sync_common(h, c);
    h.set_version(c.new_zapret().map_or_else(|| format!("zapret v{}", c.z.version()), |v| format!("↑ zapret v{v}")).into());
    h.set_new_version(c.new_zapret().is_some());
    h.set_simple(c.simple());
    let (all, cur) = (c.profiles(), c.current_profile().unwrap_or_default());
    h.set_profile(all.iter().find(|p| p.name == cur).map_or(t("Без профиля", "No profile"), |p| &p.name).into());
    let list = all.iter().map(|p| Choice { text: p.name.as_str().into(), on: p.name == cur });
    put(h.get_profiles(), |m| h.set_profiles(m), list.chain([Choice { text: t("Настроить профили…", "Manage profiles…").into(), on: false }]).collect());
    let pause = c.pause_choices().into_iter().map(|(text, _)| Choice { text: text.into(), on: false });
    put(h.get_pause_choices(), |m| h.set_pause_choices(m), pause.collect());
    put(h.get_actions(), |m| h.set_actions(m), c.actions().into_iter().map(|i| i as i32).collect());
    put(h.get_own(), |m| h.set_own(m), rows(c.own_cards().into_iter().map(|(name, ok, text)| Site {
        name: name.into(),
        text: text.into(),
        tone: match ok {
            Some(true) => 3,
            Some(false) => 5,
            None => 1,
        },
    })));
    h.set_checked_at(c.checked_at().map(|at| at.ru()[11..].to_string()).unwrap_or_default().into());
    put(h.get_details(), |m| h.set_details(m), rows(c.site_details().into_iter().map(|(name, ms)| Site {
        name: name.into(),
        text: ms.map_or(t("не открылся", "failed").into(), |ms| tf!("{ms} мс", "{ms} ms")).into(),
        tone: if ms.is_some() { 3 } else { 5 },
    })));

    match c.top_banner() {
        Some((b, more)) => {
            h.set_banner(if more > 0 { tf!("{}   (и ещё {more})", "{}   (and {more} more)", b.text) } else { b.text.clone() }.into());
            h.set_banner_button(match b.action {
                Some(BannerAction::StartService) => t("Запустить", "Start"),
                Some(BannerAction::Pick) => t("Подобрать", "Find"),
                Some(BannerAction::Ws) => "YouTube WS",
                Some(BannerAction::Diagnostics) => t("Подробнее", "Details"),
                Some(BannerAction::Update(_)) => t("Обновить", "Update"),
                Some(BannerAction::TryOff) => t("Проверить", "Check"),
                None => "",
            }.into());
            h.set_banner_tone(tone(b.tone));
        }
        None => h.set_banner("".into()),
    }

    put(h.get_tiles(), |m| h.set_tiles(m), rows(c.tiles().into_iter().map(|tile| {
        let choices = c.choices(tile);
        let hint = match tile {
            Tile::Autostart => t("включится сам, как служба", "turns on by itself, as a service"),
            Tile::Watchdog => t("перезапуск, если обход упал", "restart if the bypass crashes"),
            Tile::Ws => t("чинит загрузку видео", "fixes video loading"),
            Tile::Game => t("для заблокированных игр", "for blocked games"),
            Tile::Ipset => t("обход по IP-адресам", "bypass by IP address"),
            Tile::GuiStart => t("сразу свёрнутой в трей", "minimized to tray"),
            Tile::CloseToTray => t("выход — через значок в трее", "quit via the tray icon"),
        };
        HomeTile {
            name: tile.name().into(),
            hint: hint.into(),
            on: c.tile_on(tile),
            value: choices.iter().find(|(_, on)| *on).map(|(s, _)| s.split(" — ").next().unwrap_or(s)).unwrap_or_default().into(),
            choices: model(choices.into_iter().map(|(text, on)| Choice { text: text.into(), on })),
        }
    })));

    let now = (c.journal_len, c.checked_at());
    if SHOWN.replace(now) != now {
        slow(h, c);
    }
}

/// Полоса «Сегодня» и последние события: читаются с диска, поэтому только когда появилось новое.
fn slow(h: &Home, c: &mut Control) {
    let now = Dt::now();
    let (recs, text) = c.today(now);
    let from = now.date();
    let v = View { recs: &recs, from, to: from.add_days(1), now };
    put(h.get_today(), |m| h.set_today(m), rows(v.segments(Service::Both).into_iter().map(|s| Bar {
        x: (s.from.since(from) / 86400.0) as f32,
        w: (s.to.since(s.from) / 86400.0) as f32,
        kind: s.kind as i32,
        name: Default::default(),
    })));
    h.set_today_text(text.unwrap_or_else(|| t("проверок с включённым обходом ещё не было", "no checks with the bypass on yet").into()).into());
    // «07.12.2026 22:24:04   текст» → «22:24» и «текст»
    let lines = c.journal.read();
    put(h.get_events(), |m| h.set_events(m), rows(lines.iter().rev().take(6).map(|l| Event {
        time: l.get(11..16).unwrap_or_default().into(),
        text: l.get(19..).unwrap_or(l).trim().into(),
    })));
}

/// Короткая строка внизу, сама исчезает.
pub fn say(h: &Home, text: &str, error: bool) {
    h.set_hint(text.into());
    h.set_hint_error(error);
    h.set_hint_no(h.get_hint_no() + 1);
}

pub fn failed(h: &Home, title: &str, text: &str) {
    if text.chars().count() <= 90 && !text.contains('\n') {
        return say(h, text, true);
    }
    show_error(h, title, text, false);
}

/// Обход не включился: причина и кнопки, даже если она короткая.
pub fn not_started(h: &Home, title: &str, text: &str) {
    show_error(h, title, text, true);
}

fn show_error(h: &Home, title: &str, text: &str, bypass: bool) {
    h.set_error_title(title.into());
    h.set_error_bypass(bypass);
    h.set_error_text(text.into());
}
