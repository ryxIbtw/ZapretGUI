//! Поведение программы: включение и выключение, сторож, проверки сайтов, автовосстановление, пауза, предупреждения.
//! Сам модуль ничего не запускает: он отвечает, что сделать (`Effect`), а делает это `app::engine`.
use super::direct;
use super::dt::Dt;
use super::journal::{Journal, SteadyValue};
use super::lang::t;
use super::net_check::{DISCORD, VIDEO, YOUTUBE, host_of, urls};
use super::prefs::Prefs;
use super::recovery::{MAX_TRIES, RestartGuard, WatchStep};
use super::stats::{Rec, Service, StatsFile, View};
use super::zapret::{GameMode, Ipset, WS_DEFAULT, Zapret};
use crate::tf;
use super::flow_test::Mode;
use super::task::Task;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

mod comfort;
mod editor;
mod find;
mod game;
mod picking;
mod settings;
mod steps;
mod upkeep;
pub use comfort::*;
pub use editor::*;
pub use find::*;
pub use picking::*;
pub use settings::*;
pub use steps::*;
pub use upkeep::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Muted,
    Accent,
    Good,
    Warn,
    Danger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Info,
    Warning,
    Error,
}

/// Что сделать снаружи.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Стратегия и «ставить службой». Ответ — `finished`.
    Start(String, bool),
    /// Ответ — `finished`.
    Stop,
    /// Проверить сайты. Ответ — `checked`.
    Check,
    /// Уведомление из трея.
    Notify(Notice, String, String),
    /// Короткая строка внизу окна; true — ошибка.
    Say(String, bool),
    /// Действие не получилось: название и причина.
    Failed(String, String),
    /// Обход не включился: название и причина. В окне — ещё и что с этим сделать.
    NotStarted(String, String),
    /// Скопировать текст и сказать об этом.
    Copy(String, &'static str),
    /// Узнать, что мешает подбору. Ответ — `setup_checked`.
    CheckPick,
    /// Подобрать стратегию: события — `pick_event`, конец — `picked`.
    /// past — проверять мимо VPN.
    Pick { list: Vec<String>, mode: Mode, flowseal: bool, past: bool, prev: String },
    CancelPick,
    /// Подбор по расписанию: узнать, что ему мешает. Ответ — `scheduled_checked`.
    CheckScheduled,
    /// Открывается ли сайт. Ответ — `probed`.
    Probe(String),
    /// Скачать список IPSet; true — раз в неделю, без человека. Ответ — `ipset_fetched`.
    FetchIpset(bool),
    /// Создать или убрать задачу планировщика. Ответ — `task_done`.
    SetTask(Task, bool),
    /// Поменялись тема, цвет или масштаб.
    Look,
    /// Открыть редактор цветов.
    EditScheme,
    /// Включили или выключили простой режим.
    Layout,
    /// Выбран язык; true — английский.
    Lang(bool),
    /// Занять сочетание клавиш: модификаторы и клавиша; None — отпустить.
    Hotkey(Option<(u32, u32)>),
    /// Открыть страницу «Диагностика».
    ShowDiagnostics,
    /// Выключить обход, проверить сайт (None — есть ли вообще интернет), включить обратно. Ответ — `probed_off`.
    ProbeOff { url: Option<String>, strategy: String, service: bool },
    /// Открыть «Настройки» на вкладке «Обход».
    ShowBypassSettings,
    /// Не вышли ли новые версии. Ответ — `updates_seen`.
    CheckUpdates,
    /// Последний релиз; true — автообновление. Ответ — `release_found`.
    FindRelease(Target, bool),
    /// Релиз zapret с этим номером, чтобы вернуться на него. Ответ — `past_found`.
    FindPast(String),
    /// Долгая работа. Ответ — `job_done`.
    Job(Job),
    /// Вернуть прошлую версию программы. Ответ — `rolled_back`.
    Rollback,
    /// Спросить, куда сохранить настройки и откуда загрузить. Ответы — `export` и `ask_import`.
    AskExport,
    AskImport,
    /// Папку — в Корзину; число файлов — для журнала. Ответ — `recycled`.
    Recycle(PathBuf, usize),
    /// Создать ярлыки. Ответ — `shortcuts_done`.
    Shortcuts,
    /// Закрыть программу; true — и запустить снова.
    Exit(bool),
}

/// Состояние системы на сейчас.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub pids: Vec<u32>,
    pub service: bool,
    pub service_strategy: Option<String>,
    /// Запущенная программа из списка «Обход вместе с программами».
    pub program: Option<String>,
}

/// Итог проверки сайтов.
#[derive(Clone, Debug, Default)]
pub struct Sites {
    pub ms: Vec<Option<u32>>,
    pub fails: String,
    /// Интернет вообще есть.
    pub net: bool,
    /// Из обычных сайтов открываются только российские: похоже на «белые списки». net тогда false — обход тут ни при чём.
    pub home: bool,
    /// VPN выдаёт подставные адреса: проверка шла через него.
    pub fake: Option<String>,
    /// Проверка шла через этот VPN: мимо него не вышло или нельзя. Адреса он не подменяет.
    pub tun: Option<String>,
    /// VPN включён, но проверка прошла мимо него.
    pub past: bool,
    /// Свои сервисы в том же порядке, что `own_services`.
    pub own: Vec<Option<u32>>,
}

/// Проверка «нет интернета — не обход ли мешает».
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NetTry {
    No,
    /// Предложение закрыли. Пока ничего не переключили и интернет не вернулся, второй раз не предлагать.
    Closed,
    Going,
    /// Ответ получен: мешает ли обход. Второй раз не предлагать, пока всё по-прежнему.
    Told(bool),
}

/// Зарубежный сайт, который никто не блокирует.
const ABROAD: &str = "http://www.msftconnecttest.com/connecttest.txt";

#[derive(Clone, Debug, PartialEq, Eq)]
enum OnFail {
    Show,
    /// Не запустилась при перезапуске — сторож попробует ещё.
    Watchdog,
    /// Стратегию выбрала программа: вернуть прежнюю.
    GoBack { back: String, prev: String },
    /// Не запустилась и прежняя.
    StillOff,
}

