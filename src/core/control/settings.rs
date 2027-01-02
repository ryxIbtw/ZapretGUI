//! Страница «Настройки»: строки по вкладкам, что делает щелчок по каждой, и маленькие окна с вопросом.
use super::*;
use crate::pick::PickResult;
use crate::task::{DAYS, Task};
use crate::tf;
use crate::theme::{self, Rgb};
use crate::zapret::{FAKE_DISCORD, FAKE_GAME, Game, port_ranges};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Tile(Tile),
    Hotkey,
    Profiles,
    Apps,
    Notify,
    Weekly,
    AutoFix,
    Schedule,
    ScheduleDay,
    ScheduleTime,
    IpsetAuto,
    GameQuiet,
    PastVpn,
    GamePorts,
    FakeDiscord,
    FakeGame,
    Verify,
    Theme,
    Accent,
    Scale,
    Tiles,
    Services,
    UpdateZapret,
    UpdateApp,
    CheckUpdates,
    AutoZapret,
    AutoApp,
    Rollback,
    ZapretBack,
    Export,
    Import,
    Old,
    Shortcuts,
    Portable,
    Remove,
    NetProfile,
    Lang,
    Simple,
    NoAnim,
    Actions,
    /// Редактор цветов.
    Scheme,
    /// «Дополнительно»: показать или спрятать редкие настройки.
    More,
}

impl Setting {
    /// Подробное объяснение за знаком «?»; пусто — его нет.
    pub fn help(self) -> &'static str {
        match self {
            Setting::Tile(t) => t.help(),
            Setting::FakeDiscord | Setting::FakeGame => t(
                "Fake-файлы — «обманные» пакеты, которые zapret отправляет перед настоящими. Меняйте их, только если Discord или игры не подключаются.",
                "Fake files are decoy packets zapret sends before the real ones. Change them only if Discord or games don't connect.",
            ),
            Setting::AutoFix => t(
                "Если YouTube или Discord не открываются 5 минут подряд, программа сама пробует другие стратегии, пока не заработает: сначала лучшие по подборам и статистике, потом избранные, потом остальные.",
                "If YouTube or Discord don't open for 5 minutes, the app tries other strategies until one works: first the best by tests and statistics, then favorites, then the rest.",
            ),
            Setting::PastVpn => t(
                "Когда включён VPN, сайты открываются через него, и не видно, работает ли обход. Поэтому программа проверяет их напрямую, через сетевую карту. Провайдер видит эти проверки, как и без VPN. Сам VPN не меняется.",
                "When a VPN is on, sites open through it, so you can't tell whether the bypass works. The app therefore checks them directly, through the network card. Your provider sees these checks, as it would without the VPN. The VPN itself is not changed.",
            ),
            Setting::Portable => t(
                "Настройки, журнал и статистика хранятся рядом с программой, а не в реестре и папке пользователя. Удобно для флешки.",
                "Settings, the log and statistics are kept next to the app, not in the registry and the user folder. Handy for a USB stick.",
            ),
            Setting::NetProfile => t(
                "Когда компьютер подключится к этой сети, программа сама включит выбранный профиль. Удобно, если дома и на работе нужны разные стратегии.",
                "When the PC connects to this network, the app applies the chosen profile by itself. Handy if home and work need different strategies.",
            ),
            _ => "",
        }
    }
}

impl Tile {
    fn help(self) -> &'static str {
        match self {
            Tile::Autostart => t(
                "Обход ставится службой Windows и включается сам при запуске компьютера, даже если программа закрыта.",
                "The bypass is installed as a Windows service and starts with the PC, even if the app is closed.",
            ),
            Tile::Watchdog => t(
                "Сторож следит, чтобы обход не выключился сам: если winws упал, программа его перезапустит (не больше 3 раз за 5 минут).",
                "The watchdog keeps the bypass running: if winws crashes, the app restarts it (up to 3 times in 5 minutes).",
            ),
            Tile::Game => t(
                "Игровой фильтр — обход ещё и для портов игр (1024 и выше). Нужен, если заблокирована сама игра. Остальным играм он может помешать, поэтому без надобности не включайте. Голосу в Discord он обычно не нужен: сначала проверьте «Диагностика» → «Файл hosts» и попробуйте другую стратегию.",
                "Game filter — also bypass game ports (1024 and up). You need it if the game itself is blocked. It can get in the way of other games, so leave it off otherwise. Discord voice usually doesn't need it: first check Diagnostics → Hosts file and try another strategy.",
            ),
            Tile::Ipset => t(
                "IPSet — обход не только по названиям сайтов, но и по IP-адресам из списка. «Выкл» — только по сайтам, для YouTube и Discord этого обычно хватает. «По списку» — ещё и адреса из списка: если не открываются другие сервисы. «Все IP» — весь трафик: часть сайтов ломается, включайте ненадолго.",
                "IPSet — bypass by IP addresses from a list, not only by site names. “Off” — by site names only, usually enough for YouTube and Discord. “List” — listed addresses too, when other services don't open. “Any IP” — all traffic: some sites break, use it only for a while.",
            ),
            Tile::Ws => t(
                "YouTube WS (zapret 2) — отдельный обход для серверов видео YouTube. Чаще помогает, когда сайт открывается, а видео не грузится, но видео идёт медленнее. Чем ближе к вам сервер Google, тем быстрее. По умолчанию включён (ws-disorder). Если видео тормозит — попробуйте другой режим или выключите.",
                "YouTube WS (zapret 2) — a separate bypass for YouTube video servers. It often helps when the site opens but videos don't load, at the cost of speed. The closer the Google server, the faster. On by default (ws-disorder). If videos stall, try another mode or turn it off.",
            ),
            _ => "",
        }
    }

    pub fn name(self) -> &'static str {
        ALL_TILES.iter().position(|(x, _)| *x == self).map_or("", |i| TILE_NAMES[i].get())
    }
}

