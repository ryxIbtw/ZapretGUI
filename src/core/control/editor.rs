//! Окно со списком: домены и адреса, сайты для подбора, свои сервисы, программы, профили. И «Проверить сайт».
use super::*;
use crate::flow_test::{load_targets, save_targets};
use crate::list_file::{UserList, normalize, site_url};
use crate::profile::{self, Profile};
use std::path::PathBuf;

/// Больше строк в окне сразу не показывается: рисовать тысячи незачем, для них есть поиск.
pub const SHOWN: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Domains,
    Exclude,
    Ips,
    /// Сайты, которые проверяет подбор.
    Targets,
    Services,
    Apps,
    Profiles,
}

impl EditKind {
    pub const LISTS: [EditKind; 3] = [EditKind::Domains, EditKind::Exclude, EditKind::Ips];

    pub fn file(self) -> &'static str {
        match self {
            EditKind::Domains => "list-general-user.txt",
            EditKind::Exclude => "list-exclude-user.txt",
            EditKind::Ips => "ipset-exclude-user.txt",
            EditKind::Targets => "targets.txt",
            _ => "",
        }
    }
    /// Меняется файл, и только по кнопке «Сохранить».
    pub fn staged(self) -> bool {
        !self.file().is_empty()
    }
    pub fn is_list(self) -> bool {
        Self::LISTS.contains(&self)
    }
    pub fn title(self) -> &'static str {
        match self {
            EditKind::Domains => t("Мои домены", "My domains"),
            EditKind::Exclude => t("Исключения", "Exclusions"),
            EditKind::Ips => t("IP-исключения", "IP exclusions"),
            EditKind::Targets => t("Сайты для проверки", "Test sites"),
            EditKind::Services => t("Свои сервисы на главной", "Own services on Home"),
            EditKind::Apps => t("Обход вместе с программами", "Bypass with programs"),
            EditKind::Profiles => t("Профили", "Profiles"),
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            EditKind::Domains => t("Эти сайты тоже пойдут через обход  ·  lists\\list-general-user.txt", "These sites also go through the bypass  ·  lists\\list-general-user.txt"),
            EditKind::Exclude => t("Эти сайты обход не трогает  ·  lists\\list-exclude-user.txt", "The bypass leaves these sites alone  ·  lists\\list-exclude-user.txt"),
            EditKind::Ips => t("Эти IP-адреса обход не трогает  ·  lists\\ipset-exclude-user.txt", "The bypass leaves these IPs alone  ·  lists\\ipset-exclude-user.txt"),
            EditKind::Targets => t("Эти сайты проверяет подбор стратегии  ·  utils\\targets.txt. При обновлении zapret файл может замениться.", "The strategy test checks these sites  ·  utils\\targets.txt. A zapret update may replace the file."),
            EditKind::Services => t("До трёх сайтов рядом с YouTube и Discord. Если такой сайт перестанет открываться, придёт уведомление.", "Up to three sites next to YouTube and Discord. You get a message if one stops opening."),
            EditKind::Apps => t("Обход включится, когда запустится программа из списка, и выключится, когда все они закроются.", "The bypass turns on when a program from the list starts, and off when all of them close."),
            EditKind::Profiles => t("Профиль запоминает стратегию, игровой фильтр, IPSet и YouTube WS. Щелчок по профилю включает его.", "A profile remembers the strategy, game filter, IPSet and YouTube WS. Click a profile to apply it."),
        }
    }
    pub fn placeholder(self) -> &'static str {
        match self {
            EditKind::Domains | EditKind::Exclude => t("домен, например example.com", "domain, e.g. example.com"),
            EditKind::Ips => t("IP или подсеть, например 1.2.3.0/24", "IP or subnet, e.g. 1.2.3.0/24"),
            EditKind::Targets => t("сайт, например twitch.tv или https://site.com/page", "site, e.g. twitch.tv or https://site.com/page"),
            EditKind::Services => t("адрес, например twitch.tv", "address, e.g. twitch.tv"),
            EditKind::Apps => t("программа, например game.exe", "program, e.g. game.exe"),
            EditKind::Profiles => t("название, например «Игры»", "name, e.g. “Games”"),
        }
    }
}

