//! Окно «Ни одна стратегия не подошла»: что попробовать дальше, по порядку.
use super::*;
use crate::tf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    /// Это человек делает сам.
    Nothing,
    Pick,
    Diagnostics,
    Files,
    Update,
}

/// Один шаг; пустая кнопка — кнопки нет.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub title: String,
    pub text: String,
    pub button: &'static str,
    act: Act,
}

impl Control {
    pub fn steps(&self) -> Option<&[Step]> {
        self.steps.as_deref()
    }

    /// tested — сколько стратегий проверили; via_vpn — похоже, проверки шли через VPN.
    pub(super) fn nothing_helped(&mut self, tested: usize, via_vpn: bool) {
        let mut v = Vec::new();
        let mut add = |title: String, text: String, button, act| v.push(Step { title, text, button, act });
        let total = self.strategies.len();
        if self.only_home() {
            add(
                t("Похоже на «белые списки»", "It looks like “whitelists”").into(),
                t(
                    "При последней проверке открывались только российские сайты. Если так решил провайдер, обход не поможет: попробуйте другой интернет или подождите.",
                    "At the last check only Russian sites opened. If that's your provider's doing, the bypass can't help: try another connection or wait.",
                )
                .into(),
                "", Act::Nothing,
            );
        }
        if tested < total {
            add(
                t("Проверьте остальные стратегии", "Test the other strategies").into(),
                tf!("Проверено {tested} из {total}.", "{tested} of {total} tested."),
                t("Подобрать", "Find"), Act::Pick,
            );
        }
        add(
            if via_vpn { t("Выключите VPN", "Turn the VPN off") } else { t("Выключите VPN и другие программы обхода", "Turn off VPNs and other bypass programs") }.into(),
            if via_vpn {
                t("Похоже, проверки шли через него, и результат неверный.", "The checks seem to have gone through it, so the result is wrong.")
            } else {
                t("Диагностика покажет, что мешает.", "Diagnostics will show what gets in the way.")
            }
            .into(),
            t("Диагностика", "Diagnostics"), Act::Diagnostics,
        );
        let missing = self.z.missing_for(&self.selected).len();
        if missing > 0 {
            add(
                t("Верните файлы zapret", "Bring the zapret files back").into(),
                tf!("Не хватает файлов: {missing}. Чаще всего их удаляет антивирус.", "Files missing: {missing}. Usually an antivirus removes them."),
                t("Подробнее", "Details"), Act::Files,
            );
        }
        add(
            t("Включите защищённый DNS в браузере", "Turn on secure DNS in your browser").into(),
            t("Провайдер может подменять адреса сайтов. Найдите в настройках браузера «DNS» и включите безопасный DNS-сервер.", "Your provider may spoof site addresses. Search your browser settings for “DNS” and turn on secure DNS.").into(),
            "", Act::Nothing,
        );
        match self.new_zapret() {
            Some(v) => add(
                t("Обновите zapret", "Update zapret").into(),
                tf!("Вышла v{v}: в новых версиях появляются новые стратегии.", "v{v} is out: new versions bring new strategies."),
                t("Обновить", "Update"), Act::Update,
            ),
            None => add(
                t("Проверьте, не вышла ли новая версия zapret", "Check for a new zapret version").into(),
                tf!("В новых версиях появляются новые стратегии. У вас v{}.", "New versions bring new strategies. You have v{}.", self.z.version()),
                t("Проверить", "Check"), Act::Update,
            ),
        }
        add(
            t("Попробуйте интернет с телефона", "Try your phone's internet").into(),
            t("Раздайте его на компьютер и повторите подбор. Если стратегия нашлась, дело в вашем провайдере.", "Share it with the computer and test again. If a strategy is found, your provider is the cause.").into(),
            "", Act::Nothing,
        );
        self.steps = Some(v);
    }

    /// Нажата кнопка шага. Файлы и обновление показываются поверх, поэтому шаги остаются.
    pub fn press_step(&mut self, now: Dt, i: usize) {
        let Some(act) = self.steps.as_ref().and_then(|s| s.get(i)).filter(|s| !s.button.is_empty()).map(|s| s.act) else { return };
        if self.busy() {
            return;
        }
        match act {
            Act::Nothing => {}
            Act::Pick => self.pick_again(now),
            Act::Diagnostics => {
                self.steps = None;
                self.out.push(Effect::ShowDiagnostics);
            }
            Act::Files => {
                if let Some(text) = self.verify_files() {
                    self.files_step(text);
                }
            }
            Act::Update => self.find_release(Target::Zapret, false),
        }
    }

    pub fn pick_again(&mut self, now: Dt) {
        if !self.busy() {
            self.steps = None;
            self.open_setup(now);
        }
    }

    pub fn close_steps(&mut self) {
        self.steps = None;
    }

    /// Ответ на нажатую кнопку — в самом шаге: строку внизу окна под шагами плохо видно. Пустая кнопка — делать больше нечего.
    fn answer_step(&mut self, act: Act, text: String, button: &'static str) {
        if let Some(s) = self.steps.iter_mut().flatten().find(|s| s.act == act) {
            (s.text, s.button) = (text, button);
        }
    }

    pub(super) fn files_step(&mut self, text: String) {
        self.answer_step(Act::Files, text, "");
    }

    pub(super) fn update_step(&mut self, text: String, button: &'static str) {
        self.answer_step(Act::Update, text, button);
    }
}