/// Чем заканчивается строка настройки.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Look {
    Switch(bool),
    Choice(String, Vec<(String, bool)>),
    /// Открывает окно; рядом — что выбрано сейчас.
    Button(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: Setting,
    pub name: &'static str,
    pub hint: String,
    pub look: Look,
}

pub const TABS: [Text; 4] = [Text("Основное", "General"), Text("Обход", "Bypass"), Text("Вид", "Look"), Text("Обслуживание", "Maintenance")];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Ports,
    Time,
    Color,
    Hotkey,
}

/// Маленькое окно с одним-двумя полями.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub ask: Ask,
    pub title: &'static str,
    pub hint: &'static str,
    pub labels: Vec<&'static str>,
    pub values: Vec<String>,
    pub error: String,
    /// Нажатое сочетание: модификаторы и клавиша.
    keys: Option<(u32, u32)>,
}

const ALL_TILES: [(Tile, &str); 7] = [
    (Tile::Autostart, "auto"),
    (Tile::Watchdog, "watch"),
    (Tile::Ws, "ws"),
    (Tile::Game, "game"),
    (Tile::Ipset, "ipset"),
    (Tile::GuiStart, "guistart"),
    (Tile::CloseToTray, "tray"),
];

pub(crate) const THEMES: [(&str, Text); 7] = [
    ("system", Text("Как в Windows", "Like Windows")), ("dark", Text("Графитовая", "Graphite")), ("light", Text("Светлая", "Light")),
    ("amoled", Text("Чёрная", "Black")), ("warm", Text("Тёплая", "Warm")), ("contrast", Text("Контрастная", "High contrast")),
    ("custom", Text("Своя…", "Custom…")),
];
pub(crate) const ACCENTS: [(&str, Text); 8] = [
    ("auto", Text("Авто", "Auto")), ("green", Text("Зелёный", "Green")), ("blue", Text("Синий", "Blue")), ("purple", Text("Фиолетовый", "Purple")),
    ("orange", Text("Оранжевый", "Orange")), ("pink", Text("Розовый", "Pink")), ("windows", Text("Как в Windows", "Like Windows")), ("custom", Text("Свой цвет…", "Custom…")),
];
const DAY_NAMES: [Text; 8] = [
    Text("Каждый день", "Every day"), Text("Понедельник", "Monday"), Text("Вторник", "Tuesday"), Text("Среда", "Wednesday"),
    Text("Четверг", "Thursday"), Text("Пятница", "Friday"), Text("Суббота", "Saturday"), Text("Воскресенье", "Sunday"),
];

fn pick_one(all: &[(&str, Text)], cur: &str) -> Look {
    let cur = all.iter().position(|(k, _)| *k == cur).unwrap_or(0);
    Look::Choice(all[cur].1.get().trim_end_matches('…').into(), all.iter().enumerate().map(|(i, (_, n))| (n.get().to_string(), i == cur)).collect())
}

/// «4:00» → «04:00»; None — не время.
fn time_of_day(s: &str) -> Option<String> {
    let (h, m) = s.trim().split_once(':')?;
    let num = |s: &str, max: u32| (s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse().ok())?.filter(|n: &u32| *n < max);
    let (h, m) = (num(h, 24)?, num(m, 60).filter(|_| m.len() == 2)?);
    Some(format!("{h:02}:{m:02}"))
}

/// Имя клавиши для подписи; None — такая клавиша для сочетания не годится.
pub fn key_name(vk: u32) -> Option<String> {
    Some(match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        0x60..=0x69 => format!("Num{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        0x21 => "PageUp".into(),
        0x22 => "PageDown".into(),
        0x23 => "End".into(),
        0x24 => "Home".into(),
        0x25 => "←".into(),
        0x26 => "↑".into(),
        0x27 => "→".into(),
        0x28 => "↓".into(),
        0x13 => "Pause".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0xC0 => "`".into(),
        _ => return None,
    })
}