pub struct Editor {
    pub kind: EditKind,
    pub note: Cell,
    pub dirty: bool,
    /// Нашлись дубли или ошибки — предложить убрать.
    pub fixable: bool,
    query: String,
    list: UserList,
    /// Имя и адрес; у списков доменов и IP не используется.
    pairs: Vec<(String, String)>,
}

/// Строка окна: номер записи, текст, подпись, выделена ли.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditLine {
    pub index: usize,
    pub text: String,
    pub sub: String,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteCheck {
    pub host: String,
    pub url: String,
    pub busy: bool,
    /// None — ещё не проверен или добавлен и ждёт новой проверки.
    pub result: Option<Option<u32>>,
    pub text: Cell,
    recheck: Option<Dt>,
}

impl Control {
    pub fn editor(&self) -> Option<&Editor> {
        self.editor.as_ref()
    }

    fn list_path(&self, kind: EditKind) -> PathBuf {
        if kind.is_list() { self.z.lists.join(kind.file()) } else { self.z.utils.join(kind.file()) }
    }

    pub fn open_editor(&mut self, kind: EditKind) {
        let mut e = Editor {
            kind, note: cell("", Tone::Muted), dirty: false, fixable: false, query: String::new(), list: UserList::default(), pairs: Vec::new(),
        };
        if kind.is_list() {
            let _ = self.z.ensure_user_files();
            match UserList::load(&self.list_path(kind)) {
                Ok(l) => e.list = l,
                // не прочитался — не открываем: сохранение стёрло бы его
                Err(err) => return self.say(format!("{}{err}", t("Список не читается: ", "Can't read the list: ")), true),
            }
        } else if kind == EditKind::Targets {
            e.pairs = load_targets(&self.z).into_iter().map(|x| (x.name, x.url.unwrap_or_else(|| format!("PING:{}", x.ping)))).collect();
        }
        self.editor = Some(e);
        self.sync_pairs();
    }

    /// Списки, которые живут в настройках, перечитываются после каждого изменения.
    fn sync_pairs(&mut self) {
        let pairs = match self.editor.as_ref().map(|e| e.kind) {
            Some(EditKind::Services) => self.own_services(),
            Some(EditKind::Apps) => self.programs().into_iter().map(|p| (p, String::new())).collect(),
            Some(EditKind::Profiles) => self.profiles().into_iter().map(|p| (p.name, p.strategy)).collect(),
            _ => return,
        };
        if let Some(e) = &mut self.editor {
            e.pairs = pairs;
        }
    }

    /// Записи, которые подходят под поиск; у списков новые сверху.
    pub fn edit_lines(&self) -> Vec<EditLine> {
        let Some(e) = &self.editor else { return Vec::new() };
        let q = e.query.trim().to_lowercase();
        let hit = |s: &str| q.is_empty() || s.to_lowercase().contains(&q);
        if e.kind.is_list() {
            let line = |(index, s): (usize, &String)| EditLine { index, text: s.clone(), sub: String::new(), on: false };
            return e.list.items.iter().enumerate().rev().filter(|(_, s)| hit(s)).take(SHOWN).map(line).collect();
        }
        let current = if e.kind == EditKind::Profiles { self.prefs.get_or("Profile", "") } else { String::new() };
        let all = e.pairs.iter().enumerate().filter(|(_, (a, b))| hit(a) || hit(b));
        all.map(|(index, (a, b))| EditLine { index, text: a.clone(), sub: b.clone(), on: !current.is_empty() && *a == current }).collect()
    }

    pub fn edit_summary(&self) -> String {
        let Some(e) = &self.editor else { return String::new() };
        let n = if e.kind.is_list() { e.list.items.len() } else { e.pairs.len() };
        let shown = self.edit_lines().len();
        let mut s = format!("{}{n}", t("Записей: ", "Entries: "));
        if shown != n {
            s += &format!("{}{shown}", t(", показано: ", ", shown: "));
        }
        if e.dirty {
            s += t("  ·  не сохранено", "  ·  unsaved");
        }
        s
    }

    pub fn edit_search(&mut self, q: &str) {
        if let Some(e) = &mut self.editor {
            e.query = q.into();
        }
    }

    fn edit_note(&mut self, text: impl Into<String>, tone: Tone) {
        if let Some(e) = &mut self.editor {
            e.note = cell(text, tone);
        }
    }