#[derive(Clone, Debug, PartialEq)]
enum Op {
    Start { name: String, service: bool, text: &'static str, fail: OnFail },
    Stop,
    Pick(Picking),
    Job(Job),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerAction {
    StartService,
    Pick,
    /// Показать режимы YouTube WS.
    Ws,
    Diagnostics,
    Update(Target),
    /// Нет интернета: проверить, не обход ли мешает.
    TryOff,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Banner {
    pub text: String,
    pub action: Option<BannerAction>,
    pub tone: Tone,
}

// чем меньше число, тем важнее
const SYSTEM: u8 = 1;
const NET: u8 = 2;
const SITES: u8 = 3;
const LOST: u8 = 4;
const VPN: u8 = 5;
const UPDATE: u8 = 6;

/// Что показать крупно на главной.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Headline {
    pub title: String,
    pub sub: String,
    pub tone: Tone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayState {
    Off,
    On,
    Busy,
    Bad,
}

/// Плитка с переключателем или выбором.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    Autostart,
    Watchdog,
    Ws,
    Game,
    Ipset,
    CloseToTray,
    GuiStart,
}

impl Tile {
    fn from_key(key: &str) -> Option<Tile> {
        Some(match key {
            "auto" => Tile::Autostart,
            "watch" => Tile::Watchdog,
            "ws" => Tile::Ws,
            "game" => Tile::Game,
            "ipset" => Tile::Ipset,
            "tray" => Tile::CloseToTray,
            "guistart" => Tile::GuiStart,
            _ => return None,
        })
    }
}

pub struct Control {
    /// В настройках открыто «Дополнительно».
    pub more: bool,
    pub prefs: Prefs,
    pub journal: Journal,
    pub stats: StatsFile,
    pub z: Arc<Zapret>,
    pub strategies: Vec<String>,
    pub selected: String,
    autostart: bool,
    op: Option<Op>,
    running: bool,
    service: bool,
    active: Option<String>,
    guard: RestartGuard,
    checking: bool,
    /// Меняется при каждом включении и выключении: проверка, начатая до него, уже ни о чём не говорит.
    epoch: u32,
    check_epoch: u32,
    /// К какому `epoch` относится `last`: ответ, полученный до переключения обхода, ничего не говорит о нынешнем.
    last_epoch: u32,
    check_at: Option<Dt>,
    last: Option<(Dt, Sites, [String; YOUTUBE + DISCORD])>,
    sig: SteadyValue,
    vpn: Option<String>,
    /// Последняя проверка прошла мимо включённого VPN.
    past: bool,
    just_started: bool,
    /// Обход включили, но он ещё ни разу не заработал: потом спросить про «Обход с Windows».
    offer_due: bool,
    notified: bool,
    bad_streak: u32,
    tried: Vec<String>,
    gave_up: Option<Dt>,
    own_bad: BTreeMap<String, u32>,
    /// Сколько проверок подряд нет интернета.
    no_net: u32,
    net_try: NetTry,
    /// Об этом обрыве интернета уже сказано уведомлением.
    net_told: bool,
    pause: Option<(Dt, String)>,
    program_seen: bool,
    by_program: bool,
    weekly_at: Option<Dt>,
    banners: BTreeMap<u8, Banner>,
    /// Выбранная стратегия, которой больше нет в папке zapret.
    lost: Option<String>,
    /// Идёт проверка «Обход мешает игре или программе?».
    help: Option<game::GameHelp>,
    /// Растёт с каждой записью в журнал.
    pub journal_len: u32,
    /// Растёт, когда поменяли избранное или заметку.
    pub pages_rev: u32,
    setup: Option<Setup>,
    results: Option<Results>,
    unseen_pick: bool,
    /// Ни одна стратегия не подошла: что попробовать дальше.
    steps: Option<Vec<Step>>,
    editor: Option<Editor>,
    prompt: Option<Prompt>,
    site_check: Option<SiteCheck>,
    /// Список IPSet сейчас скачивается, и когда его проверяли.
    fetching: bool,
    ipset_at: Option<Dt>,
    /// Задачи планировщика: программа с Windows и подбор по расписанию.
    gui_start: bool,
    scheduled: bool,
    task_busy: bool,
    /// Окно открыто.
    window: bool,
    /// Папка программы: сюда пишется файл переносного режима.
    pub app_dir: PathBuf,
    /// Сеть, в которой компьютер сейчас: ключ и название.
    net: Option<(String, String)>,
    upkeep: Upkeep,
    out: Vec<Effect>,
}

impl Control {
    pub fn new(prefs: Prefs, z: Arc<Zapret>, seen: &Seen) -> Control {
        let dir = prefs.data_dir();
        let strategies = z.strategies();
        let from_service = seen.service_strategy.clone().filter(|s| seen.service && strategies.contains(s));
        let mut selected = from_service.unwrap_or_else(|| prefs.get_or("Strategy", ""));
        let mut lost = None;
        if !strategies.contains(&selected) {
            let other = strategies.iter().find(|s| *s == "general").or(strategies.first()).cloned().unwrap_or_default();
            lost = Some(std::mem::replace(&mut selected, other)).filter(|s| !s.is_empty() && !strategies.is_empty());
        }
        let mut c = Control {
            more: false,
            autostart: seen.service || prefs.flag("Autostart", false),
            journal: Journal { path: dir.join("events.log") },
            stats: StatsFile::new(dir.join("stats.tsv")),
            prefs, z, strategies, selected,
            op: None, running: false, service: false, active: None, guard: RestartGuard::default(),
            checking: false, epoch: 0, check_epoch: 0, last_epoch: 0, check_at: None, last: None, sig: SteadyValue::default(), vpn: None, past: false,
            just_started: false, offer_due: false, notified: false, bad_streak: 0, tried: Vec::new(), gave_up: None, own_bad: BTreeMap::new(),
            no_net: 0, net_try: NetTry::No, net_told: false,
            pause: None, program_seen: false, by_program: false, weekly_at: None, banners: BTreeMap::new(), lost, help: None, journal_len: 0, pages_rev: 0,
            setup: None, results: None, unseen_pick: false, steps: None,
            editor: None, prompt: None, site_check: None, fetching: false, ipset_at: None,
            gui_start: false, scheduled: false, task_busy: false,
            window: false, app_dir: std::env::current_exe().ok().and_then(|p| Some(p.parent()?.into())).unwrap_or_default(),
            net: None, upkeep: Upkeep::default(), out: Vec::new(),
        };
        direct::set_on(c.checks_past_vpn());
        c.refresh(seen);
        c.guard.expected = c.running;
        c
    }

    /// Запись о запуске и первая проверка.
    pub fn launched(&mut self, version: &str) {
        let state = match (&self.active, self.running) {
            (a, true) => format!("{}{}", t(" · обход уже включён: ", " · bypass already on: "), a.as_deref().unwrap_or("?")),
            _ => t(" · обход выключен", " · bypass off").into(),
        };
        self.log(format!("{}{version}, zapret v{}{state}", t("Программа запущена, ZapretGUI v", "App started, ZapretGUI v"), self.z.version()));
        // службу могли остановить нарочно, поэтому сторож её сам не поднимает, а предлагает
        if self.service && !self.running && self.watchdog() {
            self.log(t(
                "Служба zapret установлена, но остановлена — сторож её не трогает, запуск по кнопке",
                "The zapret service is installed but stopped — the watchdog leaves it, start it with the button",
            ));
            self.banner(SYSTEM, t("Служба zapret остановлена", "The zapret service is stopped"), Some(BannerAction::StartService), Tone::Warn);
        }
        self.tell_lost(false);
        self.help_leftover();
        self.check_now();
    }

    pub fn closed(&mut self) {
        let tail = if self.running { t(" (обход продолжает работать)", " (bypass keeps running)") } else { "" };
        self.log(format!("{}{tail}", t("Программа закрыта", "App closed")));
    }

    pub fn effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.out)
    }

    pub fn log(&mut self, text: impl AsRef<str>) {
        self.journal.add(text.as_ref());
        self.journal_len += 1;
    }

    fn save(&mut self, name: &str, value: &str) {
        if name == "Strategy" {
            self.lost = None; // выбрана другая
            self.banners.remove(&LOST);
        }
        if let Err(e) = self.prefs.set(name, value) {
            self.out.push(Effect::Say(format!("{}{e}", t("Настройка не сохранилась: ", "The setting was not saved: ")), true));
        }
    }

    fn notify(&mut self, kind: Notice, title: impl Into<String>, text: impl Into<String>) {
        self.out.push(Effect::Notify(kind, title.into(), text.into()));
    }

    pub fn say(&mut self, text: impl Into<String>, error: bool) {
        self.out.push(Effect::Say(text.into(), error));
    }

    // ---------- состояние ----------

    /// Идёт включение, выключение или подбор, или подбор закончился и ждёт выбора.
    pub fn busy(&self) -> bool {
        self.op.is_some() || self.results.as_ref().is_some_and(Results::waiting)
    }
    pub fn running(&self) -> bool {
        self.running
    }
    /// Обход включён или хотя бы установлен службой.
    pub fn is_active(&self) -> bool {
        self.running || self.service
    }
    pub fn checking(&self) -> bool {
        self.checking
    }
    pub fn watchdog(&self) -> bool {
        self.prefs.flag("Watchdog", true)
    }
    /// Проверять сайты мимо VPN, если он включён.
    pub fn checks_past_vpn(&self) -> bool {
        self.prefs.flag("CheckPastVpn", true)
    }
    pub fn close_to_tray(&self) -> bool {
        self.prefs.flag("CloseToTray", true)
    }
    /// Окно впервые спряталось в трей: один раз сказать, как закрыть программу совсем.
    pub fn hidden_to_tray(&mut self) {
        if !self.prefs.flag("TrayHintShown", false) {
            self.save("TrayHintShown", "1");
            self.notify(
                Notice::Info,
                t("Zapret работает в трее", "Zapret is in the tray"),
                t("Чтобы закрыть приложение полностью, нажмите правой кнопкой на значок → Выход.", "To quit completely, right-click the icon → Quit."),
            );
        }
    }
    fn notify_on(&self) -> bool {
        self.prefs.flag("NotifyBroken", true)
    }
    fn auto_fix(&self) -> bool {
        self.prefs.flag("AutoFix", false)
    }
    pub fn paused_until(&self) -> Option<Dt> {
        self.pause.as_ref().filter(|_| !self.is_active()).map(|(until, _)| *until)
    }

    /// Программы, вместе с которыми включается обход.
    pub fn programs(&self) -> Vec<String> {
        split(&self.prefs.get_or("AutoApps", ""), '|')
    }

    pub fn favorites(&self) -> Vec<String> {
        split(&self.prefs.get_or("Favorites", ""), '|').into_iter().filter(|f| self.strategies.contains(f)).collect()
    }

    /// Стратегии для меню: сначала избранные.
    pub fn menu_order(&self) -> Vec<(String, bool)> {
        let fav = self.favorites();
        let mut all: Vec<(String, bool)> = self.strategies.iter().map(|s| (s.clone(), fav.contains(s))).collect();
        all.sort_by_key(|(_, fav)| !fav);
        all
    }

