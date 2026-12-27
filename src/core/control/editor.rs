//! Окно со списком: домены и адреса, сайты для подбора, свои сервисы, программы, профили. И «Проверить сайт».
use super::*;
use crate::flow_test::{load_targets, save_targets};
use crate::list_file::{Excluded, UserList, domains_in, normalize, site_url};
use crate::net::Stop;
use crate::profile::{self, Profile};
use crate::tf;
use std::path::PathBuf;

const IN_ZAPRET: Text = Text("сайт есть в исключениях самого zapret (lists\\list-exclude.txt)", "the site is in zapret's own exclusions (lists\\list-exclude.txt)");
const EXCLUDED_YET_BROKEN: Text = Text(
    " без обхода открывается, а с ним нет, хотя уже стоит в исключениях. Выключите игровой фильтр и IPSet или смените стратегию.",
    " opens without the bypass but not with it, although it is already excluded. Turn the game filter and IPSet off or switch the strategy.",
);

/// Сайт не открылся и без обхода, а дело не в блокировке. None — может быть и в ней.
fn stop_text_off(stop: Stop) -> Option<&'static str> {
    Some(match stop {
        Stop::Address => t(
            " не открывается и без обхода: сервер сайта не отвечает. Похоже, он не работает или закрыт по адресу — «Мои домены» и другая стратегия вряд ли помогут.",
            " doesn't open without the bypass either: its server doesn't respond. It seems to be down or blocked by address — My domains and another strategy are unlikely to help.",
        ),
        Stop::Cert => t(
            " не открывается и без обхода: у сайта неверный сертификат. Проверьте дату и время на компьютере. Если они верны, дело в самом сайте или вместо него отвечает заглушка провайдера.",
            " doesn't open without the bypass either: its certificate is not valid. Check the date and time on the computer. If they are right, the site itself is to blame, or a provider's stub page answers instead.",
        ),
        Stop::Secure => t(
            " не открывается и без обхода: защищённое соединение с сайтом не устанавливается. Попробуйте открыть его в браузере.",
            " doesn't open without the bypass either: a secure connection can't be set up. Try opening it in a browser.",
        ),
        _ => return None,
    })
}

/// Сайт остановился там, где обход не помощник. None — страницу не отдал сервер, и обход может помочь.
fn stop_text(stop: Stop) -> Option<&'static str> {
    Some(match stop {
        Stop::Name => t(
            ": такой адрес не нашёлся. Проверьте, нет ли опечатки. Если адрес верный, похоже, мешает DNS — включите защищённый DNS в браузере или в Windows.",
            ": no such address was found. Check for typos. If the address is right, DNS seems to be the cause — turn on secure DNS in the browser or in Windows.",
        ),
        Stop::Dns => t(
            " не открывается: DNS не ответил вовремя, и адрес сайта узнать не вышло. Проверьте ещё раз. Если повторится, включите защищённый DNS в браузере или в Windows.",
            " doesn't open: DNS did not answer in time, so the site address is unknown. Check again. If this repeats, turn on secure DNS in the browser or in Windows.",
        ),
        Stop::Local => t(
            " не открывается: его адрес ведёт на этот же компьютер. Похоже, сайт закрыт в файле hosts или через DNS. Обход тут не поможет.",
            " doesn't open: its address points to this very computer. The site seems to be blocked in the hosts file or by DNS. The bypass won't help here.",
        ),
        Stop::Address => t(
            " не открывается: сервер сайта не отвечает. Похоже, он не работает или закрыт по адресу — «Мои домены» и другая стратегия вряд ли помогут.",
            " doesn't open: its server doesn't respond. It seems to be down or blocked by address — My domains and another strategy are unlikely to help.",
        ),
        Stop::Cert => t(
            " не открывается: у сайта неверный сертификат. Проверьте дату и время на компьютере. Если они верны, дело в самом сайте или вместо него отвечает заглушка провайдера — «Мои домены» вряд ли помогут.",
            " doesn't open: its certificate is not valid. Check the date and time on the computer. If they are right, the site itself is to blame, or a provider's stub page answers instead — My domains is unlikely to help.",
        ),
        Stop::Secure => t(
            " не открывается: сервер отвечает, но защищённое соединение с ним не устанавливается. Попробуйте открыть сайт в браузере — «Мои домены» вряд ли помогут.",
            " doesn't open: its server responds, but a secure connection can't be set up. Try opening the site in a browser — My domains is unlikely to help.",
        ),
        Stop::Answer => return None,
    })
}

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
            EditKind::Apps => t("или впишите сами, например game.exe", "or type it, e.g. game.exe"),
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
    /// Не открылся, и «Мои домены» могут помочь.
    pub can_add: bool,
    /// Не открылся при включённом обходе: можно узнать, открывается ли без него.
    pub can_try_off: bool,
    /// Без обхода открывается, а с ним нет, и «Исключения» могут помочь.
    pub can_exclude: bool,
    /// Уже известно, что без обхода сайт открывается.
    opens_off: bool,
    /// Где он остановился, если не открылся.
    stop: Option<Stop>,
    recheck: Option<Dt>,
}