    /// Добавить введённое; true — поле ввода можно очистить.
    pub fn edit_add(&mut self, text: &str) -> bool {
        let Some(e) = &mut self.editor else { return false };
        e.note = cell("", Tone::Muted);
        let text = text.trim();
        if text.is_empty() {
            return false;
        }
        let kind = e.kind;
        let not_site = t("Это не похоже на адрес сайта", "This doesn't look like a site address");
        match kind {
            EditKind::Domains | EditKind::Exclude | EditKind::Ips => {
                let ip = kind == EditKind::Ips;
                let r = e.list.add_from(text, ip);
                e.dirty |= r.added > 0;
                e.fixable = false;
                e.query.clear();
                if !r.bad.is_empty() {
                    let bad = r.bad.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
                    let what = if ip { t("Не похоже на IP: ", "Doesn't look like an IP: ") } else { t("Не похоже на домен: ", "Doesn't look like a domain: ") };
                    e.note = cell(format!("{what}{bad}"), Tone::Danger);
                } else if r.dup > 0 {
                    e.note = cell(t("Уже есть в списке", "Already in the list"), Tone::Warn);
                }
                r.added > 0
            }
            EditKind::Targets => {
                let Some((url, host)) = site_url(text) else {
                    self.edit_note(not_site, Tone::Danger);
                    return false;
                };
                let mut key: String =
                    host.strip_prefix("www.").unwrap_or(&host).chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
                if key.starts_with(|c: char| c.is_ascii_digit()) {
                    key = format!("S_{key}");
                }
                if e.pairs.iter().any(|(k, _)| k.eq_ignore_ascii_case(&key)) {
                    e.note = cell(t("Такой сайт уже есть", "This site is already there"), Tone::Warn);
                    return false;
                }
                e.pairs.push((key, url));
                e.dirty = true;
                true
            }
            EditKind::Services => self.add_service(text),
            EditKind::Apps => {
                self.add_program(text);
                true
            }
            EditKind::Profiles => {
                self.save_profile(text);
                true
            }
        }
    }

    pub fn edit_remove(&mut self, i: usize) {
        let Some(e) = &mut self.editor else { return };
        e.note = cell("", Tone::Muted);
        if e.kind.is_list() {
            if i < e.list.items.len() {
                e.list.items.remove(i);
                e.dirty = true;
            }
            return;
        }
        if i >= e.pairs.len() {
            return;
        }
        let (name, value) = e.pairs.remove(i);
        match e.kind {
            EditKind::Targets => e.dirty = true,
            EditKind::Services => {
                let left: Vec<_> = self.own_services().into_iter().filter(|(_, u)| *u != value).collect();
                self.save_services(&left);
            }
            EditKind::Apps => {
                let left: Vec<_> = self.programs().into_iter().filter(|p| *p != name).collect();
                self.save("AutoApps", &left.join("|"));
            }
            _ => {
                let left: Vec<_> = self.profiles().into_iter().filter(|p| p.name != name).collect();
                self.save_profiles(&left);
                self.log(format!("{}{name}{}", t("Удалён профиль «", "Profile deleted: “"), t("»", "”")));
            }
        }
        self.sync_pairs();
    }

    /// Дубли (в том числе «www.» и разный регистр) и записи, которые zapret не поймёт. fix — сразу убрать.
    pub fn edit_check(&mut self, fix: bool) {
        let Some(e) = self.editor.as_mut().filter(|e| e.kind.is_list()) else { return };
        let ip = e.kind == EditKind::Ips;
        let mut seen = std::collections::HashSet::new();
        let (mut clean, mut dups, mut bad, mut fixed) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for s in &e.list.items {
            let Ok(n) = normalize(s, ip) else {
                bad.push(s.clone());
                continue;
            };
            if !seen.insert(n.strip_prefix("www.").unwrap_or(&n).to_string()) {
                dups.push(s.clone());
                continue;
            }
            if n != *s {
                fixed.push(format!("{s} → {n}"));
            }
            clean.push(n);
        }
        if dups.is_empty() && bad.is_empty() && fixed.is_empty() {
            e.fixable = false;
            e.note = cell(t("Дублей и ошибок нет", "No duplicates or errors"), Tone::Good);
        } else if fix {
            e.list.items = clean;
            (e.dirty, e.fixable) = (true, false);
            e.note = cell(t("Готово. Нажмите «Сохранить».", "Done. Click Save."), Tone::Good);
        } else {
            let part = |name: &str, v: &[String]| {
                let more = if v.len() > 4 { "…" } else { "" };
                (!v.is_empty()).then(|| format!("{name}{}{more}", v.iter().take(4).cloned().collect::<Vec<_>>().join(", ")))
            };
            let parts = [
                part(t("Дубли: ", "Duplicates: "), &dups),
                part(t("Ошибки: ", "Errors: "), &bad),
                part(t("Можно поправить: ", "Can be fixed: "), &fixed),
            ];
            e.fixable = true;
            e.note = cell(parts.into_iter().flatten().collect::<Vec<_>>().join(".  "), Tone::Warn);
        }
    }