    /// Свои сервисы на главной, не больше трёх: имя и адрес.
    pub fn own_services(&self) -> Vec<(String, String)> {
        let all = self.prefs.get_or("Services", "");
        let one = |s: &str| s.split_once('|').filter(|(_, u)| u.starts_with("http") && !u.contains('|')).map(|(n, u)| (n.to_string(), u.to_string()));
        all.split(';').filter_map(one).take(3).collect()
    }

    fn refresh(&mut self, seen: &Seen) {
        let was = self.running;
        self.running = !seen.pids.is_empty();
        self.service = seen.service;
        self.active = if seen.service {
            seen.service_strategy.clone()
        } else {
            let pid = self.prefs.get_or("RunPid", "").parse::<u32>().ok();
            pid.filter(|p| seen.pids.contains(p)).and_then(|_| self.prefs.get("RunStrategy"))
        };
        if was != self.running {
            self.epoch += 1;
        }
    }

    // ---------- раз в две секунды ----------

    pub fn tick(&mut self, now: Dt, seen: &Seen, playing: impl FnOnce() -> bool) {
        if self.busy() {
            return;
        }
        let was = self.running;
        self.refresh(seen);
        if was != self.running {
            self.check_at = None; // проверку назначали для прежнего состояния
        }
        if (self.running || !self.service) && self.banners.get(&SYSTEM).is_some_and(|b| b.action == Some(BannerAction::StartService)) {
            self.banners.remove(&SYSTEM); // службу уже запустили или убрали
        }
        self.watch(now);
        self.follow_programs(seen.program.as_deref());
        self.check_pause(now);
        self.weekly(now);
        self.recheck_site(now);
        if self.busy() || self.checking {
            return;
        }
        self.weekly_ipset(now);
        self.look_for_updates(now);
        if self.check_at.is_none() && self.last.is_some() && self.fresh().is_none() {
            self.check_at = Some(now.add_secs(if self.running { 6 } else { 2 })); // обход переключился, а проверку никто не назначил
        }
        let soon = self.check_at.is_some_and(|at| now >= at);
        let minute = self.check_at.is_none() && self.last.as_ref().is_none_or(|(at, ..)| !(0.0..=60.0).contains(&now.since(*at)));
        if soon || minute && !(self.prefs.flag("GameQuiet", true) && playing()) {
            self.check_now();
        }
    }

    /// Обход должен работать, а его нет.
    fn watch(&mut self, now: Dt) {
        if self.busy() || self.running || !self.guard.expected {
            return;
        }
        let stopped = t("Обход остановился", "Bypass stopped");
        if !self.watchdog() {
            self.guard.expected = false;
            let (line, text) = if self.service {
                (
                    t("winws завершился (сторож выключен, но службу может поднять сама Windows)", "winws exited (watchdog off, but Windows may restart the service)"),
                    t("winws завершился. Службу может поднять сама Windows", "winws has exited. Windows may restart the service"),
                )
            } else {
                (t("winws завершился (сторож выключен, перезапуска нет)", "winws exited (watchdog off, no restart)"), t("winws завершился", "winws has exited"))
            };
            self.log(line);
            return self.notify(Notice::Warning, stopped, text);
        }
        match self.guard.next(now) {
            WatchStep::None => {}
            WatchStep::GiveUp => {
                self.log(t(
                    "winws снова завершился — 3 перезапуска за 5 минут не помогли, сторож остановился",
                    "winws exited again — 3 restarts in 5 minutes didn't help, watchdog gave up",
                ));
                let name = self.selected.clone();
                if self.lost_files(&name, true) {
                    return;
                }
                self.notify(
                    Notice::Error,
                    stopped,
                    t(
                        "Перезапуск не помог. Попробуйте другую стратегию или диагностику.",
                        "Restarting didn't help. Try another strategy or run diagnostics.",
                    ),
                );
            }
            WatchStep::Restart => {
                let n = self.guard.count();
                self.log(format!("{}{n}/{MAX_TRIES})", t("winws завершился — сторож перезапускает (", "winws exited — watchdog restarting (")));
                self.notify(Notice::Warning, stopped, t("Перезапускаю…", "Restarting…"));
                self.start(OnFail::Watchdog);
            }
        }
    }

    /// Программа из списка запустилась — включить обход, все закрылись — выключить, если включали сами.
    /// Важен сам запуск: если человек выключил обход во время игры, включать его снова не нужно.
    fn follow_programs(&mut self, program: Option<&str>) {
        if self.busy() || self.helping() || self.program_seen == program.is_some() {
            return;
        }
        self.program_seen = program.is_some();
        match program {
            Some(p) if !self.is_active() => {
                self.log(format!("{}{p}{}", t("Запущена ", "Started: "), t(" — включаю обход", " — turning the bypass on")));
                self.start(OnFail::Show);
                self.by_program = self.busy();
            }
            None if self.by_program && self.is_active() => {
                self.log(t("Программы из списка закрыты — выключаю обход", "Listed apps closed — turning the bypass off"));
                self.stop();
            }
            _ => {}
        }
    }

    fn check_pause(&mut self, now: Dt) {
        if self.busy() || self.pause.is_none() {
            return;
        }
        if self.is_active() {
            self.pause = None; // включили раньше
        } else if self.pause.as_ref().is_some_and(|(until, _)| now >= *until) {
            let name = self.pause.take().map(|(_, name)| name).unwrap_or_default();
            self.log(t("Пауза закончилась — обход включается", "Pause over — turning the bypass on"));
            if self.strategies.contains(&name) {
                self.selected = name;
            }
            self.start(OnFail::Show);
        }
    }

    fn weekly(&mut self, now: Dt) {
        if !self.prefs.flag("WeeklySummary", true) || self.weekly_at.is_some_and(|at| (0.0..3600.0).contains(&now.since(at))) {
            return;
        }
        self.weekly_at = Some(now);
        let to = now.date();
        let today = to.iso()[..10].to_string();
        let last = self.prefs.get("WeeklyLast").and_then(|s| Dt::parse_iso(&format!("{s} 00:00:00")));
        if last.is_some_and(|l| to.since(l) < 7.0 * 86400.0) {
            return;
        }
        self.save("WeeklyLast", &today);
        if last.is_none() {
            return; // первый раз — отсчёт начинается сегодня
        }
        let from = to.add_days(-7);
        let mut recs = StatsFile::new(self.stats.path.clone()).load(from);
        recs.retain(|r| r.t < to);
        let Some((text, outages)) = summary(&recs, from, to, now, ", ") else { return };
        self.log(format!("{}{text}", t("Сводка за неделю: ", "Weekly summary: ")));
        self.notify(if outages > 3 { Notice::Warning } else { Notice::Info }, t("Zapret за неделю", "Zapret this week"), text);
    }

    // ---------- включение и выключение ----------

    /// Большая кнопка. Остановленную службу она запускает снова.
    pub fn toggle(&mut self) {
        if self.busy() || self.help_first() {
            return;
        }
        self.by_program = false;
        if self.running { self.stop() } else { self.start(OnFail::Show) }
    }

    fn start(&mut self, fail: OnFail) {
        if self.busy() {
            return;
        }
        if self.selected.is_empty() {
            return self.say(t("Не найдено ни одной стратегии (.bat)", "No strategies (.bat) found"), true);
        }
        let text = if self.is_active() { t("Перезапуск…", "Restarting…") } else { t("Запуск…", "Starting…") };
        self.begin(Op::Start { name: self.selected.clone(), service: self.autostart, text, fail });
        self.out.push(Effect::Start(self.selected.clone(), self.autostart));
    }

    fn stop(&mut self) {
        self.begin(Op::Stop);
        self.out.push(Effect::Stop);
    }

    fn begin(&mut self, op: Op) {
        self.banners.remove(&SITES); // это было про прежнее включение
        self.net_back();
        self.guard.expected = false;
        self.offer_due = false;
        self.epoch += 1;
        self.op = Some(op);
    }

