//! Редактор цветов: показывает выбранное сразу, сохраняет по кнопке.
use super::engine::with_app;
use super::look;
use super::stats_page::model;
use crate::{MainWindow, Preset, Scheme as Box, Theme};
use slint::{Color, ComponentHandle, Weak};
use std::cell::Cell;
use zcore::lang::t;
use zcore::theme::{Colors, Rgb, Scheme};

thread_local! {
    static DRAFT: Cell<Option<Scheme>> = const { Cell::new(None) };
}

fn ink(c: Rgb) -> Color {
    Color::from_argb_encoded(0xFF00_0000 | c.0)
}

/// Готовые схемы: с них проще начать.
fn presets() -> [(&'static str, Scheme); 5] {
    let s = |bg, surface, text, accent| Scheme { bg: Rgb(bg), surface: Rgb(surface), text: Rgb(text), accent: Rgb(accent) };
    [
        (t("Изумруд", "Emerald"), s(0x14171C, 0x1D2127, 0xF1F3F5, 0x34D399)),
        (t("Неон", "Neon"), s(0x10141F, 0x1A2030, 0xEEF2FF, 0x4D9FFF)),
        (t("Аметист", "Amethyst"), s(0x17141F, 0x221E2D, 0xF4F1FA, 0xA78BFA)),
        (t("Янтарь", "Amber"), s(0x1A1714, 0x25211C, 0xF7F2EA, 0xFBBF24)),
        (t("Светлая", "Light"), s(0xF3F5F8, 0xFFFFFF, 0x17181C, 0x047857)),
    ]
}

fn show(ui: &MainWindow, s: Scheme, moved: bool) {
    DRAFT.set(Some(s));
    let b = ui.global::<Box>();
    b.set_colors(model(s.list().map(ink)));
    b.set_codes(model(s.list().map(|c| c.hex().into())));
    if moved {
        b.set_rev(b.get_rev() + 1);
    }
    look::set_theme(&ui.global::<Theme>(), &s.colors());
}

/// Начинает с того, что сейчас на экране.
pub fn open(ui: &MainWindow, now: &Colors) {
    let b = ui.global::<Box>();
    b.set_presets(model(presets().map(|(name, s)| Preset { name: name.into(), colors: model(s.list().map(ink)) })));
    show(ui, Scheme { bg: now.bg, surface: now.surface, text: now.text, accent: now.accent }, true);
    b.set_open(true);
}

fn change(ui: &Weak<MainWindow>, i: i32, c: Rgb) {
    if let (Some(ui), Some(s)) = (ui.upgrade(), DRAFT.get()) {
        let mut all = s.list();
        all[i.clamp(0, 3) as usize] = c;
        show(&ui, Scheme::from_list(all), false);
    }
}

pub fn connect(ui: &MainWindow) {
    let b = ui.global::<Box>();
    let [slide, code, preset, save, cancel] = [(); 5].map(|()| ui.as_weak());
    b.on_change(move |i, c| change(&slide, i, Rgb(c.as_argb_encoded() & 0xFF_FFFF)));
    b.on_code(move |i, text| {
        let c = Rgb::from_hex(&text);
        if let Some(c) = c {
            change(&code, i, c);
        }
        c.is_some()
    });
    b.on_preset(move |i| {
        if let (Some(ui), Some((_, s))) = (preset.upgrade(), presets().get(i as usize)) {
            show(&ui, *s, true);
        }
    });
    b.on_save(move || {
        close(&save);
        if let Some(s) = DRAFT.take() {
            with_app(|a| a.c.save_scheme(s));
        }
        with_app(|a| a.repaint());
    });
    b.on_cancel(move || {
        close(&cancel);
        DRAFT.set(None);
        with_app(|a| a.repaint());
    });
}

fn close(ui: &Weak<MainWindow>) {
    if let Some(ui) = ui.upgrade() {
        ui.global::<Box>().set_open(false);
    }
}
