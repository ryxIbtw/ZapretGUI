//! Удобства: простой режим, кнопки внизу главной, знакомство и профили для сетей.
use super::*;
use crate::profile::Profile;
use crate::tf;

/// Кнопки внизу главной: ключ в настройках и название. Порядок знает и окно (ui/home.slint).
pub const ACTIONS: [(&str, Text); 7] = [
    ("lists", Text("Списки", "Lists")),
    ("diag", Text("Диагностика", "Diagnostics")),
    ("journal", Text("Журнал", "Log")),
    ("stats", Text("Статистика", "Statistics")),
    ("strategies", Text("Стратегии", "Strategies")),
    ("check", Text("Проверить сайт", "Check a site")),
    ("pause", Text("Пауза", "Pause")),
];
const DEFAULT_ACTIONS: &str = "lists,diag,journal";
const MAX_ACTIONS: usize = 3;

impl Control {
    /// Простой режим: только большая кнопка и состояние.
    pub fn simple(&self) -> bool {
        self.prefs.flag("Simple", false)
    }

    pub(super) fn set_simple(&mut self, on: bool) {
        self.save("Simple", if on { "1" } else { "0" });
        self.log(if on { t("Простой режим включён", "Simple mode on") } else { t("Простой режим выключен", "Simple mode off") });
        self.out.push(Effect::Layout);
    }

    // ---------- кнопки внизу главной ----------

    /// Номера выбранных кнопок в `ACTIONS`.
    pub fn actions(&self) -> Vec<usize> {
        let mut v = Vec::new();
        for key in split(&self.prefs.get_or("Actions", DEFAULT_ACTIONS), ',') {
            if let Some(i) = ACTIONS.iter().position(|(k, _)| *k == key.trim())
                && !v.contains(&i)
            {
                v.push(i);
            }
        }
        v.truncate(MAX_ACTIONS);
        v
    }

    /// Щелчок по кнопке в списке: добавить или убрать. Четвёртая вытесняет самую старую, последняя строка — «по умолчанию».
    pub(super) fn flip_action(&mut self, i: usize) {
        if i >= ACTIONS.len() {
            return self.save("Actions", DEFAULT_ACTIONS);
        }
        let mut v = self.actions();
        match v.iter().position(|x| *x == i) {
            Some(at) => drop(v.remove(at)),
            None => v.push(i),
        }
        let v: Vec<&str> = v[v.len().saturating_sub(MAX_ACTIONS)..].iter().map(|i| ACTIONS[*i].0).collect();
        self.save("Actions", &v.join(","));
    }

    /// Что предлагает кнопка «Пауза»: минуты; 0 — включить сейчас. Пусто — обход и так выключен.
    pub fn pause_choices(&self) -> Vec<(&'static str, i64)> {
        if self.busy() {
            vec![]
        } else if self.paused_until().is_some() {
            vec![(t("Включить сейчас", "Resume now"), 0)]
        } else if self.is_active() {
            vec![(t("на 15 минут", "for 15 minutes"), 15), (t("на 1 час", "for 1 hour"), 60), (t("на 3 часа", "for 3 hours"), 180)]
        } else {
            vec![]
        }
    }

    pub fn choose_pause(&mut self, now: Dt, i: usize) {
        match self.pause_choices().get(i) {
            Some((_, 0)) => self.resume(now),
            Some((_, min)) => self.pause(now, *min),
            None => {}
        }
    }

    // ---------- знакомство ----------

    pub fn tour(&self) -> bool {
        !self.prefs.flag("WelcomeShown", false)
    }

    /// pick — сразу перейти к подбору.
    pub fn tour_done(&mut self, now: Dt, pick: bool) {
        self.save("WelcomeShown", "1");
        if pick {
            self.open_setup(now);
        }
    }

    // ---------- профили для сетей ----------

    /// «ключ|профиль;…»; в ключе черта не встречается, но делим всё равно по последней.
    fn net_profiles(&self) -> Vec<(String, String)> {
        let all = self.prefs.get_or("NetProfiles", "");
        all.split(';').filter_map(|s| s.rsplit_once('|')).filter(|(k, p)| !k.is_empty() && !p.is_empty()).map(|(k, p)| (k.into(), p.into())).collect()
    }

    /// Профиль, привязанный к нынешней сети. Удалённый профиль не считается.
    fn net_profile(&self) -> Option<Profile> {
        let (key, _) = self.net.as_ref()?;
        let name = self.net_profiles().into_iter().find(|(k, _)| k == key)?.1;
        self.profiles().into_iter().find(|p| p.name == name)
    }

    /// Строка настройки: название сети, что выбрано и варианты. None — выбирать не из чего.
    pub(super) fn net_choice(&self) -> Option<(String, Look)> {
        let (_, label) = self.net.as_ref()?;
        let all = self.profiles();
        if all.is_empty() {
            return None;
        }
        let cur = self.net_profile().map(|p| p.name);
        let mut v = vec![(t("Не переключать", "Don't switch").to_string(), cur.is_none())];
        v.extend(all.into_iter().map(|p| { let on = Some(&p.name) == cur.as_ref(); (p.name, on) }));
        Some((label.clone(), Look::Choice(cur.unwrap_or(t("не выбран", "none").into()), v)))
    }

    pub(super) fn choose_net_profile(&mut self, i: usize) {
        let Some((key, label)) = self.net.clone() else { return };
        let mut all = self.net_profiles();
        all.retain(|(k, _)| *k != key);
        let name = i.checked_sub(1).and_then(|i| self.profiles().get(i).map(|p| p.name.clone()));
        if let Some(name) = &name {
            all.push((key, name.clone()));
        }
        self.save("NetProfiles", &all.iter().map(|(k, p)| format!("{k}|{p}")).collect::<Vec<_>>().join(";"));
        if let Some(name) = name {
            self.log(tf!("Для сети {label} выбран профиль «{name}»", "For network {label} the profile is “{name}”"));
            self.say(tf!("В этой сети будет включаться профиль «{name}»", "Profile “{name}” will be applied on this network"), false);
        }
    }

    /// Компьютер в этой сети. false — сейчас не до неё (идёт работа или открыто окно с выбором): спросить позже.
    pub fn network(&mut self, now: Option<(String, String)>) -> bool {
        if now.as_ref().map(|n| &n.0) == self.net.as_ref().map(|n| &n.0) {
            self.net = now;
            return true;
        }
        if self.busy() || self.editor.is_some() || self.setup.is_some() || self.results.is_some() {
            return false;
        }
        self.net = now;
        let Some(p) = self.net_profile() else { return true };
        let same_ws = !self.z.has_ws() || p.ws == self.z.ws_mode() || !self.z.ws_modes().iter().any(|m| m.name == p.ws);
        if p.strategy == self.selected && p.game == self.z.game().mode.name() && p.ipset == self.z.ipset_mode().name() && same_ws {
            return true; // уже так и настроено
        }
        let label = self.net.as_ref().map(|n| n.1.clone()).unwrap_or_default();
        self.log(tf!("Сеть {label} — включаю профиль «{}»", "Network {label} — applying profile “{}”", p.name));
        self.apply_profile(&p.name);
        true
    }
}