    /// Обход включился, выключился или не запустился. pid — None у службы.
    pub fn finished(&mut self, now: Dt, result: Result<Option<u32>, String>, seen: &Seen) {
        let Some(op) = self.op.take_if(|op| !matches!(op, Op::Pick(_) | Op::Job(_))) else { return };
        self.epoch += 1;
        match (op, result) {
            (Op::Start { name, service, .. }, Ok(pid)) => {
                self.save("RunPid", &pid.unwrap_or(0).to_string());
                self.save("RunStrategy", &name);
                self.guard.expected = true;
                self.pause = None;
                self.log(format!("{}{name}{}", t("Обход включён: ", "Bypass on: "), if service { t(" (служба)", " (service)") } else { "" }));
                self.just_started = true; // через несколько секунд проверить, открываются ли сайты
                self.check_at = Some(now.add_secs(6));
            }
            (Op::Stop, Ok(_)) => {
                self.log(t("Обход выключен", "Bypass off"));
                self.check_at = Some(now.add_secs(2));
            }
            (Op::Pick(_) | Op::Job(_), _) => {}
            (op, Err(e)) => {
                let (text, name, fail) = match op {
                    Op::Start { text, name, fail, .. } => (text, name, fail),
                    _ => (STOPPING.get(), String::new(), OnFail::Show),
                };
                let title = text.trim_end_matches('…').to_string();
                self.log(format!("{}{title}): {e}", t("Ошибка (", "Error (")));
                self.start_failed(now, name, fail, title, e);
            }
        }
        self.refresh(seen);
    }

    fn start_failed(&mut self, now: Dt, name: String, fail: OnFail, title: String, error: String) {
        match fail {
            OnFail::Show => {
                self.help_failed();
                if !self.lost_files(&name, !self.window) {
                    self.out.push(Effect::NotStarted(title, error));
                }
            }
            OnFail::Watchdog => self.guard.restart_failed(now),
            OnFail::GoBack { back, prev } => {
                self.log(format!(
                    "{}{name}{}{back}",
                    t("Автовосстановление: ", "Auto-recovery: "),
                    t(" не запустилась, возвращаю ", " did not start, going back to ")
                ));
                self.save("Strategy", &back);
                self.save("PrevStrategy", &prev);
                self.selected = back;
                self.start(OnFail::StillOff);
            }
            OnFail::StillOff => {
                self.tried.clear();
                if self.watchdog() {
                    self.guard.restart_failed(now);
                } else if !self.lost_files(&name, true) {
                    self.notify(
                        Notice::Error,
                        t("Обход выключен", "Bypass is off"),
                        t("Программа не смогла его запустить. Откройте её.", "The app could not start it. Open the app."),
                    );
                }
            }
        }
    }

    // ---------- стратегия ----------

    pub fn select(&mut self, name: &str) {
        self.select_with(name, OnFail::Show);
    }

    fn select_with(&mut self, name: &str, fail: OnFail) {
        if name == self.selected && self.lost.is_some() {
            self.save("Strategy", name); // замену пропавшей одобрили
        }
        if self.busy() || name == self.selected || !self.strategies.iter().any(|s| s == name) || self.help_first() {
            return;
        }
        self.log(format!("{}{} → {name}", t("Стратегия сменена: ", "Strategy changed: "), self.selected));
        let old = std::mem::replace(&mut self.selected, name.into());
        if !old.is_empty() {
            self.save("PrevStrategy", &old);
        }
        self.save("Strategy", name);
        if self.is_active() {
            self.start(fail);
        }
    }

    /// Стрелки: по избранным, если их хотя бы две, иначе по всем.
    pub fn step(&mut self, forward: bool) {
        let fav = self.favorites();
        let list: Vec<&String> = self.strategies.iter().filter(|s| fav.len() < 2 || fav.contains(s)).collect();
        let n = list.len();
        if n == 0 {
            return;
        }
        let i = match (list.iter().position(|s| **s == self.selected), forward) {
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
            (None, true) => 0,
            (None, false) => n - 1,
        };
        let name = list[i].clone();
        self.select(&name);
    }

    // ---------- пауза ----------

    pub fn pause(&mut self, now: Dt, minutes: i64) {
        if self.busy() || !self.is_active() || self.help_first() {
            return;
        }
        let until = now.add_secs(minutes * 60);
        self.pause = Some((until, self.selected.clone()));
        self.log(format!("{}{minutes}{}", t("Пауза обхода на ", "Bypass paused for "), t(" мин", " min")));
        self.stop();
        self.say(format!("{}{}", t("Пауза до ", "Paused until "), clock(until)), false);
    }

    pub fn resume(&mut self, now: Dt) {
        if let Some((until, _)) = &mut self.pause {
            *until = now;
        }
        self.check_pause(now);
    }

    // ---------- проверка сайтов ----------

    pub fn check_now(&mut self) {
        if self.checking {
            return;
        }
        self.checking = true;
        self.check_at = None;
        self.check_epoch = self.epoch;
        self.out.push(Effect::Check);
    }

    pub fn checked(&mut self, now: Dt, s: Sites) {
        self.checking = false;
        if self.check_epoch != self.epoch {
            // обход переключили посреди проверки: она не про нынешнее состояние — проверить ещё раз
            self.check_at = self.check_at.or(Some(now.add_secs(2)));
            return;
        }
        let was_ok = self.sites_ok();
        // человек сказал, что ZapretGUI у этого VPN в исключениях, — тогда проверка шла не через него
        let tun = s.net && s.tun.as_ref().is_some_and(|v| *v != self.prefs.get_or("TunAccepted", ""));
        let via = match &s.fake {
            Some(fake) => Some(format!("{}{fake}", t("подмена адресов: ", "fake addresses: "))),
            None if !tun => None,
            None if self.checks_past_vpn() => Some(t("мимо него проверить не вышло", "could not check past it").into()),
            None => Some(t("проверка мимо VPN выключена в настройках", "checking past the VPN is off in Settings").into()),
        };
        self.sync_vpn(via.as_deref(), s.past);
        let ok = |r: &[Option<u32>]| r.iter().flatten().count() as i32;
        let (yt, dc) = s.ms.split_at(YOUTUBE.min(s.ms.len()));
        let own = self.own_services();
        let extra = own.iter().zip(&s.own).map(|((name, _), ms)| {
            format!("{}={}", name.replace([',', '='], " "), ms.map_or(-1, i64::from))
        });
        let on = self.is_active();
        let rec = Rec {
            t: now,
            on,
            strategy: if on { self.active.as_ref().unwrap_or(&self.selected).clone() } else { String::new() },
            yt: ok(yt), yt_max: YOUTUBE as i32, dc: ok(dc), dc_max: DISCORD as i32,
            yt_ms: average(yt).map_or(-1, |v| v as i32), dc_ms: average(dc).map_or(-1, |v| v as i32),
            net: s.net, extra: extra.collect::<Vec<_>>().join(","), fails: s.fails.clone(), vpn: via.is_some(),
        };
        let keep = self.stats_keep();
        if let Err(e) = self.stats.add(&rec, keep) {
            self.say(format!("{}{e}", t("Статистика не записалась: ", "Statistics were not saved: ")), true);
        }
        let (net, home, vpn) = (s.net, s.home, via.is_some());
        self.net_told &= !net;
        self.last = Some((now, s, urls()));
        self.last_epoch = self.epoch;
        self.own_alerts(net && !vpn);
        if vpn {
            self.sig.reset(); // через VPN — в журнал не пишем: это не про обход
        } else {
            let sig = match (net, home) {
                (true, _) => format!("{}YouTube {}/{YOUTUBE}, Discord {}/{DISCORD}", t("Доступность: ", "Availability: "), rec.yt, rec.dc),
                (_, true) => t("Открываются только российские сайты", "Only Russian sites open").into(),
                _ => NO_NET.get().into(),
            };
            // одиночные скачки 3/3 → 2/3 → 3/3 не пишем: они вытесняли из журнала важное
            if self.sig.changed(&sig) {
                let tail = if self.running { "" } else { t(" (обход выключен)", " (bypass off)") };
                self.log(sig + tail);
            }
        }
        if self.running && was_ok && !self.sites_ok() && net && !vpn {
            if self.video_only() {
                self.video_banner();
            } else {
                let text = if self.past {
                    t("Без VPN YouTube или Discord перестал открываться", "Without the VPN, YouTube or Discord stopped working")
                } else {
                    t("YouTube или Discord перестал открываться — попробуйте другую стратегию", "YouTube or Discord stopped working — try another strategy")
                };
                self.say(text, true);
            }
        }
        self.judge(now, net, vpn);
    }