    /// Записи из файла: домены или профили.
    pub fn edit_import(&mut self, text: &str) {
        let Some(e) = &mut self.editor else { return };
        if e.kind == EditKind::Profiles {
            let new: Vec<Profile> = text.lines().filter_map(Profile::from_line).collect();
            let n = new.len();
            let mut all = self.profiles();
            for p in new {
                all.retain(|x| x.name != p.name);
                all.push(p);
            }
            if n == 0 {
                return self.edit_note(t("В файле нет профилей", "No profiles in the file"), Tone::Danger);
            }
            self.save_profiles(&all);
            self.log(format!("{}{n}", t("Загружено профилей из файла: ", "Profiles loaded from a file: ")));
            self.edit_note(format!("{}{n}", t("Загружено профилей: ", "Profiles loaded: ")), Tone::Good);
            return self.sync_pairs();
        }
        if e.kind.is_list() {
            // комментарии и заглушки — не записи
            let lines: Vec<&str> =
                text.lines().map(str::trim).filter(|l| !l.starts_with('#') && !crate::list_file::is_placeholder(l)).collect();
            let r = e.list.add_from(&lines.join("\n"), e.kind == EditKind::Ips);
            e.dirty |= r.added > 0;
            let bad = if r.bad.is_empty() { String::new() } else { format!("{}{}", t(", не подошли: ", ", rejected: "), r.bad.len()) };
            let text = format!("{}{}{}{}{bad}", t("Добавлено: ", "Added: "), r.added, t(", уже были: ", ", already there: "), r.dup);
            e.note = cell(text, if r.added > 0 { Tone::Good } else { Tone::Warn });
        }
    }

    /// Что записать в файл по кнопке «В файл» и под каким именем.
    pub fn edit_export(&self) -> Option<(String, String)> {
        let e = self.editor.as_ref()?;
        if e.kind == EditKind::Profiles {
            let head = "# ZapretGUI profiles: name|strategy|game filter|ipset|youtube ws\r\n".to_string();
            return Some(("zapretgui-profiles.zgprofiles".into(), self.profiles().iter().fold(head, |s, p| s + &p.to_line() + "\r\n")));
        }
        e.kind.is_list().then(|| (e.kind.file().into(), e.list.items.join("\r\n") + "\r\n"))
    }

    /// Записать список. restart — сразу перезапустить обход, чтобы он его прочитал.
    pub fn edit_save(&mut self, restart: bool) {
        let Some(e) = self.editor.as_ref().filter(|e| e.kind.staged()) else { return };
        let (kind, path) = (e.kind, self.list_path(e.kind));
        let r = if kind == EditKind::Targets { save_targets(&path, &e.pairs) } else { e.list.write(&path, kind == EditKind::Ips) };
        if let Err(err) = r {
            return self.edit_note(format!("{}{err}", t("Не сохранилось: ", "Not saved: ")), Tone::Danger);
        }
        self.editor = None;
        if kind == EditKind::Targets {
            self.log(t("Изменены сайты для проверки (utils\\targets.txt)", "Test sites changed (utils\\targets.txt)"));
            return self.say(t("Сайты для проверки сохранены", "Test sites saved"), false);
        }
        self.log(format!("{}{}", t("Список изменён: ", "List changed: "), kind.file()));
        self.say(t("Список сохранён", "List saved"), false);
        if restart {
            self.restart();
        }
    }

    pub fn close_editor(&mut self) {
        self.editor = None;
    }