/// Что показала проверка с ненадолго выключенным обходом.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OffProbe {
    pub ms: Option<u32>,
    /// Ещё раз, когда обход вернулся: первая неудача могла быть случайной. Нужен, только если без обхода сайт открылся.
    pub again: Option<u32>,
    /// Работает VPN в режиме TUN.
    pub vpn: Option<String>,
}

/// Выключает обход, проверяет сайт и включает обход обратно — что бы ни показала проверка.
pub fn probe_off(
    stop: impl FnOnce(),
    mut start: impl FnMut() -> Result<Option<u32>, String>,
    probe: impl Fn() -> Option<u32>,
    pause: std::time::Duration,
) -> (OffProbe, Result<Option<u32>, String>) {
    stop();
    let ms = probe();
    let mut started = start();
    for _ in 0..2 {
        if started.is_err() {
            std::thread::sleep(pause);
            started = start();
        }
    }
    let again = ms.filter(|_| started.is_ok()).and_then(|_| {
        std::thread::sleep(pause); // обход начинает действовать не сразу
        probe()
    });
    (OffProbe { ms, again, vpn: None }, started)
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
        if kind == EditKind::Domains && let Some(note) = self.excluded_note(&e.list.items) {
            e.note = cell(note, Tone::Warn);
        }
        self.editor = Some(e);
        self.sync_pairs();
    }

    /// В исключениях самого zapret и в «Исключениях» человека.
    fn exclusions(&self) -> (Excluded, Excluded) {
        (Excluded::load(&self.z.lists.join("list-exclude.txt")), Excluded::load(&self.list_path(EditKind::Exclude)))
    }

    /// Какие из этих сайтов обход не тронет, даже если они есть в «Моих доменах», и почему.
    fn excluded_note(&self, hosts: &[String]) -> Option<String> {
        let (zapret, own) = self.exclusions();
        let (mut a, mut b) = (Vec::new(), Vec::new());
        for h in hosts {
            if zapret.has(h) {
                a.push(h.as_str());
            } else if own.has(h) {
                b.push(h.as_str());
            }
        }
        let part = |v: Vec<&str>, why: &str| {
            let more = if v.len() > 4 { "…" } else { "" };
            (!v.is_empty()).then(|| format!("{}{}{more}{why}", t("Обход не тронет: ", "The bypass won't touch: "), v[..v.len().min(4)].join(", ")))
        };
        let notes = [
            part(a, t(" — есть в исключениях самого zapret (lists\\list-exclude.txt).", " — listed in zapret's own exclusions (lists\\list-exclude.txt).")),
            part(b, t(" — есть в ваших «Исключениях», уберите оттуда.", " — listed in your Exclusions, remove it there.")),
        ];
        let text = notes.into_iter().flatten().collect::<Vec<_>>().join(" ");
        (!text.is_empty()).then_some(text)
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
        let current = if e.kind == EditKind::Profiles { self.current_profile().unwrap_or_default() } else { String::new() };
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
                let added = r.added > 0;
                e.dirty |= added;
                e.fixable = false;
                e.query.clear();
                if !r.bad.is_empty() {
                    let bad = r.bad.iter().take(8).cloned().collect::<Vec<_>>().join(", ");
                    let what = if ip { t("Не похоже на IP: ", "Doesn't look like an IP: ") } else { t("Не похоже на домен: ", "Doesn't look like a domain: ") };
                    e.note = cell(format!("{what}{bad}"), Tone::Danger);
                } else if r.dup > 0 {
                    e.note = cell(t("Уже есть в списке", "Already in the list"), Tone::Warn);
                }
                if kind == EditKind::Domains && r.bad.is_empty() && let Some(note) = self.excluded_note(&domains_in(text)) {
                    self.edit_note(note, Tone::Warn);
                }
                added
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
            let domains = e.kind == EditKind::Domains;
            e.note = cell(text.as_str(), if r.added > 0 { Tone::Good } else { Tone::Warn });
            if domains && let Some(note) = self.excluded_note(&domains_in(&lines.join("\n"))) {
                self.edit_note(format!("{text}. {note}"), Tone::Warn);
            }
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

    /// Какой профиль сейчас действует. Поменяли стратегию или фильтр — уже никакой, вернули как было — снова он.
    pub fn current_profile(&self) -> Option<String> {
        let name = self.prefs.get("Profile").filter(|n| !n.is_empty())?;
        let p = self.profiles().into_iter().find(|p| p.name == name)?;
        // подбор DPI сам ненадолго меняет IPSet
        (self.is_picking() || self.same_as_now(&p)).then_some(name)
    }

    /// Всё, что запоминает профиль, сейчас такое же.
    pub(super) fn same_as_now(&self, p: &Profile) -> bool {
        let same_ws = !self.z.has_ws() || p.ws == self.z.ws_mode() || !self.z.ws_modes().iter().any(|m| m.name == p.ws);
        p.strategy == self.selected && p.game == self.z.game().mode.name() && p.ipset == self.z.ipset_mode().name() && same_ws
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
        let mut s = SiteCheck { host: String::new(), url: String::new(), busy: false, result: None, text: wrong(), can_add: false, can_try_off: false, can_exclude: false, opens_off: false, stop: None, recheck: None };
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
        (s.busy, s.result, s.recheck, s.stop) = (true, None, None, None);
        (s.can_add, s.can_try_off, s.can_exclude) = (false, false, false);
        s.text = cell(format!("{}{}…", t("Проверяю ", "Checking "), s.host), Tone::Muted);
        self.out.push(Effect::Probe(s.url.clone()));
    }

    /// stop — где сайт остановился, если не открылся; tun — какой VPN работает; past — проверка прошла мимо VPN.
    pub fn probed(&mut self, ms: Option<u32>, stop: Option<Stop>, tun: Option<&str>, past: bool) {
        self.site_answer(ms, stop, tun, past);
        if past && let Some(s) = &mut self.site_check {
            if ms.is_some() {
                s.text.text.push('.');
            }
            s.text.text += t(" Проверено мимо VPN.", " Checked past the VPN.");
        }
    }

    fn site_answer(&mut self, ms: Option<u32>, stop: Option<Stop>, tun: Option<&str>, past: bool) {
        let vpn = self.vpn.is_some() && !past;
        // обычный VPN адресов не подменяет, но сайт мог открываться через него, а не через обход
        let tun = !vpn && !past && tun.is_some_and(|v| v != self.prefs.get_or("TunAccepted", ""));
        let offline = self.fresh().is_some_and(|s| !s.net);
        let stop = stop.filter(|_| ms.is_none() && !vpn && !offline); // через VPN и без интернета это ни о чём не говорит
        let stop = stop.filter(|s| !tun || matches!(s, Stop::Name | Stop::Dns | Stop::Local | Stop::Cert));
        let Some(host) = self.site_check.as_ref().map(|s| s.host.clone()) else { return };
        let (zapret, own) = self.exclusions();
        let excluded = match ms {
            Some(_) => None,
            None if zapret.has(&host) => Some(IN_ZAPRET.get()),
            None if own.has(&host) => Some(t("сайт есть в ваших «Исключениях», уберите его оттуда", "the site is in your Exclusions, remove it there")),
            None => None,
        };
        let (can_try, covered, running) = (self.can_try_off(), self.covered(&host), self.running);
        let Some(s) = &mut self.site_check else { return };
        let curable = matches!(stop, None | Some(Stop::Answer)) && !offline;
        (s.busy, s.result, s.stop, s.can_add) = (false, Some(ms), stop, ms.is_none() && excluded.is_none() && curable && !covered);
        // найти адрес сайта обход не мешает и не помогает
        s.can_try_off = ms.is_none() && can_try && !matches!(stop, Some(Stop::Name | Stop::Dns | Stop::Local));
        if ms.is_none() && s.opens_off && excluded.is_some() {
            // исключение только что добавили по нашему же совету
            (s.can_try_off, s.text) = (false, cell(format!("{}{}", s.host, EXCLUDED_YET_BROKEN.get()), Tone::Danger));
            return;
        }
        s.text = match ms {
            Some(ms) => {
                let via = if vpn {
                    t(". Проверка шла через VPN, обход тут ни при чём", ". The check went through a VPN, not the bypass")
                } else if tun {
                    t(". Работает VPN: возможно, сайт открылся через него, а не благодаря обходу", ". A VPN is running: the site may have opened through it, not thanks to the bypass")
                } else {
                    ""
                };
                cell(format!("{}{}{ms}{}{via}", s.host, t(" открывается · ", " opens · "), t(" мс", " ms")), if vpn || tun { Tone::Warn } else { Tone::Good })
            }
            None if offline => cell(format!("{}{}", s.host, t(" не открывается: похоже, нет интернета.", " doesn't open: there seems to be no internet.")), Tone::Danger),
            None if let Some(why) = stop.and_then(stop_text) => cell(format!("{}{why}", s.host), Tone::Danger),
            None if let Some(why) = excluded => {
                cell(format!("{}{}{why}.", s.host, t(" не открывается. «Мои домены» не помогут: ", " doesn't open. My domains won't help: ")), Tone::Danger)
            }
            None if tun => cell(
                format!("{}{}", s.host, t(" не открывается, но работает VPN, и он мог помешать проверке. Выключите его и проверьте ещё раз.", " doesn't open, but a VPN is running and may have got in the way. Turn it off and check again.")),
                Tone::Warn,
            ),
            None => cell(
                format!("{}{}{}", s.host,
                    if stop.is_some() {
                        t(" не открывается: сервер отвечает, а страница не приходит. Похоже на блокировку.", " doesn't open: the server responds, but the page doesn't load. This looks like blocking.")
                    } else {
                        t(" не открывается.", " doesn't open.")
                    },
                    match (covered, running) {
                        (true, true) => t(" Обход этот сайт уже обрабатывает — попробуйте другую стратегию.", " The bypass already handles this site — try another strategy."),
                        (true, false) => t(" Включите обход и проверьте ещё раз.", " Turn the bypass on and check again."),
                        (false, _) if stop.is_some() => t(" Добавьте сайт в «Мои домены».", " Add the site to My domains."),
                        _ => t(" Если сайт заблокирован, добавьте его в «Мои домены».", " If it is blocked, add it to My domains."),
                    },
                ),
                Tone::Danger,
            ),
        };
    }

    // ---------- тот же сайт без обхода ----------

    /// Сайт уже есть в списках обхода.
    fn covered(&self, host: &str) -> bool {
        [EditKind::Domains.file(), "list-general.txt", "list-google.txt"].iter().any(|f| Excluded::load(&self.z.lists.join(f)).has(host))
    }

    /// Обход включён, и известно, что именно включать обратно; через VPN ответ ничего не скажет.
    fn can_try_off(&self) -> bool {
        self.running
            && self.vpn.is_none()
            && self.fresh().is_none_or(|s| s.net)
            && self.active.as_ref().is_some_and(|a| self.strategies.contains(a))
    }

    /// Ненадолго выключить обход и проверить сайт без него. Ответ — `probed_off`.
    pub fn try_without_bypass(&mut self) {
        if self.busy() || !self.can_try_off() {
            return;
        }
        let Some(name) = self.active.clone() else { return };
        let Some(s) = self.site_check.as_mut().filter(|s| s.can_try_off && !s.busy) else { return };
        (s.busy, s.result, s.recheck) = (true, None, None);
        (s.can_add, s.can_try_off, s.can_exclude) = (false, false, false);
        s.text = cell(format!("{}{}…", t("Обход выключен на несколько секунд, проверяю ", "The bypass is off for a few seconds, checking "), s.host), Tone::Muted);
        let (url, service) = (s.url.clone(), self.service);
        self.log(t("Проверка сайта без обхода: обход ненадолго выключается", "Checking a site without the bypass: it turns off briefly"));
        // для программы это перезапуск: не включился обратно — дальше пробует сторож
        self.begin(Op::Start { name: name.clone(), service, text: t("Проверка без обхода…", "Checking without the bypass…"), fail: OnFail::StillOff });
        self.out.push(Effect::ProbeOff { url, strategy: name, service });
    }

    pub fn probed_off(&mut self, now: Dt, p: &OffProbe, result: Result<Option<u32>, String>, seen: &Seen) {
        let error = result.as_ref().err().cloned();
        if let Some(e) = error.as_ref().filter(|_| !seen.pids.is_empty()) {
            // до выключения дело не дошло: прежний обход работает
            self.op = None;
            self.guard.expected = true;
            self.log(format!("{}{e}", t("Проверка без обхода не вышла: ", "Checking without the bypass failed: ")));
            self.refresh(seen);
        } else {
            self.finished(now, result, seen);
        }
        let Some(host) = self.site_check.as_ref().map(|s| s.host.clone()) else { return };
        let (zapret, own) = self.exclusions();
        let not_blocked = self.site_check.as_ref().and_then(|s| s.stop).and_then(stop_text_off);
        let (mut add, mut exclude) = (false, false);
        let (mut text, mut tone) = match (p.ms, p.again) {
            _ if error.is_some() && self.running => {
                let why = error.unwrap_or_default();
                (format!("{}{why}", t("Проверить без обхода не вышло: ", "Could not check without the bypass: ")), Tone::Danger)
            }
            _ if error.is_some() => {
                let opens = if p.ms.is_some() { t(" без обхода открывается", " opens without the bypass") } else { t(" не открывается и без обхода", " doesn't open without the bypass either") };
                (format!("{host}{opens}{}", t(". Обход не включился обратно — включите его на главной.", ". The bypass did not turn back on — turn it on at Home.")), Tone::Danger)
            }
            (Some(_), Some(_)) => (
                host.clone() + t(" открывается и с обходом, и без него. В прошлый раз был случайный сбой.", " opens both with and without the bypass. The last failure was a one-off."),
                Tone::Good,
            ),
            (Some(_), None) if zapret.has(&host) || own.has(&host) => (host.clone() + EXCLUDED_YET_BROKEN.get(), Tone::Danger),
            (Some(_), None) => {
                exclude = true;
                (host.clone() + t(" без обхода открывается, а с ним нет. Добавьте его в «Исключения».", " opens without the bypass but not with it. Add it to Exclusions."), Tone::Warn)
            }
            (None, _) if let Some(why) = not_blocked => (host.clone() + why, Tone::Danger),
            (None, _) => {
                let what = if zapret.has(&host) {
                    format!("{}{}.", t("«Мои домены» не помогут: ", "My domains won't help: "), IN_ZAPRET.get())
                } else if own.has(&host) {
                    t("Уберите его из «Исключений», чтобы обход попробовал его открыть.", "Remove it from Exclusions so the bypass can try to open it.").into()
                } else if self.covered(&host) {
                    t("Обход его уже обрабатывает — попробуйте другую стратегию.", "The bypass already handles it — try another strategy.").into()
                } else {
                    add = true;
                    t("Добавьте его в «Мои домены».", "Add it to My domains.").into()
                };
                (format!("{host}{}{what}", t(" не открывается и без обхода: он заблокирован или не работает сам. ", " doesn't open without the bypass either: it is blocked or down. ")), Tone::Danger)
            }
        };
        if p.vpn.as_ref().is_some_and(|v| *v != self.prefs.get_or("TunAccepted", "")) {
            text += t(" Работает VPN, поэтому вывод может быть неверным.", " A VPN is running, so this may be wrong.");
            tone = Tone::Warn;
        }
        let Some(s) = &mut self.site_check else { return };
        (s.busy, s.result, s.text) = (false, Some(p.again), cell(text, tone));
        (s.can_add, s.can_exclude, s.opens_off) = (add, exclude, p.ms.is_some() && p.again.is_none());
    }

    /// Проверенный сайт — в «Мои домены» или в «Исключения», через 10 секунд проверить ещё раз.
    pub fn add_checked_site(&mut self, now: Dt, kind: EditKind) {
        let Some(host) = self.site_check.as_ref().map(|s| s.host.clone()) else { return };
        if self.add_sites(kind, &host)
            && let Some(s) = &mut self.site_check
        {
            (s.result, s.recheck) = (None, Some(now.add_secs(10)));
            (s.can_add, s.can_try_off, s.can_exclude) = (false, false, false);
            s.text = cell(t("Добавлено. Через 10 секунд проверю ещё раз…", "Added. Checking again in 10 seconds…"), Tone::Muted);
        }
    }

    pub(super) fn recheck_site(&mut self, now: Dt) {
        if self.site_check.as_ref().is_some_and(|s| s.recheck.is_some_and(|at| now >= at)) {
            self.probe_site();
        }
    }

    pub fn add_domains(&mut self, text: &str) -> bool {
        self.add_sites(EditKind::Domains, text)
    }

    /// Добавляет сайты в «Мои домены» или «Исключения» и перезапускает обход; false — добавлять нечего.
    fn add_sites(&mut self, kind: EditKind, text: &str) -> bool {
        if self.busy() {
            self.say(t("Подождите: обход сейчас включается или выключается", "Please wait: the bypass is being switched"), true);
            return false;
        }
        let path = self.list_path(kind);
        let done = self.z.ensure_user_files().and_then(|()| UserList::load(&path)).and_then(|mut l| {
            let r = l.add_from(text, false);
            if r.added > 0 {
                l.write(&path, false)?;
            }
            Ok((l.items[l.items.len() - r.added..].join(", "), r))
        });
        let excluded = if kind == EditKind::Domains { self.excluded_note(&domains_in(text)) } else { None };
        match done {
            Err(e) => self.say(e.to_string(), true),
            Ok((names, r)) if r.added > 0 => {
                let added = tf!("Добавлено в «{}»: {names}", "Added to {}: {names}", kind.title());
                self.log(added.as_str());
                let note = excluded.as_ref().map(|n| format!(". {n}")).unwrap_or_default();
                self.say(added + &note, excluded.is_some());
                self.restart();
                return true;
            }
            Ok((_, r)) if r.dup > 0 => {
                let note = excluded.as_ref().map(|n| format!(". {n}")).unwrap_or_default();
                let there = if kind == EditKind::Domains { t("Этот сайт уже есть в «Моих доменах»", "This site is already in My domains") } else { t("Этот сайт уже есть в «Исключениях»", "This site is already in Exclusions") };
                self.say(format!("{there}{note}"), excluded.is_some());
            }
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