/// Alt = 1, Ctrl = 2, Shift = 4, Win = 8 — так же и в Windows, и в настройках.
pub fn hotkey_text(mods: u32, vk: u32) -> String {
    let part = |bit: u32, s: &'static str| if mods & bit != 0 { s } else { "" };
    format!("{}{}{}{}{}", part(2, "Ctrl+"), part(1, "Alt+"), part(4, "Shift+"), part(8, "Win+"), key_name(vk).unwrap_or_else(|| format!("#{vk}")))
}

/// Строка, за которой спрятаны редкие настройки.
pub(super) fn more_row(hint: &str, open: bool) -> Row {
    Row { id: Setting::More, name: t("Дополнительно", "Advanced"), hint: hint.into(), look: Look::Button(if open { t("скрыть", "hide") } else { t("показать", "show") }.into()) }
}

impl Control {
    // ---------- что показать ----------

    /// Строки вкладки; редкие — только когда открыто «Дополнительно».
    pub fn settings(&self, tab: usize) -> Vec<Row> {
        self.rows(tab, self.more)
    }

    /// more — вместе с редкими настройками.
    pub(super) fn rows(&self, tab: usize, more: bool) -> Vec<Row> {
        let tiles = self.tiles();
        let mut v = Vec::new();
        let mut add = |id, name, hint: &str, look| v.push(Row { id, name, hint: hint.into(), look });
        let on = |name: &str, def: bool| Look::Switch(self.prefs.flag(name, def));
        // то, что стоит плиткой на главной, здесь не повторяется
        let here = |t: Tile| !tiles.contains(&t) && (t != Tile::Ws || self.z.has_ws());
        let tile = |t: Tile| {
            let c = self.choices(t);
            if c.is_empty() { return Look::Switch(self.tile_on(t)) }
            Look::Choice(c.iter().find(|(_, on)| *on).map(|(s, _)| s.clone()).unwrap_or_default(), c)
        };
        match tab {
            0 => {
                if here(Tile::GuiStart) { add(Setting::Tile(Tile::GuiStart), t("Программа с Windows", "App with Windows"), t("сразу свёрнутой в трей", "minimized to tray"), tile(Tile::GuiStart)) }
                if here(Tile::CloseToTray) { add(Setting::Tile(Tile::CloseToTray), t("Крестик — в трей", "Close to tray"), t("выход — через значок в трее", "quit via the tray icon"), tile(Tile::CloseToTray)) }
                let key = self.hotkey().map_or(t("выкл", "off").into(), |(m, k)| hotkey_text(m, k));
                add(Setting::Hotkey, t("Горячая клавиша", "Hotkey"), t("включить или выключить обход откуда угодно", "turn the bypass on or off from anywhere"), Look::Button(key));
                add(Setting::Profiles, t("Профили", "Profiles"), t("стратегия, игровой фильтр и IPSet одним щелчком", "strategy, game filter and IPSet in one click"), Look::Button(self.prefs.get_or("Profile", "")));
                if let Some((net, look)) = self.net_choice() { add(Setting::NetProfile, t("Профиль для этой сети", "Profile for this network"), &net, look) }
                let apps: Vec<String> = self.programs().iter().map(|p| p.trim_end_matches(".exe").to_string()).collect();
                add(Setting::Apps, t("Обход вместе с программами", "Bypass with programs"), t("включать, когда запущена игра или Discord", "turn on while a game or Discord runs"), Look::Button(if apps.is_empty() { t("нет", "none").into() } else { apps.join(", ") }));
                add(Setting::Notify, t("Сообщать о сбоях", "Notify about problems"), t("уведомление из трея, когда сайты перестали открываться", "tray message when sites stop opening"), on("NotifyBroken", true));
                add(Setting::Weekly, t("Сводка за неделю", "Weekly summary"), t("раз в неделю из трея: сколько работало и сколько сбоев", "weekly from the tray: uptime and outages"), on("WeeklySummary", true));
            }
            1 => {
                for (t, name, hint) in [
                    (Tile::Autostart, t("Обход с Windows", "Bypass with Windows"), t("включится сам, как служба", "turns on by itself, as a service")),
                    (Tile::Watchdog, t("Сторож", "Watchdog"), t("перезапуск, если обход упал", "restart if the bypass crashes")),
                    (Tile::Ws, "YouTube WS", t("чинит загрузку видео", "fixes video loading")),
                    (Tile::Game, t("Игровой фильтр", "Game filter"), t("для заблокированных игр", "for blocked games")),
                    (Tile::Ipset, "IPSet", t("обход по IP-адресам", "bypass by IP address")),
                ] {
                    if here(t) { add(Setting::Tile(t), name, hint, tile(t)) }
                }
                add(Setting::AutoFix, t("Автовосстановление", "Auto-recovery"), t("сайты не открываются 5 минут — пробовать другие стратегии", "if sites don't open for 5 minutes, try other strategies"), on("AutoFix", false));
                add(Setting::Schedule, t("Подбор по расписанию", "Scheduled test"), t("быстрый подбор; лучшая стратегия применится сама", "a quick test; the best strategy is applied by itself"), Look::Switch(self.scheduled));
                // без расписания день и время ни на что не влияют
                if self.scheduled {
                    let day = DAYS.iter().position(|d| *d == self.schedule_day()).unwrap_or(7);
                    let days = DAY_NAMES.iter().enumerate().map(|(i, d)| (d.get().to_string(), i == day)).collect();
                    add(Setting::ScheduleDay, t("День подбора", "Test day"), t("когда компьютер включён", "when the PC is on"), Look::Choice(DAY_NAMES[day].get().into(), days));
                    add(Setting::ScheduleTime, t("Время подбора", "Test time"), t("лучше ночью: интернет ненадолго прерывается", "better at night: the connection drops briefly"), Look::Button(self.schedule_time()));
                }
                add(Setting::IpsetAuto, t("Обновлять IPSet раз в неделю", "Update IPSet weekly"), t("список адресов скачается сам", "the address list downloads by itself"), on("IpsetAuto", false));
                let row = more_row(t("VPN, игры, порты и fake-файлы", "VPN, games, ports and fake files"), self.more);
                add(row.id, row.name, &row.hint, row.look);
                if !more { return v }
                add(Setting::PastVpn, t("Проверять мимо VPN", "Check past the VPN"), t("плашки и подбор не ошибаются, когда включён VPN", "the cards and the test stay right with a VPN on"), on("CheckPastVpn", true));
                add(Setting::GameQuiet, t("Тишина в играх", "Quiet in games"), t("не проверять сайты в полноэкранной игре", "don't check sites during a fullscreen game"), on("GameQuiet", true));
                let g = self.z.game();
                add(Setting::GamePorts, t("Порты игрового фильтра", "Game filter ports"), t("менять, только если игре нужны другие", "change only if a game needs others"), Look::Button(format!("TCP {}, UDP {}", g.tcp, g.udp)));
                for (id, file, name) in [(Setting::FakeDiscord, FAKE_DISCORD, t("Fake-файл для Discord", "Fake file for Discord")), (Setting::FakeGame, FAKE_GAME, t("Fake-файл для игр", "Fake file for games"))] {
                    let cur = self.z.current_fake(file);
                    let all: Vec<_> = self.z.fake_files().into_iter().map(|f| { let on = Some(&f) == cur.as_ref(); (f, on) }).collect();
                    if !all.is_empty() { add(id, name, t("обманные пакеты; менять, если нет подключения", "decoy packets; change if there is no connection"), Look::Choice(cur.unwrap_or(t("свой", "own").into()), all)) }
                }
            }
            3 => return self.upkeep_rows(more),
            _ => {
                let langs = vec![("Русский".to_string(), !crate::lang::is_en()), ("English".to_string(), crate::lang::is_en())];
                add(Setting::Lang, t("Язык", "Language"), t("по умолчанию — как в Windows", "same as Windows by default"), Look::Choice(t("Русский", "English").into(), langs));
                add(Setting::Simple, t("Простой режим", "Simple mode"), t("только кнопка и состояние", "just the button and status"), Look::Switch(self.simple()));
                add(Setting::Theme, t("Тема", "Theme"), t("фон и цвет текста", "background and text color"), pick_one(&THEMES, &self.prefs.get_or("Theme", "system")));
                let own = self.prefs.get_or("Theme", "") == "custom";
                // в своей схеме акцент выбирается вместе с остальными цветами
                if !own { add(Setting::Accent, t("Цвет", "Color"), t("кнопки и переключатели", "buttons and switches"), pick_one(&ACCENTS, &self.prefs.get_or("Accent", "auto"))); }
                add(Setting::Scheme, t("Редактор цветов", "Color editor"), t("свой фон, карточки, текст и акцент", "your own background, cards, text and accent"), Look::Button(if own { t("своя схема", "custom scheme").into() } else { String::new() }));
                let scale = self.scale();
                add(Setting::Scale, t("Масштаб", "Scale"), t("текст и кнопки; крупный текст Windows добавляется сам", "text and buttons; Windows text size is added by itself"), Look::Choice(format!("{scale}%"), theme::SCALES.iter().map(|s| (format!("{s}%"), *s == scale)).collect()));
                add(Setting::NoAnim, t("Без анимаций", "No animations"), t("всё переключается сразу", "everything switches instantly"), on("NoAnim", false));
                if self.simple() {
                    return v;
                }
                let list = ALL_TILES.iter().filter(|(t, _)| *t != Tile::Ws || self.z.has_ws()).map(|(t, _)| (t.name().to_string(), tiles.contains(t))).collect();
                add(Setting::Tiles, t("Плитки на главной", "Tiles on Home"), t("остальные настройки видны здесь", "the other settings are shown here"), Look::Choice(tiles.len().to_string(), list));
                let picked = self.actions();
                let mut list: Vec<_> = ACTIONS.iter().enumerate().map(|(i, (_, n))| (n.get().to_string(), picked.contains(&i))).collect();
                list.push((t("Как было по умолчанию", "Reset to default").into(), false));
                add(Setting::Actions, t("Кнопки внизу главной", "Buttons at the bottom of Home"), t("до трёх", "up to three"), Look::Choice(picked.len().to_string(), list));
                let own: Vec<String> = self.own_services().into_iter().map(|(n, _)| n).collect();
                add(Setting::Services, t("Свои сервисы на главной", "Own services on Home"), t("следить не только за YouTube и Discord", "watch more than YouTube and Discord"), Look::Button(if own.is_empty() { t("нет", "none").into() } else { own.join(", ") }));
            }
        }
        v
    }