    /// Уведомления и автовосстановление после проверки.
    fn judge(&mut self, now: Dt, net: bool, vpn: bool) {
        let just_started = std::mem::take(&mut self.just_started);
        self.offer_due |= just_started; // сайты могут открыться и не с первой проверки
        if vpn || !self.running || self.busy() {
            self.bad_streak = 0;
            if vpn {
                self.banners.remove(&SITES);
            }
            if vpn || !self.running {
                self.net_back();
            }
            return;
        }
        if net {
            self.net_back();
        }
        if self.sites_ok() {
            if self.notified && self.notify_on() {
                self.notify(
                    Notice::Info,
                    t("Обход снова работает", "Bypass works again"),
                    t("YouTube и Discord открываются", "YouTube and Discord open"),
                );
            }
            if !self.tried.is_empty() {
                self.log(format!("{}{}", t("Автовосстановление: заработало на стратегии ", "Auto-recovery: works with "), self.selected));
            }
            self.notified = false;
            self.bad_streak = 0;
            self.tried.clear();
            self.banners.remove(&SITES);
            if !self.window {
                self.steps = None; // заработало само, советы больше не нужны
            }
            if std::mem::take(&mut self.offer_due) {
                self.offer_autostart();
            }
            return;
        }
        if !net {
            self.bad_streak = 0; // нет интернета — стратегия не виновата
            return self.no_internet(just_started);
        }
        // включён VPN, а проверено мимо него: у человека всё может открываться
        let without = if self.past { t("Без VPN: ", "Without the VPN: ") } else { "" };
        let bad = without.to_string() + &self.broken().join(t(" и ", " and "));
        let video = self.video_only();
        let ws = self.ws_advice().filter(|_| video);
        if just_started && video {
            self.video_banner();
        } else if just_started {
            self.banner(
                SITES,
                format!("{bad}{}", t(" не открывается после включения. Попробуйте другую стратегию", " doesn't open after turning on. Try another strategy")),
                Some(BannerAction::Pick),
                Tone::Warn,
            );
        }
        self.bad_streak += 1;
        // две проверки подряд — не случайность
        if !self.notified && self.notify_on() && self.bad_streak >= 2 {
            self.notified = true;
            let what = match ws {
                _ if self.past && self.auto_fix() => t(
                    "Сайты сейчас идут через VPN, поэтому стратегия не меняется. Программа займётся ею, когда VPN выключится",
                    "Sites go through the VPN now, so the strategy stays. The app will deal with it once the VPN is off",
                ).into(),
                _ if self.past => t(
                    "Сейчас сайты идут через VPN. Если собираетесь его выключить, выберите другую стратегию",
                    "Sites go through the VPN now. If you are going to turn it off, choose another strategy",
                ).into(),
                _ if self.auto_fix() => t("Пробую другие стратегии…", "Trying other strategies…").into(),
                Some(ws) => format!("{}{ws}", t("Сайт открывается. Откройте программу и ", "The site opens. Open the app and ")),
                None => t("Откройте программу и выберите другую стратегию", "Open the app and choose another strategy").into(),
            };
            let title = if video { format!("{without}{}", VIDEO_DOWN.get()) } else { format!("{bad}{}", t(" не открывается", " doesn't open")) };
            self.notify(Notice::Warning, title, what);
        }
        self.try_auto_fix(now);
    }

    /// Сайт YouTube открывается, а видео нет: что сделать и кнопка для этого.
    fn video_banner(&mut self) {
        let ws = self.ws_advice();
        let what = ws.unwrap_or(t("попробуйте другую стратегию", "try another strategy"));
        let text = format!("{}{what}", t("Сайт YouTube открывается, а видео не грузится: ", "YouTube opens, but videos don't load: "));
        let action = match ws {
            None => Some(BannerAction::Pick),
            Some(_) if self.ws_on_home() => None, // плитка с режимами тут же, в настройках её нет
            Some(_) => Some(BannerAction::Ws),
        };
        self.banner(SITES, text, action, Tone::Warn);
    }

    /// Интернета нет, а обход включён: предложить узнать, не он ли мешает. Один сбой — ещё не повод.
    fn no_internet(&mut self, just_started: bool) {
        self.no_net += 1;
        if self.net_try != NetTry::No || !self.known_bypass() || self.helping() || !just_started && self.no_net < 2 {
            return;
        }
        let home = self.only_home();
        let text = if home {
            t(
                "Открываются только российские сайты. Программа может на несколько секунд выключить обход и проверить, не он ли мешает",
                "Only Russian sites open. The app can turn the bypass off for a few seconds and check whether it is to blame",
            )
        } else {
            t(
                "Нет интернета. Программа может на несколько секунд выключить обход и проверить, не он ли мешает",
                "No internet. The app can turn the bypass off for a few seconds and check whether it is to blame",
            )
        };
        self.banner(NET, text, Some(BannerAction::TryOff), Tone::Warn);
        // сразу после включения компьютера сеть появляется не за одну проверку. С VPN у человека всё может открываться
        if self.no_net >= 3 && !self.net_told && !self.window && !self.past && self.notify_on() {
            self.net_told = true;
            let title = if home {
                t("Открываются только российские сайты", "Only Russian sites open")
            } else {
                t("Обход включён, а интернета нет", "The bypass is on, but there is no internet")
            };
            self.notify(Notice::Warning, title, t("Откройте программу: она проверит, не обход ли мешает", "Open the app: it can check whether the bypass is to blame"));
        }
    }

    /// Последняя проверка: из обычных сайтов открылись только российские.
    fn only_home(&self) -> bool {
        self.last.as_ref().is_some_and(|(_, s, _)| s.home)
    }

    /// Интернет появился или обход переключили: прежний ответ больше не про них.
    fn net_back(&mut self) {
        self.banners.remove(&NET);
        (self.no_net, self.net_try) = (0, NetTry::No);
    }

    /// Обход включён, и известно, что именно включать обратно.
    fn known_bypass(&self) -> bool {
        self.running && self.vpn.is_none() && self.active.as_ref().is_some_and(|a| self.strategies.contains(a))
    }

    /// Ненадолго выключить обход и посмотреть, появится ли интернет. Ответ — `net_tried`.
    fn try_net_off(&mut self) {
        if self.busy() || self.help_first() || !self.known_bypass() {
            return;
        }
        let home = self.only_home();
        self.log(if home {
            t("Открываются только российские сайты: обход ненадолго выключается для проверки", "Only Russian sites open: the bypass turns off briefly for a check")
        } else {
            t("Нет интернета: обход ненадолго выключается для проверки", "No internet: the bypass turns off briefly for a check")
        });
        self.begin_off(home.then(|| ABROAD.into()));
        self.net_try = NetTry::Going;
    }

    /// Выключить обход, проверить и включить то же самое обратно.
    fn begin_off(&mut self, url: Option<String>) {
        let Some(name) = self.active.clone() else { return };
        let service = self.service;
        // для программы это перезапуск: не включился обратно — дальше пробует сторож
        self.begin(Op::Start { name: name.clone(), service, text: t("Проверка без обхода…", "Checking without the bypass…"), fail: OnFail::StillOff });
        self.out.push(Effect::ProbeOff { url, strategy: name, service });
    }

    fn net_tried(&mut self, p: &OffProbe, error: Option<String>) {
        let home = self.only_home();
        if let Some(e) = error {
            // сравнить не с чем: пусть программа предложит проверить ещё раз
            self.net_try = NetTry::No;
            if self.running {
                return self.say(format!("{}{e}", t("Проверить без обхода не вышло: ", "Could not check without the bypass: ")), true);
            }
            let text = if p.ms.is_some() {
                t(
                    "Без обхода сайты открываются, но обратно он не включился, поэтому неясно, он ли мешал",
                    "Sites open without the bypass, but it did not turn back on, so it is unclear whether it was to blame",
                )
            } else {
                t("Без обхода сайты тоже не открываются, но обратно он не включился", "Sites don't open without the bypass either, but it did not turn back on")
            };
            self.log(text);
            return self.say(text, true);
        }
        self.net_try = NetTry::Told(p.ms.is_some());
        let any = self.z.ipset_mode() == Ipset::Any;
        let (text, action) = match (p.ms, p.again) {
            (Some(_), Some(_)) => {
                self.net_back();
                let text = if home {
                    t("Зарубежные сайты снова открываются и с обходом: это был случайный сбой", "Foreign sites open again, with the bypass too: it was a one-off")
                } else {
                    t("Интернет снова есть и с обходом: это был случайный сбой", "The internet is back, with the bypass too: it was a one-off")
                };
                self.log(text);
                return self.say(text, false);
            }
            (Some(_), None) if any => (
                t("Похоже, интернету мешает обход: без него сайты открываются. Начните с IPSet: сейчас там «Все IP», выберите «Выкл»", "The bypass seems to block the internet: sites open without it. Start with IPSet: it is set to “Any IP”, switch it off"),
                None,
            ),
            (Some(_), None) => (
                t("Похоже, интернету мешает обход: без него сайты открываются. Нужна другая стратегия", "The bypass seems to block the internet: sites open without it. You need another strategy"),
                Some(BannerAction::Pick),
            ),
            (None, _) if home => (
                t("Без обхода зарубежные сайты тоже не открываются. Похоже, провайдер оставил только российские («белые списки»): обход тут не поможет. Попробуйте другой интернет или подождите", "Foreign sites don't open without the bypass either. It looks like your provider allows only Russian ones (“whitelists”): the bypass can't help. Try another connection or wait"),
                None,
            ),
            (None, _) => (
                t("Без обхода интернета тоже нет, значит, дело не в нём. Проверьте подключение или перезагрузите роутер", "There is no internet without the bypass either, so it is not to blame. Check the connection or restart the router"),
                None,
            ),
        };
        self.log(text);
        self.banner(NET, text, action, Tone::Warn);
    }