    /// Перезапустить, если обход включён.
    pub(super) fn restart(&mut self) {
        if self.is_active() {
            self.start(OnFail::Show);
        }
    }

    // ---------- свои сервисы и программы ----------

    fn save_services(&mut self, list: &[(String, String)]) {
        let v: Vec<String> = list.iter().map(|(n, u)| format!("{}|{u}", profile::clean(n))).collect();
        self.save("Services", &v.join(";"));
        if let Some((_, s, _)) = &mut self.last {
            s.own.clear(); // ответы были про прежний набор
        }
        self.check_now();
    }

    fn add_service(&mut self, text: &str) -> bool {
        let mut all = self.own_services();
        let Some((url, host)) = site_url(text) else {
            self.edit_note(t("Это не похоже на адрес сайта", "This doesn't look like a site address"), Tone::Danger);
            return false;
        };
        let end = url.find("://").map_or(0, |i| i + 3);
        let base = url[..url[end..].find(['/', '?', '#']).map_or(url.len(), |i| end + i)].to_string();
        if all.iter().any(|(_, u)| *u == base) || all.len() >= 3 {
            let full = t("Можно не больше трёх", "Up to three");
            let same = t("Такой сайт уже есть", "This site is already there");
            self.edit_note(if all.len() >= 3 { full } else { same }, Tone::Warn);
            return false;
        }
        let word = host.strip_prefix("www.").unwrap_or(&host).split('.').next().unwrap_or_default();
        let name = word[..1].to_uppercase() + &word[1..];
        self.log(format!("{}{name}", t("Добавлен свой сервис на панель: ", "Own service added to the panel: ")));
        all.push((name, base));
        self.save_services(&all);
        self.sync_pairs();
        true
    }

    pub fn add_program(&mut self, path: &str) {
        let name = path.trim().trim_matches('"').rsplit(['\\', '/']).next().unwrap_or_default().replace('|', "");
        if name.is_empty() {
            return;
        }
        let name = if name.to_ascii_lowercase().ends_with(".exe") { name } else { name + ".exe" };
        let mut all = self.programs();
        if all.iter().any(|p| p.eq_ignore_ascii_case(&name)) {
            return self.edit_note(t("Уже есть в списке", "Already in the list"), Tone::Warn);
        }
        all.push(name.clone());
        self.save("AutoApps", &all.join("|"));
        self.log(format!("{}{name}", t("Обход будет включаться вместе с ", "The bypass will turn on with ")));
        self.sync_pairs();
    }

    // ---------- профили ----------

    pub fn profiles(&self) -> Vec<Profile> {
        profile::load(&self.prefs.get_or("Profiles", ""), &self.prefs.get_or("ProfilesWs", ""))
    }

    fn save_profiles(&mut self, list: &[Profile]) {
        self.save("Profiles", &profile::save_main(list));
        self.save("ProfilesWs", &profile::save_ws(list));
    }

    fn save_profile(&mut self, name: &str) {
        let name: String = profile::clean(name.trim()).chars().take(60).collect();
        let mut all = self.profiles();
        all.retain(|p| p.name != name);
        all.push(Profile {
            name: name.clone(),
            strategy: self.selected.clone(),
            game: self.z.game().mode.name().into(),
            ipset: self.z.ipset_mode().name().into(),
            ws: if self.z.has_ws() { self.z.ws_mode() } else { String::new() },
        });
        self.save_profiles(&all);
        self.save("Profile", &name);
        self.log(format!("{}{name}{}", t("Сохранён профиль «", "Profile saved: “"), t("»", "”")));
        self.edit_note(t("Текущие настройки сохранены в профиль", "Current settings saved to the profile"), Tone::Good);
        self.sync_pairs();
    }

    /// Щелчок по строке: у профилей — включить.
    pub fn edit_use(&mut self, i: usize) {
        if self.editor.as_ref().is_some_and(|e| e.kind == EditKind::Profiles)
            && let Some(p) = self.profiles().get(i)
        {
            let name = p.name.clone();
            self.apply_profile(&name);
        }
    }