    pub fn scale(&self) -> u32 {
        self.prefs.get_or("Scale", "100").parse().ok().filter(|s| theme::SCALES.contains(s)).unwrap_or(100)
    }

    /// Сочетание для включения и выключения обхода; None — выключено.
    pub fn hotkey(&self) -> Option<(u32, u32)> {
        self.prefs.flag("Hotkey", false).then(|| self.hotkey_keys())
    }

    fn hotkey_keys(&self) -> (u32, u32) {
        let s = self.prefs.get_or("HotkeyKeys", "3,90");
        let keys = s.split_once(',').and_then(|(m, k)| Some((m.parse().ok()?, k.parse().ok()?)));
        keys.filter(|(m, k)| *m < 16 && *k > 0 && *k < 256).unwrap_or((3, 90))
    }

    fn schedule_day(&self) -> String {
        Some(self.prefs.get_or("ScheduleDay", "SUN")).filter(|d| DAYS.contains(&d.as_str())).unwrap_or("SUN".into())
    }

    fn schedule_time(&self) -> String {
        time_of_day(&self.prefs.get_or("ScheduleTime", "04:00")).unwrap_or("04:00".into())
    }

    // ---------- щелчки ----------

    /// Переключатель или кнопка.
    pub fn press_setting(&mut self, id: Setting) {
        let mut flip = |name: &str, def: bool| {
            let on = !self.prefs.flag(name, def);
            self.save(name, if on { "1" } else { "0" });
            on
        };
        match id {
            Setting::Tile(t) => self.flip(t),
            Setting::Notify => drop(flip("NotifyBroken", true)),
            Setting::Weekly => drop(flip("WeeklySummary", true)),
            Setting::GameQuiet => drop(flip("GameQuiet", true)),
            Setting::PastVpn => {
                direct::set_on(flip("CheckPastVpn", true));
                self.check_now();
            }
            Setting::IpsetAuto => {
                flip("IpsetAuto", false);
                self.ipset_at = None;
            }
            Setting::AutoFix => {
                let on = flip("AutoFix", false);
                self.tried.clear();
                self.bad_streak = 0;
                self.gave_up = None;
                self.log(if on { t("Автовосстановление включено", "Auto-recovery on") } else { t("Автовосстановление выключено", "Auto-recovery off") });
            }
            Setting::NoAnim => {
                flip("NoAnim", false);
                self.out.push(Effect::Look);
            }
            Setting::Simple => self.set_simple(!self.simple()),
            Setting::More => self.more = !self.more,
            Setting::AutoZapret => drop(flip("ZapretAutoUpdate", false)),
            Setting::AutoApp => drop(flip("GuiAutoUpdate", false)),
            Setting::Schedule => self.set_task(self.pick_task(), !self.scheduled),
            Setting::Scheme => self.out.push(Effect::EditScheme),
            Setting::Profiles => self.open_editor(EditKind::Profiles),
            Setting::Apps => self.open_editor(EditKind::Apps),
            Setting::Services => self.open_editor(EditKind::Services),
            Setting::Verify => drop(self.verify_files()),
            Setting::Hotkey => {
                let (m, k) = self.hotkey_keys();
                self.ask(Ask::Hotkey, t("Горячая клавиша", "Hotkey"), t("Нажмите сочетание, например Ctrl+Alt+Z или Ctrl+Shift+F9.", "Press a shortcut, e.g. Ctrl+Alt+Z or Ctrl+Shift+F9."), &[""], [hotkey_text(m, k)].into());
                if let Some(p) = &mut self.prompt {
                    p.keys = Some((m, k));
                }
            }
            Setting::GamePorts => {
                let g = self.z.game();
                self.ask(Ask::Ports, t("Порты игрового фильтра", "Game filter ports"), t("Например: 1024-65535 или 1024-1934,1936-65535", "E.g. 1024-65535 or 1024-1934,1936-65535"), &["TCP", "UDP"], [g.tcp, g.udp].into());
            }
            Setting::ScheduleTime => self.ask(Ask::Time, t("Время подбора", "Test time"), t("Часы и минуты, например 04:00", "Hours and minutes, e.g. 04:00"), &[""], [self.schedule_time()].into()),
            _ => self.press_upkeep(id),
        }
    }

