//! Окно с вопросом: обновления, резервная копия, «Удалить всё» и другое.
use super::engine::with;
use super::home_page::put;
use crate::{Dialog, MainWindow, StepItem, Steps, Tour};
use slint::ComponentHandle;
use zcore::control::Control;
use zcore::dt::Dt;

pub fn connect(ui: &MainWindow) {
    ui.global::<Dialog>().on_answer(|i| with(|c| c.answer(Dt::now(), i.max(0) as usize)));
    let s = ui.global::<Steps>();
    s.on_press(|i| with(|c| c.press_step(Dt::now(), i.max(0) as usize)));
    s.on_again(|| with(|c| c.pick_again(Dt::now())));
    s.on_close(|| with(Control::close_steps));
    ui.global::<Tour>().on_done(|pick| with(|c| c.tour_done(Dt::now(), pick)));
}

pub fn sync(ui: &MainWindow, c: &Control) {
    let d = ui.global::<Dialog>();
    if let Some(x) = c.dialog() {
        d.set_title(x.title.as_str().into());
        d.set_text(x.text.as_str().into());
        d.set_danger(x.danger);
        put(d.get_buttons(), |m| d.set_buttons(m), x.buttons.iter().map(|b| (*b).into()).collect());
    }
    d.set_open(c.dialog().is_some());
    let s = ui.global::<Steps>();
    if let Some(all) = c.steps() {
        s.set_busy(c.busy());
        let item = |x: &zcore::control::Step| StepItem { title: x.title.as_str().into(), text: x.text.as_str().into(), button: x.button.into() };
        put(s.get_items(), |m| s.set_items(m), all.iter().map(item).collect());
    }
    s.set_open(c.steps().is_some());
    ui.global::<Tour>().set_open(c.tour());
}
