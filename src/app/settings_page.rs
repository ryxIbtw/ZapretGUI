//! Страница «Настройки» и маленькое окно с вопросом.
use super::engine::with;
use super::home_page::{Same, put};
use super::stats_page::model;
use crate::{Choice, Config, MainWindow, Question, SettingRow};
use slint::{ComponentHandle, Model};
use zcore::control::{Ask, Control, Look, TABS, key_name};

/// Образцы для «Своего цвета» — те же, что в версии на C#.
const SAMPLES: [u32; 24] = [
    0xEF4444, 0xF97316, 0xF59E0B, 0xEAB308, 0x84CC16, 0x22C55E, 0x10B981, 0x14B8A6, 0x06B6D4, 0x0EA5E9, 0x3B82F6, 0x6366F1,
    0x8B5CF6, 0xA855F7, 0xD946EF, 0xEC4899, 0xF43F5E, 0xFB7185, 0xFDBA74, 0xFDE047, 0x86EFAC, 0x67E8F9, 0x93C5FD, 0xC4B5FD,
];

impl Same for SettingRow {
    fn same(&self, b: &Self) -> bool {
        (&self.name, &self.help, &self.hint, self.kind, self.on, &self.value) == (&b.name, &b.help, &b.hint, b.kind, b.on, &b.value)
            && self.choices.iter().eq(b.choices.iter())
    }
}

pub fn connect(ui: &MainWindow) {
    let s = ui.global::<Config>();
    s.on_opened(|| with(|_| {}));
    let (press, choose) = (ui.as_weak(), ui.as_weak());
    let tab = |ui: &slint::Weak<MainWindow>| ui.upgrade().map_or(0, |ui| ui.global::<Config>().get_tab() as usize);
    s.on_press(move |i| {
        let tab = tab(&press);
        with(|c| if let Some(r) = c.settings(tab).get(i as usize) { c.press_setting(r.id) });
    });
    s.on_choose(move |i, n| {
        let tab = tab(&choose);
        with(|c| if let Some(r) = c.settings(tab).get(i as usize) { c.choose_setting(r.id, n as usize) });
    });

    let q = ui.global::<Question>();
    q.set_samples(model(SAMPLES.map(|c| slint::Color::from_argb_encoded(0xFF00_0000 | c))));
    q.on_accept(|a, b| with(|c| c.accept_prompt(&[a.into(), b.into()])));
    q.on_sample(|i| with(|c| c.accept_prompt(&[format!("{:06X}", SAMPLES[i as usize % SAMPLES.len()])])));
    q.on_key(|| with(|c| if let Some((m, k)) = pressed() { c.hotkey_pressed(m, k) }));
    q.on_off(|| with(Control::hotkey_off));
    q.on_cancel(|| with(Control::close_prompt));
}

/// Какое сочетание сейчас нажато. Спрашивается у Windows: буква в событии зависит от раскладки, а код клавиши — нет.
fn pressed() -> Option<(u32, u32)> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    let down = |k: u16| unsafe { GetKeyState(i32::from(k)) } < 0;
    let mods = [(VK_MENU, 1), (VK_CONTROL, 2), (VK_SHIFT, 4), (VK_LWIN, 8), (VK_RWIN, 8)];
    let mods = mods.iter().filter(|(k, _)| down(*k)).fold(0, |m, (_, bit)| m | bit);
    (0x13..0xFF).find(|k| key_name(u32::from(*k)).is_some() && down(*k)).map(|k| (mods, u32::from(k)))
}

pub fn sync(ui: &MainWindow, c: &Control) {
    if ui.get_page() == 6 {
        let s = ui.global::<Config>();
        put(s.get_tabs(), |m| s.set_tabs(m), TABS.map(|t| t.get().into()).into());
        let row = |r: zcore::control::Row| {
            let (kind, on, value, choices) = match r.look {
                Look::Switch(on) => (0, on, String::new(), vec![]),
                Look::Choice(v, all) => (1, false, v.split(" — ").next().unwrap_or_default().into(), all),
                Look::Button(v) => (2, false, v, vec![]),
            };
            let choices = model(choices.into_iter().map(|(text, on)| Choice { text: text.into(), on }));
            SettingRow { name: r.name.into(), help: r.id.help().into(), hint: r.hint.into(), kind, on, value: value.into(), choices }
        };
        put(s.get_rows(), |m| s.set_rows(m), c.settings(s.get_tab() as usize).into_iter().map(row).collect());
    }
    let q = ui.global::<Question>();
    if let Some(p) = c.prompt() {
        q.set_title(p.title.into());
        q.set_hint(p.hint.into());
        put(q.get_labels(), |m| q.set_labels(m), p.labels.iter().map(|s| (*s).into()).collect());
        put(q.get_values(), |m| q.set_values(m), p.values.iter().map(|s| s.as_str().into()).collect());
        q.set_error(p.error.as_str().into());
        q.set_color(p.ask == Ask::Color);
        q.set_hotkey(p.ask == Ask::Hotkey);
    }
    q.set_open(c.prompt().is_some());
}