    /// Выбран вариант с этим номером.
    pub fn choose_setting(&mut self, id: Setting, i: usize) {
        match id {
            Setting::Tile(t) => self.choose(t, i),
            Setting::Theme if THEMES.get(i).is_some_and(|x| x.0 == "custom") && self.scheme().is_none() => self.out.push(Effect::EditScheme),
            Setting::Theme => self.save_look("Theme", THEMES.get(i).map(|x| x.0)),
            Setting::Accent if ACCENTS.get(i).is_some_and(|x| x.0 == "custom") => {
                self.ask(Ask::Color, t("Свой цвет", "Custom color"), t("Выберите цвет или впишите код, например 34D399.", "Pick a color or type a code, e.g. 34D399."), &[""], [format!("{:06X}", self.custom_color().0)].into());
            }
            Setting::Accent => self.save_look("Accent", ACCENTS.get(i).map(|x| x.0)),
            Setting::Scale => {
                let s = theme::SCALES.get(i).map(u32::to_string);
                self.save_look("Scale", s.as_deref());
            }
            Setting::Lang if i < 2 => {
                self.save("Lang", ["ru", "en"][i]);
                self.out.push(Effect::Lang(i == 1));
            }
            Setting::Actions => self.flip_action(i),
            Setting::NetProfile => self.choose_net_profile(i),
            Setting::ScheduleDay => {
                if let Some(d) = DAYS.get(i) {
                    self.save("ScheduleDay", d);
                    self.reschedule();
                }
            }
            Setting::Tiles => {
                let all: Vec<_> = ALL_TILES.iter().filter(|(t, _)| *t != Tile::Ws || self.z.has_ws()).collect();
                let Some((_, key)) = all.get(i) else { return };
                let mut keys = split(&self.prefs.get_or("Tiles", DEFAULT_TILES), ',');
                let n = keys.len();
                keys.retain(|k| k.trim() != *key);
                if keys.len() == n {
                    keys.push(key.to_string());
                }
                self.save("Tiles", &keys.join(","));
            }
            Setting::FakeDiscord | Setting::FakeGame => {
                if self.busy() {
                    return;
                }
                let (file, what) = if id == Setting::FakeGame { (FAKE_GAME, t("Игровой фильтр UDP", "Game filter UDP")) } else { (FAKE_DISCORD, "Discord UDP") };
                let Some(name) = self.z.fake_files().get(i).cloned() else { return };
                if self.z.current_fake(file).as_ref() == Some(&name) {
                    return;
                }
                match self.z.set_fake(file, &name) {
                    Ok(()) => {
                        self.log(format!("{}{what}: {name}", t("Fake-файл ", "Fake file ")));
                        self.restart();
                    }
                    Err(e) => self.say(e.to_string(), true),
                }
            }
            _ => {}
        }
    }