    /// Первая попытка — после пяти неудачных проверок, каждая следующая — после двух.
    fn try_auto_fix(&mut self, now: Dt) {
        let resting = self.gave_up.is_some_and(|at| (0.0..3600.0).contains(&now.since(at)));
        // включён VPN: сайты у человека идут через него, и перебирать стратегии сейчас незачем
        if !self.auto_fix() || self.past || self.helping() || self.service && !self.autostart || resting || self.bad_streak < if self.tried.is_empty() { 5 } else { 2 } {
            return;
        }
        if self.tried.is_empty() {
            self.tried.push(self.selected.clone());
        }
        self.bad_streak = 0;
        // сначала лучшие по подборам и статистике, потом избранные, потом остальные
        let mut order = self.quick_list(now);
        order.extend(self.menu_order().into_iter().map(|(s, _)| s));
        let next = order.into_iter().find(|s| !self.tried.contains(s));
        if let Some(next) = next {
            self.tried.push(next.clone());
            self.log(format!("{}{next}", t("Автовосстановление: пробую ", "Auto-recovery: trying ")));
            return self.switch_auto(&next);
        }
        self.gave_up = Some(now);
        self.log(t(
            "Автовосстановление: ни одна стратегия не помогла, следующая попытка через час",
            "Auto-recovery: no strategy helped, next try in an hour",
        ));
        self.notify(
            Notice::Error,
            t("Автовосстановление не помогло", "Auto-recovery didn't help"),
            t("Ни одна стратегия не заработала. Откройте программу — она подскажет, что делать.", "No strategy worked. Open the app — it will suggest what to do."),
        );
        if self.nothing_open() {
            self.nothing_helped(self.strategies.len(), false);
        }
        let back = self.tried[0].clone();
        self.tried.clear();
        self.switch_auto(&back);
    }

    /// Сменить стратегию без человека: если новая не запустилась — вернуть прежнюю, чтобы не остаться без обхода.
    fn switch_auto(&mut self, name: &str) {
        let fail = OnFail::GoBack { back: self.selected.clone(), prev: self.prefs.get_or("PrevStrategy", "") };
        self.select_with(name, fail);
    }

    /// Свой сервис не открывается две проверки подряд — уведомить; снова открылся — тоже.
    fn own_alerts(&mut self, honest: bool) {
        if !self.running || !honest || !self.notify_on() {
            return self.own_bad.clear();
        }
        let ms = self.last.as_ref().map(|(_, s, _)| s.own.clone()).unwrap_or_default();
        for ((name, url), ms) in self.own_services().into_iter().zip(ms) {
            let n = self.own_bad.entry(url.clone()).or_default();
            let before = std::mem::replace(n, if ms.is_some() { 0 } else { *n + 1 });
            if ms.is_some() && before >= 2 {
                self.notify(Notice::Info, name + t(" снова открывается", " opens again"), url);
            } else if ms.is_none() && before == 1 {
                self.log(format!("{}{name} ({url})", t("Свой сервис не открывается: ", "Own service doesn't open: ")));
                self.notify(
                    Notice::Warning,
                    name + if self.past { t(" без VPN не открывается", " doesn't open without the VPN") } else { t(" не открывается", " doesn't open") },
                    t("Попробуйте другую стратегию или добавьте сайт в «Мои домены»", "Try another strategy or add the site to My domains"),
                );
            }
        }
    }

    /// Строка о VPN появляется, когда он включился, и убирается, когда выключился. В журнал — только при смене.
    /// via — почему проверка шла через него.
    fn sync_vpn(&mut self, via: Option<&str>, past: bool) {
        let known = self.prefs.flag("VpnFake", false);
        let was = std::mem::replace(&mut self.past, past);
        if past && (!was || known) {
            self.log(t("Включён VPN: сайты проверяются мимо него", "A VPN is on: the sites are checked past it"));
        }
        match via {
            None => {
                self.vpn = None;
                self.banners.remove(&VPN);
                if known {
                    self.save("VpnFake", "0");
                    if !past {
                        self.log(t(
                            "Проверки снова идут напрямую, а не через VPN",
                            "Checks go directly again, not through a VPN",
                        ));
                    }
                }
            }
            Some(_) if self.vpn.is_some() => {}
            Some(via) => {
                self.vpn = Some(via.into());
                if !known {
                    self.save("VpnFake", "1");
                    self.log(format!("{}{via})", t("Проверки идут через VPN (", "Checks go through a VPN (")));
                }
                self.banner(
                    VPN,
                    t("Проверки идут через VPN — плашки могут быть неточными", "Checks go through a VPN — the cards may be inaccurate"),
                    Some(BannerAction::Diagnostics),
                    Tone::Warn,
                );
            }
        }
    }

    /// Диагностика при запуске нашла проблему.
    pub fn problem(&mut self, title: &str, detail: &str) {
        let tail = if detail.is_empty() { String::new() } else { format!(" — {detail}") };
        self.log(format!("{}{title}{tail}", t("Диагностика при запуске: ", "Startup diagnostics: ")));
        self.banner(SYSTEM, format!("{}{title}", t("Найдена проблема: ", "Problem found: ")), Some(BannerAction::Diagnostics), Tone::Danger);
    }

    // ---------- строка-предупреждение ----------

    fn banner(&mut self, priority: u8, text: impl Into<String>, action: Option<BannerAction>, tone: Tone) {
        self.banners.insert(priority, Banner { text: text.into(), action, tone });
    }

    /// Самое важное предупреждение и сколько ещё ждёт.
    pub fn top_banner(&self) -> Option<(&Banner, usize)> {
        self.banners.values().next().map(|b| (b, self.banners.len() - 1))
    }

    pub fn close_banner(&mut self) {
        match self.banners.pop_first() {
            Some((LOST, _)) => {
                let name = self.lost.clone().unwrap_or_default();
                self.save("LostStrategy", &name); // больше не напоминать
            }
            Some((NET, _)) if self.net_try == NetTry::No => self.net_try = NetTry::Closed,
            _ => {}
        }
    }

    /// Стратегии нет: сказать, какой и что выбрано вместо неё.
    fn tell_lost(&mut self, notify: bool) {
        let Some(name) = self.lost.clone().filter(|n| self.prefs.get_or("LostStrategy", "") != *n) else { return };
        let text = tf!("Стратегии «{name}» больше нет в папке zapret, сейчас выбрана «{}»", "The strategy “{name}” is no longer in the zapret folder, “{}” is selected now", self.selected);
        self.log(&text);
        if notify {
            self.notify(Notice::Warning, t("Стратегия пропала", "The strategy is gone"), text.clone());
        }
        self.banner(LOST, text, Some(BannerAction::Pick), Tone::Warn);
    }

    pub fn banner_action(&mut self, now: Dt) {
        let Some(action) = self.top_banner().and_then(|(b, _)| b.action) else { return };
        if self.busy() && !matches!(action, BannerAction::Diagnostics | BannerAction::Ws) {
            return;
        }
        self.banners.pop_first();
        match action {
            BannerAction::StartService => self.start(OnFail::Show),
            BannerAction::Pick => self.open_setup(now),
            BannerAction::Ws => self.out.push(Effect::ShowBypassSettings),
            BannerAction::Diagnostics => self.out.push(Effect::ShowDiagnostics),
            BannerAction::Update(target) => self.find_release(target, false),
            BannerAction::TryOff => self.try_net_off(),
        }
    }

    // ---------- что показать ----------

    /// Последняя проверка, если с тех пор обход не переключали.
    fn fresh(&self) -> Option<&Sites> {
        self.last.as_ref().filter(|_| self.last_epoch == self.epoch).map(|(_, s, _)| s)
    }

    /// Обход переключили, проверка вот-вот начнётся.
    pub fn check_soon(&self) -> bool {
        self.check_at.is_some() && self.fresh().is_none()
    }

