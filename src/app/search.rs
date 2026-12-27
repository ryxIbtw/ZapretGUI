//! Поиск в шапке окна.
use super::engine::with;
use super::stats_page::model;
use crate::{Config, Hit, MainWindow, Search};
use slint::ComponentHandle;
use std::cell::RefCell;
use zcore::control::{Control, Go};

thread_local! {
    /// Куда ведут показанные строки.
    static FOUND: RefCell<Vec<Go>> = const { RefCell::new(Vec::new()) };
}

pub fn connect(ui: &MainWindow) {
    let s = ui.global::<Search>();
    let (find, go) = (ui.as_weak(), ui.as_weak());
    s.on_find(move |q| {
        let Some(ui) = find.upgrade() else { return };
        let mut hits = Vec::new();
        with(|c| hits = c.find(&q));
        ui.global::<Search>().set_hits(model(hits.iter().map(|h| Hit { title: h.title.as_str().into(), place: h.place.as_str().into() })));
        FOUND.set(hits.into_iter().map(|h| h.go).collect());
    });
    s.on_go(move |i| {
        let Some(ui) = go.upgrade() else { return };
        let Some(to) = FOUND.with_borrow(|f| f.get(i as usize).cloned()) else { return };
        match to {
            Go::Page(p) => ui.set_page(p as i32),
            Go::Setting(tab, rare) => {
                ui.global::<Config>().set_tab(tab as i32);
                ui.set_page(6);
                with(|c| c.more |= rare); // и если страница уже открыта — показать другую вкладку
            }
            Go::List(kind) => {
                ui.set_page(2);
                with(|c| c.open_editor(kind));
            }
            Go::GameHelp => with(Control::game_help),
            Go::Strategy(name) => {
                ui.set_page(0);
                with(|c| c.select(&name));
            }
        }
    });
}