    /// Ctrl и колесо мыши: масштаб на шаг больше или меньше.
    pub fn zoom(&mut self, more: bool) {
        let i = theme::SCALES.iter().position(|s| *s == self.scale()).unwrap_or(0);
        let next = if more { i + 1 } else { i.wrapping_sub(1) };
        if let Some(s) = theme::SCALES.get(next) {
            self.save_look("Scale", Some(&s.to_string()));
            self.say(tf!("Масштаб {s}%", "Scale {s}%"), false);
        }
    }

    /// Кнопка с солнцем или луной: светлая тема ↔ тёмная, а бежевая ↔ чёрная. windows_light — тема самой Windows.
    pub fn flip_theme(&mut self, windows_light: bool) {
        let next = match self.prefs.get_or("Theme", "system").as_str() {
            "light" => "dark",
            "warm" => "amoled",
            "amoled" => "warm",
            "dark" | "contrast" => "light",
            _ if windows_light => "dark",
            _ => "light",
        };
        self.save_look("Theme", Some(next));
    }

    fn save_look(&mut self, name: &str, value: Option<&str>) {
        if let Some(v) = value {
            self.save(name, v);
            self.out.push(Effect::Look);
        }
    }

    /// Сохранённая своя схема.
    pub fn scheme(&self) -> Option<theme::Scheme> {
        theme::Scheme::parse(&self.prefs.get_or("Scheme", ""))
    }

    pub fn save_scheme(&mut self, s: theme::Scheme) {
        self.save("Scheme", &s.to_text());
        self.save_look("Theme", Some("custom"));
    }

    pub fn custom_color(&self) -> Rgb {
        Rgb(u32::from_str_radix(&self.prefs.get_or("AccentCustom", ""), 16).map_or(0x34D399, |c| c & 0xFF_FFFF))
    }

    // ---------- окно с вопросом ----------