    fn sites_ok(&self) -> bool {
        self.fresh().is_some_and(|s| !s.ms.is_empty() && s.ms.iter().all(Option::is_some))
    }

    /// Не отвечает только сервер видео: сайт YouTube и Discord открываются.
    fn video_only(&self) -> bool {
        self.fresh().is_some_and(|s| s.ms.len() > VIDEO && s.ms.iter().enumerate().all(|(i, ms)| ms.is_some() == (i != VIDEO)))
    }

    /// Что сделать с YouTube WS, чтобы пошло видео. None — на эту стратегию он не действует.
    fn ws_advice(&self) -> Option<&'static str> {
        self.z.takes_ws(self.active.as_ref().unwrap_or(&self.selected)).then(|| {
            if self.z.ws_mode() == "disabled" {
                t("включите YouTube WS", "turn YouTube WS on")
            } else {
                t("попробуйте другой режим YouTube WS", "try another YouTube WS mode")
            }
        })
    }

    /// Режимы YouTube WS выбирают плиткой на главной, а не в настройках.
    fn ws_on_home(&self) -> bool {
        self.tiles().contains(&Tile::Ws)
    }

    fn broken(&self) -> Vec<&'static str> {
        [(Service::YouTube, "YouTube"), (Service::Discord, "Discord")]
            .into_iter()
            .filter(|(s, _)| self.site(*s).is_some_and(|r| r.iter().any(Option::is_none)))
            .map(|(_, n)| n)
            .collect()
    }

    fn site(&self, s: Service) -> Option<&[Option<u32>]> {
        let (yt, dc) = self.fresh()?.ms.split_at_checked(YOUTUBE)?;
        Some(if s == Service::YouTube { yt } else { dc })
    }

    /// Доля открывшихся адресов и подпись «3/3 · 124 мс».
    pub fn site_card(&self, s: Service) -> Option<(f32, String)> {
        let r = self.site(s)?;
        let ok = r.iter().flatten().count();
        let tail = match average(r) {
            Some(ms) => format!(" · {ms}{}", t(" мс", " ms")),
            None => t(" · не открывается", " · unreachable").into(),
        };
        Some((ok as f32 / r.len() as f32, format!("{ok}/{}{tail}", r.len())))
    }

    /// Свои сервисы: имя, открывается ли, подпись.
    pub fn own_cards(&self) -> Vec<(String, Option<bool>, String)> {
        let ms = self.fresh().map(|s| s.own.as_slice()).unwrap_or_default();
        let card = |(i, (name, _)): (usize, (String, String))| match ms.get(i) {
            None => (name, None, String::new()),
            Some(Some(ms)) => (name, Some(true), format!("{ms}{}", t(" мс", " ms"))),
            Some(None) => (name, Some(false), t("не открывается", "unreachable").into()),
        };
        self.own_services().into_iter().enumerate().map(card).collect()
    }

    /// Какие адреса открылись и когда была проверка.
    pub fn site_details(&self) -> Vec<(String, Option<u32>)> {
        let Some((_, s, urls)) = &self.last else { return Vec::new() };
        let name = |u: &str| {
            let host = host_of(u);
            if host.contains("---sn-") { format!("{}{host}", t("сервер видео ", "video server ")) } else { host.into() }
        };
        urls.iter().map(|u| name(u)).zip(s.ms.iter().copied()).collect()
    }

    pub fn checked_at(&self) -> Option<Dt> {
        self.last.as_ref().map(|(at, ..)| *at)
    }

    pub fn headline(&self) -> Headline {
        let h = |title: &str, sub: &str, tone| Headline { title: title.into(), sub: sub.into(), tone };
        if let Some(op) = &self.op {
            let text = match op {
                Op::Start { text, .. } => text,
                Op::Stop => STOPPING.get(),
                Op::Pick(p) => return Self::pick_headline(p),
                Op::Job(j) => self.job_headline(j),
            };
            return h(text, &self.selected, Tone::Muted);
        }
        if self.busy() {
            return h(t("Подбор закончен", "Strategy test finished"), t("выберите стратегию", "choose a strategy"), Tone::Accent);
        }
        if !self.running {
            if self.service {
                return h(
                    t("Служба остановлена", "Service stopped"),
                    t("нажмите кнопку, чтобы перезапустить", "click the button to restart"),
                    Tone::Warn,
                );
            }
            if let Some(until) = self.paused_until() {
                return h(
                    &format!("{}{}", t("Пауза до ", "Paused until "), clock(until)),
                    t("обход включится сам; кнопка — включить сейчас", "the bypass turns on by itself; the button turns it on now"),
                    Tone::Warn,
                );
            }
            return h(t("Обход выключен", "Bypass is off"), t("нажмите кнопку, чтобы включить", "click the button to turn it on"), Tone::Plain);
        }
        let on = t("Обход включён", "Bypass is on");
        let tail = if self.service { t(" · служба", " · service") } else { "" };
        let past = if self.past { t(" · проверено мимо VPN", " · checked past the VPN") } else { "" };
        let Some(sites) = self.fresh() else {
            return h(on, t("проверяю YouTube и Discord…", "checking YouTube and Discord…"), Tone::Accent);
        };
        if !sites.net {
            let sub = match self.net_try {
                NetTry::Told(true) if self.simple() => t("похоже, мешает обход — выключите его", "the bypass seems to be to blame — turn it off"),
                NetTry::Told(true) if self.z.ipset_mode() == Ipset::Any => t("похоже, мешает обход — выключите IPSet", "the bypass seems to be to blame — turn IPSet off"),
                NetTry::Told(true) => t("похоже, мешает обход — выберите другую стратегию", "the bypass seems to be to blame — choose another strategy"),
                NetTry::Told(false) if sites.home => t("похоже на «белые списки» провайдера — обход тут не поможет", "looks like your provider's “whitelists” — the bypass can't help"),
                _ if sites.home => t("зарубежные не открываются — похоже на «белые списки» провайдера", "foreign ones don't — looks like your provider's “whitelists”"),
                NetTry::Told(false) => t("обход ни при чём — проверьте подключение или роутер", "not because of the bypass — check the connection or the router"),
                _ => t("не открывается ни один сайт — проверьте подключение", "no site opens — check your connection"),
            };
            return h(if sites.home { ONLY_HOME.get() } else { NO_NET.get() }, &format!("{sub}{past}"), Tone::Warn);
        }
        if self.vpn.is_some() {
            return h(
                on,
                t("проверки идут через VPN и не показывают, работает ли обход", "checks go through a VPN and don't show whether the bypass works"),
                Tone::Accent,
            );
        }
        if self.sites_ok() {
            let sub = format!("{}{tail}{past}", t("YouTube и Discord открываются", "YouTube and Discord open"));
            return h(t("Обход работает", "Bypass works"), &sub, Tone::Good);
        }
        let video = self.video_only();
        if let Some(ws) = self.ws_advice().filter(|_| video && !self.simple()) {
            // коротко: в мини-панели помещаются две строки
            let sub = format!("{ws}{}{past}", t(" или смените стратегию", " or switch the strategy"));
            return h(VIDEO_DOWN.get(), &sub, Tone::Warn);
        }
        let bad = self.broken();
        // неисправные не открываются совсем
        let dead = [Service::YouTube, Service::Discord].into_iter().filter_map(|s| self.site(s)).all(|r| {
            let ok = r.iter().flatten().count();
            ok == 0 || ok == r.len()
        });
        let what = match (dead, bad.len()) {
            (true, 2) => t(" не открываются", " don't open"),
            (true, _) => t(" не открывается", " doesn't open"),
            (false, 2) => t(" работают с перебоями", " are unstable"),
            (false, _) => t(" работает с перебоями", " is unstable"),
        };
        let advice = if self.simple() {
            t(
                "выключите и снова включите обход; если не помогло — попросите помочь с настройкой",
                "turn the bypass off and on again; if that doesn't help, ask for help with the setup",
            )
        } else {
            t("смените стратегию стрелками или нажмите «Подобрать»", "switch the strategy with the arrows or press “Find”")
        };
        let title = if video { VIDEO_DOWN.get().into() } else { bad.join(t(" и ", " and ")) + what };
        h(&title, &format!("{advice}{past}"), Tone::Warn)
    }

    pub fn tray_state(&self) -> TrayState {
        match (self.busy(), self.running) {
            (true, _) => TrayState::Busy,
            (_, false) => TrayState::Off,
            _ if self.trouble() => TrayState::Bad,
            _ => TrayState::On,
        }
    }

    fn trouble(&self) -> bool {
        self.running && self.vpn.is_none() && self.fresh().is_some_and(|s| s.net) && !self.sites_ok()
    }

    /// Подсказка значка: состояние, стратегия и сайты. «Работает» — только если это показала проверка.
    pub fn tray_tip(&self) -> String {
        if !self.running {
            return t("Zapret — выключено", "Zapret — off").into();
        }
        let (state, known) = match self.fresh() {
            None => (t("включён, проверяю сайты", "on, checking the sites"), false),
            Some(s) if s.home => (t("только российские сайты", "only Russian sites"), false),
            Some(s) if !s.net => (t("нет интернета", "no internet"), false),
            Some(_) if self.vpn.is_some() => (t("включён, проверки идут через VPN", "on, checks go through a VPN"), false),
            Some(_) if self.trouble() => (t("сбой", "problem"), true),
            Some(_) => (t("работает", "working"), true),
        };
        let mut s = format!("Zapret — {state}\n{}", self.active.as_ref().unwrap_or(&self.selected));
        if known && let (Some(yt), Some(dc)) = (self.site(Service::YouTube), self.site(Service::Discord)) {
            let ok = |r: &[Option<u32>]| r.iter().flatten().count();
            s += &format!("\nYouTube {}/{} · Discord {}/{}", ok(yt), yt.len(), ok(dc), dc.len());
        }
        s
    }

    /// Итог за сегодня: «YouTube 98%  ·  Discord 100%  ·  без сбоев».
    pub fn today(&mut self, now: Dt) -> (Vec<Rec>, Option<String>) {
        let from = now.date();
        let recs = self.stats.load(from);
        let text = summary(&recs, from, from.add_days(1), now, "  ·  ").map(|(s, _)| s);
        (recs, text)
    }

    // ---------- плитки ----------

    pub fn tiles(&self) -> Vec<Tile> {
        let mut all: Vec<Tile> = Vec::new();
        if self.simple() {
            return all; // плиток нет — всё в настройках
        }
        for tile in self.prefs.get_or("Tiles", DEFAULT_TILES).split(',').filter_map(|k| Tile::from_key(k.trim())) {
            if !all.contains(&tile) && (tile != Tile::Ws || self.z.has_ws()) {
                all.push(tile);
            }
        }
        all
    }

    pub fn tile_on(&self, tile: Tile) -> bool {
        match tile {
            Tile::Autostart => self.autostart,
            Tile::Watchdog => self.watchdog(),
            Tile::CloseToTray => self.close_to_tray(),
            Tile::GuiStart => self.gui_start(),
            Tile::Ws | Tile::Game | Tile::Ipset => false,
        }
    }

    /// Варианты плитки и какой выбран; у переключателей их нет.
    pub fn choices(&self, tile: Tile) -> Vec<(String, bool)> {
        match tile {
            Tile::Game => GameMode::ALL.iter().map(|m| (game_label(*m).into(), self.z.game().mode == *m)).collect(),
            Tile::Ipset => IPSETS.iter().map(|m| (ipset_label(*m).into(), self.z.ipset_mode() == *m)).collect(),
            Tile::Ws => {
                let cur = self.z.ws_mode();
                self.z.ws_modes().into_iter().map(|m| (ws_label(&m.name), m.name == cur)).collect()
            }
            _ => Vec::new(),
        }
    }

    pub fn flip(&mut self, tile: Tile) {
        match tile {
            Tile::Autostart => {
                if self.busy() {
                    return;
                }
                self.autostart = !self.autostart;
                let on = self.autostart;
                self.save("Autostart", if on { "1" } else { "0" });
                self.log(if on {
                    t("Автозапуск обхода с Windows включён", "Start with Windows on")
                } else {
                    t("Автозапуск обхода с Windows выключен", "Start with Windows off")
                });
                if self.is_active() {
                    self.start(OnFail::Show);
                } else if on {
                    self.say(t("Включите обход — он будет запускаться вместе с Windows", "Turn the bypass on — it will start with Windows"), false);
                } else {
                    self.say(t("Автозапуск выключен", "Autostart disabled"), false);
                }
            }
            Tile::Watchdog => {
                let on = !self.watchdog();
                self.save("Watchdog", if on { "1" } else { "0" });
                self.log(if on { t("Сторож включён", "Watchdog on") } else { t("Сторож выключен", "Watchdog off") });
            }
            Tile::CloseToTray => {
                let on = !self.close_to_tray();
                self.save("CloseToTray", if on { "1" } else { "0" });
            }
            Tile::GuiStart => self.set_task(Task::Logon, !self.gui_start),
            Tile::Ws | Tile::Game | Tile::Ipset => {}
        }
    }

    /// Выбран вариант с этим номером из `choices`.
    pub fn choose(&mut self, tile: Tile, i: usize) {
        if self.busy() || self.choices(tile).get(i).is_none_or(|(_, on)| *on) {
            return;
        }
        let done = match tile {
            Tile::Game => {
                let mut g = self.z.game();
                g.mode = GameMode::ALL[i];
                let r = self.z.set_game(&g).map_err(|e| e.to_string());
                r.map(|()| format!("{}{}", t("Игровой фильтр: ", "Game filter: "), game_label(g.mode)))
            }
            Tile::Ipset => self.z.set_ipset(IPSETS[i]).map(|()| format!("IPSet: {}", ipset_label(IPSETS[i]))),
            Tile::Ws => {
                let name = self.z.ws_modes()[i].name.clone();
                self.z.set_ws_mode(&name).map(|()| format!("YouTube WS: {}", ws_label(&name))).map_err(|e| e.to_string())
            }
            _ => return,
        };
        match done {
            Ok(text) => {
                self.log(text);
                if self.is_active() {
                    self.start(OnFail::Show);
                }
            }
            Err(e) => self.say(e, true),
        }
    }
}