    pub fn apply_profile(&mut self, name: &str) {
        let Some(p) = self.profiles().into_iter().find(|p| p.name == name) else { return };
        if self.busy() {
            return self.say(t("Подождите: обход сейчас включается или выключается", "Please wait: the bypass is being switched"), true);
        }
        let mut game = self.z.game();
        let mut done = Ok(());
        if let Some(mode) = GameMode::from_name(&p.game).filter(|m| *m != game.mode) {
            game.mode = mode;
            done = self.z.set_game(&game).map_err(|e| e.to_string());
        }
        if let Some(mode) = Ipset::from_name(&p.ipset) {
            done = done.and(self.z.set_ipset(mode));
        }
        if self.z.has_ws() && self.z.ws_mode() != p.ws && self.z.ws_modes().iter().any(|m| m.name == p.ws) {
            done = done.and(self.z.set_ws_mode(&p.ws).map_err(|e| e.to_string()));
        }
        self.editor = None;
        let ws = if p.ws.is_empty() { String::new() } else { format!(", YouTube WS {}", p.ws) };
        self.save("Profile", &p.name);
        self.log(format!(
            "{}{}{}{}{}{}, IPSet {}{ws}",
            t("Профиль «", "Profile “"), p.name, t("»: ", "”: "), p.strategy, t(", игровой фильтр ", ", game filter "),
            game_label(game.mode), ipset_label(self.z.ipset_mode()),
        ));
        let known = self.strategies.contains(&p.strategy);
        if known && p.strategy != self.selected {
            let old = std::mem::replace(&mut self.selected, p.strategy.clone());
            self.save("PrevStrategy", &old);
            self.save("Strategy", &p.strategy);
        }
        if let Some((_, name)) = &mut self.pause {
            *name = self.selected.clone(); // после паузы включится стратегия профиля
        }
        match done {
            Err(e) => self.say(e, true),
            Ok(()) if !known => self.say(format!("{}{}{}", t("Стратегии «", "The strategy “"), p.strategy, t("» больше нет, осталась прежняя", "” is gone, the old one stays")), true),
            Ok(()) => self.say(format!("{}{}{}", t("Включён профиль «", "Profile “"), p.name, t("»", "” is on")), false),
        }
        self.restart();
    }

    // ---------- проверить сайт ----------

    pub fn site_check(&self) -> Option<&SiteCheck> {
        self.site_check.as_ref()
    }

    pub fn check_site(&mut self, text: &str) {
        if text.trim().is_empty() || self.site_check.as_ref().is_some_and(|s| s.busy) {
            return;
        }
        let wrong = || cell(t("Это не похоже на адрес сайта", "This doesn't look like a site address"), Tone::Danger);
        let mut s = SiteCheck { host: String::new(), url: String::new(), busy: false, result: None, text: wrong(), recheck: None };
        if let Some((url, host)) = site_url(text) {
            s.url = url.split(['?', '#']).next().unwrap_or_default().into(); // в запросе могут быть личные данные
            s.host = host;
            self.site_check = Some(s);
            return self.probe_site();
        }
        self.site_check = Some(s);
    }

    fn probe_site(&mut self) {
        let Some(s) = &mut self.site_check else { return };
        (s.busy, s.result, s.recheck) = (true, None, None);
        s.text = cell(format!("{}{}…", t("Проверяю ", "Checking "), s.host), Tone::Muted);
        self.out.push(Effect::Probe(s.url.clone()));
    }

    pub fn probed(&mut self, ms: Option<u32>) {
        let vpn = self.vpn.is_some();
        let Some(s) = &mut self.site_check else { return };
        (s.busy, s.result) = (false, Some(ms));
        s.text = match ms {
            Some(ms) => {
                let via = if vpn { t(". Проверка шла через VPN, обход тут ни при чём", ". The check went through a VPN, not the bypass") } else { "" };
                cell(format!("{}{}{ms}{}{via}", s.host, t(" открывается · ", " opens · "), t(" мс", " ms")), if vpn { Tone::Warn } else { Tone::Good })
            }
            None => cell(
                format!("{}{}", s.host, t(
                    " не открывается. Если сайт заблокирован, добавьте его в «Мои домены».",
                    " doesn't open. If it is blocked, add it to My domains.",
                )),
                Tone::Danger,
            ),
        };
    }