    fn ask(&mut self, ask: Ask, title: &'static str, hint: &'static str, labels: &[&'static str], values: Vec<String>) {
        self.prompt = Some(Prompt { ask, title, hint, labels: labels.to_vec(), values, error: String::new(), keys: None });
    }

    pub fn prompt(&self) -> Option<&Prompt> {
        self.prompt.as_ref()
    }

    pub fn close_prompt(&mut self) {
        self.prompt = None;
    }

    /// Нажато сочетание, пока открыто его окно.
    pub fn hotkey_pressed(&mut self, mods: u32, vk: u32) {
        let Some(p) = self.prompt.as_mut().filter(|p| p.ask == Ask::Hotkey) else { return };
        let Some(_) = key_name(vk) else { return };
        let function = (0x70..=0x87).contains(&vk);
        if mods & 11 == 0 && !function {
            p.error = t("Нужна клавиша Ctrl, Alt или Win вместе с буквой — иначе сочетание будет мешать печатать.", "Use Ctrl, Alt or Win with the key — otherwise the shortcut gets in the way of typing.").into();
            return;
        }
        p.keys = Some((mods, vk));
        p.values = vec![hotkey_text(mods, vk)];
        p.error.clear();
    }

    pub fn hotkey_off(&mut self) {
        self.prompt = None;
        if self.prefs.flag("Hotkey", false) {
            self.save("Hotkey", "0");
            self.log(t("Горячая клавиша выключена", "Hotkey off"));
            self.out.push(Effect::Hotkey(None));
        }
    }

    pub fn accept_prompt(&mut self, values: &[String]) {
        let Some(mut p) = self.prompt.take() else { return };
        let get = |i: usize| values.get(i).map(|s| s.trim().to_string()).unwrap_or_default();
        match p.ask {
            Ask::Hotkey => {
                let Some((m, k)) = p.keys else { return };
                self.save("HotkeyKeys", &format!("{m},{k}"));
                self.save("Hotkey", "1");
                self.log(format!("{}{}", t("Горячая клавиша: ", "Hotkey: "), hotkey_text(m, k)));
                return self.out.push(Effect::Hotkey(Some((m, k))));
            }
            Ask::Ports => {
                if let (Some(tcp), Some(udp)) = (port_ranges(&get(0)), port_ranges(&get(1))) {
                    if self.busy() {
                        return;
                    }
                    let mode = self.z.game().mode;
                    if let Err(e) = self.z.set_game(&Game { mode, tcp: tcp.clone(), udp: udp.clone() }) {
                        return self.say(e.to_string(), true);
                    }
                    self.log(format!("{}{tcp}, UDP {udp}", t("Порты игрового фильтра: TCP ", "Game filter ports: TCP ")));
                    if mode != GameMode::Disabled {
                        self.restart();
                    }
                    return;
                }
                p.error = t("Порты нужны в виде 1024-65535 или 80,443", "Enter ports as 1024-65535 or 80,443").into();
            }
            Ask::Time => {
                if let Some(time) = time_of_day(&get(0)) {
                    self.save("ScheduleTime", &time);
                    return self.reschedule();
                }
                p.error = t("Время нужно в виде 04:00", "Enter the time as 04:00").into();
            }
            Ask::Color => {
                let hex = get(0).trim_start_matches('#').to_string();
                if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    self.save("AccentCustom", &hex.to_uppercase());
                    return self.save_look("Accent", Some("custom"));
                }
                p.error = t("Код цвета — шесть знаков, например 34D399", "A color code has six characters, e.g. 34D399").into();
            }
        }
        p.values = values.to_vec();
        self.prompt = Some(p);
    }

    // ---------- задачи планировщика ----------

    fn pick_task(&self) -> Task {
        Task::Pick { day: self.schedule_day(), time: self.schedule_time() }
    }

    pub(super) fn set_task(&mut self, task: Task, on: bool) {
        if !self.task_busy {
            self.task_busy = true;
            self.out.push(Effect::SetTask(task, on));
        }
    }

    /// Поменяли день или время: включённая задача создаётся заново.
    pub(super) fn reschedule(&mut self) {
        if self.scheduled {
            self.task_busy = false; // последнее изменение важнее того, что ещё выполняется
            self.set_task(self.pick_task(), true);
        }
    }

    /// Какие задачи есть в Windows на самом деле.
    pub fn tasks_seen(&mut self, logon: bool, scheduled: bool) {
        (self.gui_start, self.scheduled) = (logon, scheduled);
    }

    pub fn gui_start(&self) -> bool {
        self.gui_start
    }

    pub fn task_done(&mut self, task: &Task, on: bool, r: Result<(), String>) {
        self.task_busy = false;
        if let Err(e) = r {
            return self.out.push(Effect::Failed(t("Планировщик", "Task Scheduler").into(), e));
        }
        match task {
            Task::Logon => {
                self.gui_start = on;
                self.log(if on { t("Запуск программы с Windows включён", "Launch app with Windows on") } else { t("Запуск программы с Windows выключен", "Launch app with Windows off") });
            }
            Task::Pick { day, time } => {
                self.scheduled = on;
                let day = DAYS.iter().position(|d| d == day).map_or("", |i| DAY_NAMES[i].get()).to_lowercase();
                self.log(if on { format!("{}{day}, {time}", t("Подбор по расписанию включён: ", "Scheduled test on: ")) } else { t("Подбор по расписанию выключен", "Scheduled test off").into() });
            }
        }
    }