const DEFAULT_TILES: &str = "auto,watch,game,ipset";

const IPSETS: [Ipset; 3] = [Ipset::Loaded, Ipset::None, Ipset::Any];

#[derive(Clone, Copy, Debug)]
pub struct Text(pub &'static str, pub &'static str);
impl Text {
    pub fn get(&self) -> &'static str {
        t(self.0, self.1)
    }
}
const STOPPING: Text = Text("Остановка…", "Stopping…");
const NO_NET: Text = Text("Нет интернета", "No internet");
const ONLY_HOME: Text = Text("Только российские сайты", "Only Russian sites");
const VIDEO_DOWN: Text = Text("Видео YouTube не грузится", "YouTube videos don't load");

fn game_label(m: GameMode) -> &'static str {
    match m {
        GameMode::Disabled => t("Выкл", "Off"),
        GameMode::All => "TCP + UDP",
        GameMode::Tcp => "TCP",
        GameMode::Udp => "UDP",
    }
}

fn ipset_label(m: Ipset) -> &'static str {
    match m {
        Ipset::Loaded => t("По списку", "List"),
        Ipset::None => t("Выкл", "Off"),
        Ipset::Any => t("Все IP", "Any IP"),
    }
}

fn ws_label(name: &str) -> String {
    match name {
        "disabled" => t("Выкл", "Off").into(),
        WS_DEFAULT => format!("{WS_DEFAULT}{}", t(" — обычный", " — default")),
        _ => name.into(),
    }
}

fn split(s: &str, by: char) -> Vec<String> {
    s.split(by).filter(|p| !p.is_empty()).map(str::to_string).collect()
}

fn clock(at: Dt) -> String {
    format!("{:02}:{:02}", at.hour(), at.minute())
}

fn average(r: &[Option<u32>]) -> Option<u32> {
    let ok: Vec<u32> = r.iter().flatten().copied().collect();
    (!ok.is_empty()).then(|| ok.iter().sum::<u32>() / ok.len() as u32)
}

/// Сколько работали YouTube и Discord и сколько было сбоев; None — судить не по чему.
fn summary(recs: &[Rec], from: Dt, to: Dt, now: Dt, sep: &str) -> Option<(String, usize)> {
    let v = View { recs, from, to, now };
    let (yt, dc) = (v.up_pct(Service::YouTube), v.up_pct(Service::Discord));
    if yt.is_none() && dc.is_none() {
        return None;
    }
    // 99,6 % — это ещё не 100: сбой был
    let pct = |p: Option<f64>| p.map_or("—".into(), |p| format!("{}%", if p > 99.0 && p < 100.0 { 99.0 } else { p.round() }));
    let n = v.outages(Service::YouTube).len() + v.outages(Service::Discord).len();
    let out = if n == 0 { t("без сбоев", "no outages").into() } else { format!("{}{n}", t("сбоев: ", "outages: ")) };
    Some((format!("YouTube {}{sep}Discord {}{sep}{out}", pct(yt), pct(dc)), n))
}