    /// Проверенный сайт — в «Мои домены», через 10 секунд проверить ещё раз.
    pub fn add_checked_site(&mut self, now: Dt) {
        let Some(host) = self.site_check.as_ref().map(|s| s.host.clone()) else { return };
        if self.add_domains(&host)
            && let Some(s) = &mut self.site_check
        {
            (s.result, s.recheck) = (None, Some(now.add_secs(10)));
            s.text = cell(t("Добавлено. Через 10 секунд проверю ещё раз…", "Added. Checking again in 10 seconds…"), Tone::Muted);
        }
    }

    pub(super) fn recheck_site(&mut self, now: Dt) {
        if self.site_check.as_ref().is_some_and(|s| s.recheck.is_some_and(|at| now >= at)) {
            self.probe_site();
        }
    }

    /// Добавляет сайты в «Мои домены» и перезапускает обход; false — добавлять нечего.
    pub fn add_domains(&mut self, text: &str) -> bool {
        if self.busy() {
            self.say(t("Подождите: обход сейчас включается или выключается", "Please wait: the bypass is being switched"), true);
            return false;
        }
        let path = self.list_path(EditKind::Domains);
        let done = self.z.ensure_user_files().and_then(|()| UserList::load(&path)).and_then(|mut l| {
            let r = l.add_from(text, false);
            if r.added > 0 {
                l.write(&path, false)?;
            }
            Ok((l.items[l.items.len() - r.added..].join(", "), r))
        });
        match done {
            Err(e) => self.say(e.to_string(), true),
            Ok((names, r)) if r.added > 0 => {
                self.log(format!("{}{names}", t("Добавлено в «Мои домены»: ", "Added to My domains: ")));
                self.say(format!("{}{names}", t("Добавлено в «Мои домены»: ", "Added to My domains: ")), false);
                self.restart();
                return true;
            }
            Ok((_, r)) if r.dup > 0 => self.say(t("Этот сайт уже есть в «Моих доменах»", "This site is already in My domains"), false),
            Ok(_) => self.say(t("В буфере обмена нет адреса сайта", "No site address in the clipboard"), true),
        }
        false
    }

    // ---------- список IPSet ----------

    pub fn fetch_ipset(&mut self, auto: bool) {
        if !self.fetching {
            self.fetching = true;
            self.out.push(Effect::FetchIpset(auto));
        }
    }

    pub fn fetching(&self) -> bool {
        self.fetching
    }

    pub fn ipset_fetched(&mut self, now: Dt, r: Result<String, String>, auto: bool) {
        self.fetching = false;
        let done = r.and_then(|text| self.z.store_ipset(&text));
        if done.is_ok() {
            self.save("IpsetUpdated", &now.iso().replace(' ', "T"));
        }
        match (done, auto) {
            (Ok(used), true) => self.log(if used {
                t("Список IPSet обновлён автоматически (раз в неделю)", "IPSet list updated automatically (weekly)")
            } else {
                t("Список IPSet обновлён про запас (раз в неделю); режим IPSet не менялся", "IPSet list refreshed for later (weekly); IPSet mode unchanged")
            }),
            (Ok(used), false) => {
                let text = if used {
                    t("Список IPSet обновлён", "IPSet list updated")
                } else {
                    t(
                        "Список IPSet скачан про запас: он включится, когда выберете «По списку»",
                        "IPSet list saved for later: it applies when you pick “List”",
                    )
                };
                self.log(text);
                self.say(text, false);
            }
            (Err(e), true) => self.log(format!("{}{e}", t("Список IPSet не обновился: ", "The IPSet list was not updated: "))),
            (Err(e), false) => self.say(format!("{}{e}", t("Список IPSet не обновился: ", "The IPSet list was not updated: ")), true),
        }
    }

    /// Раз в неделю; если не вышло — ещё раз через час.
    pub(super) fn weekly_ipset(&mut self, now: Dt) {
        let recent = |at: Dt, sec: f64| (0.0..sec).contains(&now.since(at));
        if !self.prefs.flag("IpsetAuto", false) || self.ipset_at.is_some_and(|at| recent(at, 3600.0)) {
            return;
        }
        self.ipset_at = Some(now);
        let last = self.prefs.get("IpsetUpdated").and_then(|s| Dt::parse_iso(&s.replace('T', " ")));
        if last.is_none_or(|l| !recent(l, 7.0 * 86400.0)) {
            self.fetch_ipset(true);
        }
    }
}