    // ---------- подбор по расписанию ----------

    /// Планировщик разбудил программу: сначала узнать, не мешает ли VPN.
    pub fn scheduled_pick(&mut self) {
        if self.busy() || self.helping() || self.setup.is_some() {
            return self.log(t("Подбор по расписанию пропущен: программа занята", "Scheduled test skipped: the app is busy"));
        }
        self.out.push(Effect::CheckScheduled);
    }

    pub fn scheduled_checked(&mut self, now: Dt, check: &PickCheck) {
        if self.busy() || self.helping() || self.setup.is_some() {
            return self.log(t("Подбор по расписанию пропущен: программа занята", "Scheduled test skipped: the app is busy"));
        }
        let tun = check.tun.as_ref().filter(|n| **n != self.prefs.get_or("TunAccepted", ""));
        if let Some(vpn) = check.fake.as_ref().or(tun).filter(|_| !check.past) {
            return self.log(format!(
                "{}{vpn}{}",
                t("Подбор по расписанию пропущен: работает VPN (", "Scheduled test skipped: a VPN is running ("),
                t(") — результат был бы неверным", ") — the result would be wrong")
            ));
        }
        self.strategies = self.z.strategies();
        let mut list = self.quick_list(now);
        if list.len() < 2 {
            list = self.strategies.iter().take(8).cloned().collect();
        }
        if list.is_empty() {
            return;
        }
        if !list.contains(&self.selected) && self.strategies.contains(&self.selected) {
            list.insert(0, self.selected.clone()); // текущая — для сравнения
        }
        self.log(format!("{}{}", t("Подбор по расписанию: ", "Scheduled test: "), list.join(", ")));
        self.begin_pick(list, Mode::Standard, false, check.past, true);
    }

    /// Лучшая применяется, только если она и правда лучше текущей.
    pub(super) fn scheduled_done(&mut self, ranked: &[PickResult], trust: bool, was_active: bool, prev: String) {
        let best = ranked.iter().find(|r| r.works());
        let cur = ranked.iter().find(|r| r.name == prev && r.works());
        let better = best.filter(|b| trust && was_active && b.name != prev && cur.is_none_or(|c| (b.opened(), b.ok, b.ping_ok) > (c.opened(), c.ok, c.ping_ok)));
        if let Some(b) = better {
            let name = b.name.clone();
            self.log(format!("{}{name}{}{prev})", t("Подбор по расписанию: включаю ", "Scheduled test: switching to "), t(" (лучше, чем ", " (better than ")));
            self.notify(Notice::Info, t("Стратегия обновлена", "Strategy updated"), format!("{}{name}", t("По расписанию найдена лучше: ", "A better one was found: ")));
            let before = self.prefs.get_or("PrevStrategy", "");
            self.save("PrevStrategy", &prev);
            self.save("Strategy", &name);
            self.selected = name;
            return self.start(OnFail::GoBack { back: prev, prev: before });
        }
        self.log(format!("{}{prev})", t("Подбор по расписанию: текущая стратегия осталась (", "Scheduled test: kept the current strategy (")));
        if was_active {
            self.start(OnFail::StillOff);
        }
    }

    // ---------- стратегии: своя и прошлая ----------

    pub fn prev_strategy(&self) -> Option<String> {
        self.prefs.get("PrevStrategy").filter(|p| *p != self.selected && self.strategies.contains(p))
    }

    pub fn restore_prev(&mut self) {
        if let Some(p) = self.prev_strategy() {
            self.select(&p);
        }
    }

    /// Записать свою стратегию; use_it — сразу её включить.
    pub fn save_own(&mut self, name: &str, body: &str, use_it: bool) -> Result<(), String> {
        let name = name.trim();
        self.z.save_own_strategy(name, body)?;
        self.strategies = self.z.strategies();
        self.pages_rev += 1;
        self.log(format!("{}{name}", t("Сохранена своя стратегия: ", "Own strategy saved: ")));
        if !use_it {
            self.say(format!("{}{name}{}", t("Стратегия «", "Strategy “"), t("» сохранена", "” saved")), false);
        } else if name == self.selected {
            self.restart(); // правили ту, что включена
        } else {
            self.select(name);
        }
        Ok(())
    }

    /// Команда --on (1), --off (2) или --toggle (3) из командной строки.
    pub fn command_line(&mut self, cmd: usize) {
        if self.busy() || cmd == 1 && self.running || cmd == 2 && !self.is_active() || self.help_first() {
            return;
        }
        match cmd {
            1 | 3 => self.toggle(),
            2 => self.stop(),
            _ => {}
        }
    }
}

const TILE_NAMES: [Text; 7] = [
    Text("Обход с Windows", "Bypass with Windows"), Text("Сторож", "Watchdog"), Text("YouTube WS", "YouTube WS"), Text("Игровой фильтр", "Game filter"),
    Text("IPSet", "IPSet"), Text("Программа с Windows", "App with Windows"), Text("Крестик — в трей", "Close to tray"),
];
