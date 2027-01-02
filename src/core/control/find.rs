//! Поиск в шапке окна: страницы, настройки, списки и стратегии.
use super::{Control, EditKind, TABS};
use super::Text;
use crate::lang::t;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Go {
    /// Номер страницы.
    Page(usize),
    /// Вкладка настроек; true — строка спрятана под «Дополнительно».
    Setting(usize, bool),
    List(EditKind),
    Strategy(String),
    /// Помощник «Обход мешает игре или программе?».
    GameHelp,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub title: String,
    /// Где это находится.
    pub place: String,
    pub go: Go,
}

/// Название страницы и слова, по которым её тоже ищут.
const PAGES: [(Text, &str); 8] = [
    (Text("Главная", "Home"), "включить выключить обход кнопка turn on off bypass"),
    (Text("Стратегии", "Strategies"), "подбор заметка избранное find test note"),
    (Text("Сайты и списки", "Sites and lists"), "проверить сайт домен check site domain"),
    (Text("Статистика", "Statistics"), "график пинг сбои chart ping outages"),
    (Text("Диагностика", "Diagnostics"), "проблема скорость кэш discord vpn файл hosts telegram голос problem speed cache voice"),
    (Text("Журнал", "Log"), "события лог history events"),
    (Text("Настройки", "Settings"), "параметры options"),
    (Text("О программе", "About"), "версия вопросы помощь лицензия version help faq license"),
];
const LISTS: [(Text, EditKind); 4] = [
    (Text("Мои домены", "My domains"), EditKind::Domains),
    (Text("Исключения", "Exclusions"), EditKind::Exclude),
    (Text("IP-исключения", "IP exclusions"), EditKind::Ips),
    (Text("Сайты для проверки", "Test sites"), EditKind::Targets),
];
const LIMIT: usize = 8;

impl Control {
    /// Сначала то, что начинается с запроса, потом — где он встречается в названии, потом — в описании.
    pub fn find(&self, query: &str) -> Vec<Hit> {
        let low = |s: &str| s.to_lowercase().replace('ё', "е");
        let query = low(query.trim());
        if query.is_empty() {
            return Vec::new();
        }
        let words: Vec<&str> = query.split_whitespace().collect();
        let mut found: Vec<(u8, Hit)> = Vec::new();
        let mut look = |title: &str, more: &str, place: String, go: Go| {
            let (name, all) = (low(title), low(&format!("{title} {more}")));
            if words.iter().all(|w| all.contains(w)) {
                let rank = if name.starts_with(&query) { 0 } else if name.contains(&query) { 1 } else { 2 };
                found.push((rank, Hit { title: title.into(), place, go }));
            }
        };
        for (i, (name, more)) in PAGES.iter().enumerate() {
            look(name.get(), more, t("Страница", "Page").into(), Go::Page(i));
        }
        let help = t("Помощник: найдёт, что именно мешает", "Helper: finds what exactly is to blame");
        let more = "игра сломалась лагает не запускается античит приложение медленно тормозит загрузка скачивается сайт \
                    broken lag anticheat slow download site";
        look(t("Обход мешает игре или программе?", "Does the bypass get in the way of a game or an app?"), more, help.into(), Go::GameHelp);
        for tile in self.tiles() {
            look(tile.name(), "", PAGES[0].0.get().into(), Go::Page(0));
        }
        for (tab, name) in TABS.iter().enumerate() {
            let seen = self.rows(tab, false).len();
            for (i, r) in self.rows(tab, true).into_iter().enumerate() {
                look(r.name, &r.hint, format!("{} · {}", PAGES[6].0.get(), name.get()), Go::Setting(tab, i >= seen));
            }
        }
        for (name, kind) in LISTS {
            look(name.get(), "", PAGES[2].0.get().into(), Go::List(kind));
        }
        for s in &self.strategies {
            look(s, "", t("Стратегия · выбрать", "Strategy · select").into(), Go::Strategy(s.clone()));
        }
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, h)| h).take(LIMIT).collect()
    }
}
