//! Связывает поведение (`Control`) с Windows: фоновые потоки, значок в трее и страницу окна.
//! Всё решается в главном потоке; потоки только приносят ответы.
#[cfg(not(feature = "demo"))]
use super::bypass;
#[cfg(feature = "demo")]
use super::demo as bypass;
use super::{dialog_page, about_page, diag_page, home_page, journal_page, lists_page, look, pick_page, scheme, search, settings_page, stats_page, tray};
use super::tray::{CMD_EXIT, CMD_OPEN, Handler, Item, Tray, Waker};
use crate::{Config, Flyout, Home, L, MainWindow, Theme};
use slint::ComponentHandle;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;
use zcore::control::{Control, Effect, JobDone, Notice, OffProbe, PickCheck, Picked, Seen, Sites, conclude};
use zcore::diag::Item as Found;
use zcore::dt::Dt;
use zcore::flow_test::Event;
use zcore::prefs::Prefs;
use zcore::task::Task;
use zcore::theme::Colors;
use zcore::zapret::Zapret;
use zcore::lang::{self, t};
use zcore::{backup, net_id, sys, tf, update};

const CMD_TOGGLE: usize = 3;
const CMD_RESUME: usize = 4;
const CMD_STOP_PICK: usize = 5;
/// Дальше — минуты паузы и номера стратегий.
const CMD_PAUSE: usize = 1000;
const CMD_STRATEGY: usize = 10_000;

enum Answer {
    Done(Result<Option<u32>, String>, Seen),
    ProbedOff(OffProbe, Result<Option<u32>, String>, Seen),
    Sites(Sites),
    VideoServer(String),
    Problem(String, String),
    PickCheck(PickCheck),
    PickEvent(Event),
    Picked(Picked, Seen),
    Job(JobDone, Seen),
    /// Работа страницы закончилась — вот что с этим сделать.
    Then(Box<dyn FnOnce(&mut App) + Send>),
}

pub struct App {
    pub c: Control,
    pub diag: diag_page::State,
    /// VPN и диагностика для письма о проблеме; None — ещё проверяются.
    pub facts: Option<(PickCheck, Vec<Found>)>,
    waker: Waker,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    /// Включение, выключение или подбор, которые сейчас идут.
    op: Option<JoinHandle<()>>,
    /// Остановить идущий подбор.
    cancel: Arc<AtomicBool>,
    ui: Option<slint::Weak<MainWindow>>,
    /// Мини-панель у значка.
    panel: Option<slint::Weak<Flyout>>,
    /// Цвета, которые сейчас на экране.
    look: Colors,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// После выхода запустить программу снова; true — сразу в трее.
    static RESTART: Cell<Option<bool>> = const { Cell::new(None) };
    /// Что открыть в окне: команда CMD_FIND или CMD_GO + номер страницы.
    static GO: Cell<Option<usize>> = const { Cell::new(None) };
}

impl App {
    fn send(&self, work: impl FnOnce() -> Answer + Send + 'static) -> JoinHandle<()> {
        let (tx, waker) = (self.tx.clone(), self.waker);
        std::thread::spawn(move || {
            let _ = tx.send(work());
            waker.wake();
        })
    }

    /// Делает работу в фоне, а then — потом в главном потоке.
    pub fn work<T: Send + 'static>(&self, f: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut App, T) + Send + 'static) {
        self.send(move || {
            let r = f();
            Answer::Then(Box::new(move |a| then(a, r)))
        });
    }

    /// Короткая строка внизу окна.
    pub fn say(&self, text: &str, error: bool) {
        if let Some(ui) = self.window() {
            home_page::say(&ui.global::<Home>(), text, error);
        }
    }

    /// Выполняет решённое и показывает новое состояние.
    fn settle(&mut self) {
        for e in self.c.effects() {
            let z = self.c.z.clone();
            let programs = self.c.programs();
            match e {
                Effect::Start(name, service) => {
                    self.op = Some(self.send(move || {
                        let r = bypass::start(&z, &name, service);
                        Answer::Done(r, bypass::seen(&programs))
                    }));
                }
                Effect::Stop => {
                    self.op = Some(self.send(move || {
                        bypass::stop();
                        Answer::Done(Ok(None), bypass::seen(&programs))
                    }));
                }
                Effect::Check => {
                    let own: Vec<String> = self.c.own_services().into_iter().map(|(_, url)| url).collect();
                    let (tx, waker) = (self.tx.clone(), self.waker);
                    let node = move |host: &str| {
                        let _ = tx.send(Answer::VideoServer(host.into()));
                        waker.wake();
                    };
                    self.send(move || Answer::Sites(bypass::check(&own, node)));
                }
                Effect::Notify(kind, title, text) => self.waker.balloon(kind, &title, &text),
                Effect::Say(text, error) => {
                    if let Some(ui) = self.window() {
                        home_page::say(&ui.global::<Home>(), &text, error);
                    } else if error {
                        self.waker.balloon(Notice::Warning, "ZapretGUI", &text);
                    }
                }
                Effect::CheckPick => {
                    self.send(|| Answer::PickCheck(bypass::pick_check()));
                }
                Effect::Pick { list, mode, flowseal, past, prev } => {
                    self.cancel = Arc::default();
                    let (cancel, tx, waker) = (self.cancel.clone(), self.tx.clone(), self.waker);
                    let mut on = move |e| {
                        let _ = tx.send(Answer::PickEvent(e));
                        waker.wake();
                    };
                    self.op = Some(self.send(move || {
                        let out = bypass::pick(&z, &list, mode, flowseal, past, &|| cancel.load(Ordering::Relaxed), &mut on);
                        Answer::Picked(conclude(&z, out, &prev), bypass::seen(&programs))
                    }));
                }
                Effect::CancelPick => self.cancel.store(true, Ordering::Relaxed),
                Effect::CheckScheduled => self.work(bypass::pick_check, |a, p| a.c.scheduled_checked(Dt::now(), &p)),
                Effect::Probe(url) => self.work(move || bypass::probe_site(&url), |a, (ms, stop, tun, past)| a.c.probed(ms, stop, tun.as_deref(), past)),
                Effect::ProbeOff { url, strategy, service } => {
                    self.op = Some(self.send(move || {
                        let (p, r) = bypass::probe_off(&z, url.as_deref(), &strategy, service);
                        Answer::ProbedOff(p, r, bypass::seen(&programs))
                    }));
                }
                Effect::FetchIpset(auto) => self.work(bypass::fetch_ipset, move |a, r| a.c.ipset_fetched(Dt::now(), r, auto)),
                Effect::SetTask(task, on) => self.work(
                    move || {
                        let r = bypass::set_task(&task, on);
                        (task, r)
                    },
                    move |a, (task, r)| a.c.task_done(&task, on, r),
                ),
                Effect::CheckUpdates => self.work(bypass::check_updates, |a, (zapret, app)| a.c.updates_seen(zapret, app)),
                Effect::FindRelease(target, quiet) => {
                    self.work(move || bypass::find_release(target), move |a, r| a.c.release_found(target, quiet, r));
                }
                Effect::Job(job) => {
                    self.cancel = Arc::default();
                    let cancel = self.cancel.clone();
                    self.op = Some(self.send(move || {
                        let r = bypass::job(&z, job, &|| cancel.load(Ordering::Relaxed));
                        Answer::Job(r, bypass::seen(&programs))
                    }));
                }
                Effect::FindPast(v) => self.work(move || bypass::find_past(&v), |a, r| a.c.past_found(r)),
                Effect::Rollback => self.work(bypass::rollback, |a, r| a.c.rolled_back(r)),
                Effect::AskExport => {
                    let (owner, name) = (tray::window_handle(), backup::default_name(Dt::now()));
                    self.work(move || sys::ask_save_path(owner, &name), |a, p| if let Some(p) = p { a.c.export(Dt::now(), &p) });
                }
                Effect::AskImport => {
                    let owner = tray::window_handle();
                    self.work(move || sys::ask_open_path(owner, "zip"), |a, p| if let Some(p) = p { a.c.ask_import(&p) });
                }
                Effect::Recycle(dir, n) => self.work(move || bypass::recycle(&dir), move |a, ok| a.c.recycled(n, ok)),
                Effect::Shortcuts => self.work(bypass::shortcuts, |a, r| a.c.shortcuts_done(r)),
                Effect::Exit(restart) => {
                    RESTART.set(restart.then(|| self.window().is_none()));
                    self.waker.exit();
                }
                Effect::Look => {} // цвета и масштаб сверяются ниже
                Effect::Lang(en) => {
                    lang::set_en(en);
                    home_page::forget();
                    if let Some(ui) = self.window() {
                        ui.global::<L>().set_en(en);
                    }
                }
                Effect::EditScheme => {
                    if let Some(ui) = self.window() {
                        scheme::open(&ui, &self.look);
                    }
                }
                Effect::Layout => {
                    if let Some(ui) = self.window() {
                        look::save_size(&ui, &mut self.c.prefs); // окно ещё прежнее
                        // новый наименьший размер окна начинает действовать не сразу
                        slint::Timer::single_shot(Duration::from_millis(60), move || with_prefs(|p| look::restore_size(&ui, p)));
                    }
                }
                Effect::Hotkey(keys) => self.hotkey(keys),
                Effect::ShowBypassSettings => {
                    if let Some(ui) = self.window() {
                        ui.global::<Config>().set_tab(1);
                        ui.set_page(6);
                    }
                }
                Effect::ShowDiagnostics => {
                    if let Some(ui) = self.window() {
                        ui.set_page(4);
                    }
                }
                Effect::Failed(title, text) => match self.window() {
                    Some(ui) => home_page::failed(&ui.global::<Home>(), &title, &text),
                    None => self.waker.balloon(Notice::Warning, &title, &text), // программа в трее — окно само не выскакивает
                },
                Effect::NotStarted(title, text) => match self.window() {
                    Some(ui) => home_page::not_started(&ui.global::<Home>(), &title, &text),
                    None => self.waker.balloon(Notice::Warning, &title, &text),
                },
                Effect::Copy(text, done) => pick_page::copy(self, &text, done),
            }
        }
        self.show_look();
        self.waker.show(self.c.tray_state(), self.c.tray_tip());
        if let Some(ui) = self.window() {
            home_page::sync(&ui.global::<Home>(), &mut self.c);
            pick_page::sync(&ui, &mut self.c);
            journal_page::sync(&ui, &self.c);
            stats_page::sync(&ui, &self.c);
            diag_page::sync(&ui, &self.diag);
            lists_page::sync(&ui, &self.c);
            settings_page::sync(&ui, &self.c);
            dialog_page::sync(&ui, &self.c);
        }
        if let Some(p) = self.panel() {
            home_page::sync_common(&p.global::<Home>(), &self.c);
        }
    }

    /// Открывает то, что выбрали в меню значка, если окно уже есть.
    fn go(&mut self) {
        let Some(ui) = self.window() else { return };
        match GO.take() {
            Some(tray::CMD_FIND) => self.c.open_setup(Dt::now()),
            Some(id) => ui.set_page((id - tray::CMD_GO) as i32),
            None => {}
        }
    }

    /// Цвета и масштаб — как в настройках и в Windows; меняет их, только если они стали другими.
    fn show_look(&mut self) {
        let new = look::palette(&self.c.prefs);
        let changed = std::mem::replace(&mut self.look, new) != new;
        if changed {
            self.waker.recolor(new.accent);
        }
        let still = self.c.prefs.flag("NoAnim", false) || !sys::animations();
        if let Some(ui) = self.window() {
            if changed {
                look::set_theme(&ui.global::<Theme>(), &new);
            }
            ui.global::<Theme>().set_still(still);
            look::set_scale(ui.window(), self.c.scale(), Some(self.c.simple()));
        }
        if let Some(p) = self.panel() {
            if changed {
                look::set_theme(&p.global::<Theme>(), &new);
            }
            p.global::<Theme>().set_still(still);
            look::set_scale(p.window(), self.c.scale(), None);
        }
    }

    /// Вернуть на экран цвета из настроек: после просмотра в редакторе.
    pub fn repaint(&self) {
        if let Some(ui) = self.window() {
            look::set_theme(&ui.global::<Theme>(), &self.look);
        }
    }

    fn hotkey(&mut self, keys: Option<(u32, u32)>) {
        if !self.waker.hotkey(keys)
            && let Some((m, k)) = keys
        {
            let text = zcore::control::hotkey_text(m, k);
            self.say(&tf!("{text} уже занята другой программой — выберите другое сочетание", "{text} is already used by another program — choose another shortcut"), true);
        }
    }

    fn panel(&self) -> Option<Flyout> {
        self.panel.as_ref()?.upgrade()
    }

    /// Узнать, какая сейчас сеть: к ней может быть привязан профиль.
    fn look_at_network(&self) {
        self.work(bypass::network, |a, n| if !a.c.network(n) { net_id::look_again() });
    }

    pub fn window(&self) -> Option<MainWindow> {
        self.ui.as_ref()?.upgrade()
    }

    fn receive(&mut self) {
        while let Ok(a) = self.rx.try_recv() {
            match a {
                Answer::Done(r, seen) => {
                    self.op = None;
                    self.c.finished(Dt::now(), r, &seen);
                }
                Answer::ProbedOff(p, r, seen) => {
                    self.op = None;
                    self.c.probed_off(Dt::now(), &p, r, &seen);
                }
                Answer::Sites(s) => self.c.checked(Dt::now(), s),
                Answer::VideoServer(host) => self.c.log(tf!("Сервер видео YouTube: {host}", "YouTube video server: {host}")),
                Answer::Problem(title, detail) => self.c.problem(&title, &detail),
                Answer::PickCheck(p) => self.c.setup_checked(p),
                Answer::PickEvent(e) => self.c.pick_event(e),
                Answer::Picked(r, seen) => {
                    self.op = None;
                    self.c.picked(Dt::now(), r, &seen, self.window().is_some());
                    if self.c.results().is_some() {
                        tray::Tray::bring_window_to_front();
                    }
                }
                Answer::Job(r, seen) => {
                    self.op = None;
                    self.c.job_done(Dt::now(), r, &seen);
                }
                Answer::Then(f) => f(self),
            }
        }
        if bypass::timestamps_enabled() {
            self.c.log(t("Включены метки времени TCP: без них часть стратегий не работает", "TCP timestamps turned on: some strategies don't work without them"));
        }
    }
}

/// Работа с состоянием, после неё всё показывается заново.
pub fn with(f: impl FnOnce(&mut Control)) {
    with_app(|a| f(&mut a.c));
}

pub fn with_app(f: impl FnOnce(&mut App)) {
    APP.with_borrow_mut(|a| {
        if let Some(a) = a {
            f(a);
            a.settle();
        }
    });
}

fn tick() {
    with_app(|a| {
        if a.c.busy() {
            return;
        }
        let seen = bypass::seen(&a.c.programs());
        a.c.tick(Dt::now(), &seen, playing);
        if net_id::settled() {
            a.look_at_network();
        }
    });
}

fn wake() {
    APP.with_borrow_mut(|a| {
        if let Some(a) = a {
            a.receive();
            a.settle();
        }
    });
}

/// Что сделать сразу после запуска: из командной строки.
pub enum Order {
    None,
    /// --on (1), --off (2), --toggle (3).
    Command(usize),
    Pick,
}

/// moved — программа только что переехала в папку zapret.
pub fn launch(tray: &Tray, prefs: Prefs, z: Zapret, order: Order, moved: bool) {
    let programs: Vec<String> = Vec::new();
    let mut c = Control::new(prefs, Arc::new(z), &bypass::seen(&programs));
    c.launched(env!("CARGO_PKG_VERSION"));
    c.strategy_news();
    let updated = c.app_updated();
    if moved {
        c.offer_shortcuts();
    }
    let (tx, rx) = channel();
    let keys = c.hotkey();
    let look = look::palette(&c.prefs);
    let mut app = App { look, c, waker: tray.waker(), tx, rx, diag: Default::default(), facts: None, op: None, cancel: Arc::default(), ui: None, panel: None };
    app.hotkey(keys);
    app.settle();
    let pick = Task::Pick { day: String::new(), time: String::new() };
    app.work(move || (bypass::task_exists(&Task::Logon), bypass::task_exists(&pick)), |a, (logon, pick)| a.c.tasks_seen(logon, pick));
    let root = app.c.z.root.clone();
    app.work(
        move || (bypass::prev_version(), update::cleanup_work(&root)),
        |a, (prev, gone)| {
            a.c.prev_seen(prev);
            gone.iter().for_each(|d| a.c.log(tf!("Убрана временная папка прерванного обновления: {d}", "Removed the temporary folder of an interrupted update: {d}")));
        },
    );
    if updated {
        app.work(bypass::app_notes, |a, notes| a.c.app_news(&notes.unwrap_or_default()));
    }
    net_id::watch();
    app.look_at_network();
    match order {
        Order::None => {}
        Order::Command(n) => app.work(|| std::thread::sleep(Duration::from_secs(1)), move |a, ()| a.c.command_line(n)),
        // дать обходу и сети подняться
        Order::Pick => app.work(|| std::thread::sleep(Duration::from_secs(20)), |a, ()| a.c.scheduled_pick()),
    }
    // через 8 секунд — тихая диагностика: только чтение, показывается лишь серьёзная проблема
    let (z, accepted) = (app.c.z.clone(), app.c.prefs.get_or("TunAccepted", ""));
    let (tx, waker) = (app.tx.clone(), app.waker);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(8));
        let exe = std::env::current_exe().unwrap_or_default();
        if let Some((title, detail)) = bypass::first_problem(&z, &exe, &accepted) {
            let _ = tx.send(Answer::Problem(title, detail));
            waker.wake();
        }
    });
    APP.set(Some(app));
    tray.listen(Handler { tick, wake, menu, ending, command });
}

/// Выход: дождаться начатого включения или выключения, чтобы не бросить обход на полпути.
/// Идущий подбор останавливается, и возвращается обход, который работал до него.
pub fn close() {
    let Some(mut app) = APP.take() else { return };
    app.ui = None;
    app.c.cancel_pick();
    if app.c.is_job() {
        app.cancel.store(true, Ordering::Relaxed); // недокачанное обновление не нужно
    }
    let restart = RESTART.get();
    app.settle();
    while let Some(op) = app.op.take() {
        let _ = op.join();
        app.receive();
        app.settle();
    }
    app.c.closed();
    RESTART.set(restart); // человек выбрал «Выход» — обновлённая программа откроется, когда её запустят
}

/// Windows завершает работу или человек выходит из неё.
fn ending() {
    let ui = APP.try_with(|a| a.try_borrow().ok().and_then(|a| a.as_ref().and_then(App::window))).ok().flatten();
    if let Some(ui) = ui {
        with_prefs(|p| look::save_size(&ui, p));
    }
    if APP.with(|a| a.try_borrow_mut().is_ok()) {
        close();
    }
}

/// Окно, если поверх страницы ничего не открыто.
fn free_window() -> Option<MainWindow> {
    APP.with(|a| {
        let a = a.try_borrow().ok()?;
        let a = a.as_ref()?;
        let ui = a.window()?;
        (a.c.nothing_open() && !pick_page::own_open() && !ui.global::<crate::About>().get_reporting() && !ui.global::<crate::Scheme>().get_open()).then_some(ui)
    })
}

/// Курсор — в строку поиска. false — сейчас нельзя.
pub fn start_search() -> bool {
    free_window().map(|ui| ui.invoke_start_search()).is_some()
}

/// Окно свернули. true — вместо этого его можно убрать в трей; открытая страница запоминается.
pub fn minimize() -> bool {
    let page = free_window().map(|ui| ui.get_page());
    if let Some(p) = page {
        GO.set(Some(tray::CMD_GO + p as usize));
    }
    page.is_some()
}

/// Просили ли запустить программу снова.
pub fn restart() -> Option<bool> {
    RESTART.get()
}

pub fn close_to_tray() -> bool {
    APP.with_borrow(|a| a.as_ref().is_none_or(|a| a.c.close_to_tray()))
}

pub fn attach(ui: &MainWindow) {
    home_page::connect(&ui.global::<Home>());
    ui.global::<L>().set_en(lang::is_en());
    pick_page::connect(ui);
    stats_page::connect(ui);
    journal_page::connect(ui);
    diag_page::connect(ui);
    lists_page::connect(ui);
    settings_page::connect(ui);
    about_page::connect(ui);
    dialog_page::connect(ui);
    scheme::connect(ui);
    search::connect(ui);
    APP.with_borrow_mut(|a| {
        if let Some(a) = a {
            a.ui = Some(ui.as_weak());
            look::set_theme(&ui.global::<Theme>(), &a.look);
            a.c.window_opened();
            a.go();
            a.settle();
        }
    });
}

pub fn attach_panel(p: &Flyout) {
    home_page::connect(&p.global::<Home>());
    p.global::<L>().set_en(lang::is_en());
    with_app(|a| {
        a.panel = Some(p.as_weak());
        look::set_theme(&p.global::<Theme>(), &a.look);
    });
}

pub fn detach_panel() {
    with_app(|a| a.panel = None);
}

/// Масштаб программы в процентах, вместе с размером текста из Windows.
pub fn scale() -> u32 {
    look::full_scale(APP.with_borrow(|a| a.as_ref().map_or(100, |a| a.c.scale())))
}

pub fn detach() {
    stats_page::forget();
    APP.with_borrow_mut(|a| {
        if let Some(a) = a {
            a.ui = None;
            a.c.window_closed();
            a.settle();
        }
    });
}

// ---------- меню значка ----------

fn menu() -> Vec<Item> {
    let item = |id, text: &str| Item { id, text: text.into(), ..Default::default() };
    APP.with_borrow(|a| {
        let Some(c) = a.as_ref().map(|a| &a.c) else {
            return vec![item(CMD_OPEN, t("Открыть", "Open")), item(CMD_EXIT, t("Выход", "Quit"))];
        };
        let busy = c.busy();
        let strategies = c.menu_order().into_iter().map(|(name, fav)| Item {
            id: CMD_STRATEGY + c.strategies.iter().position(|s| *s == name).unwrap_or(0),
            checked: name == c.selected,
            text: if fav { format!("★ {name}") } else { name },
            ..Default::default()
        });
        let pause = match c.paused_until() {
            Some(at) => Item {
                text: tf!("Пауза до {:02}:{:02}", "Paused until {:02}:{:02}", at.hour(), at.minute()),
                off: busy,
                sub: vec![item(CMD_RESUME, t("Включить сейчас", "Resume now"))],
                ..Default::default()
            },
            None => Item {
                text: t("Пауза", "Pause").into(),
                off: busy || !c.is_active(),
                sub: vec![item(CMD_PAUSE + 15, t("на 15 минут", "for 15 minutes")), item(CMD_PAUSE + 60, t("на 1 час", "for 1 hour")), item(CMD_PAUSE + 180, t("на 3 часа", "for 3 hours"))],
                ..Default::default()
            },
        };
        vec![
            item(CMD_OPEN, t("Открыть", "Open")),
            if c.is_picking() {
                item(CMD_STOP_PICK, t("Остановить подбор", "Stop testing"))
            } else {
                Item { off: busy, ..item(CMD_TOGGLE, if c.running() { t("Выключить", "Turn off") } else { t("Включить", "Enable") }) }
            },
            Item { text: tf!("Стратегия: {}", "Strategy: {}", c.selected), off: busy || c.strategies.is_empty(), sub: strategies.collect(), ..Default::default() },
            pause,
            Item::default(),
            Item { off: busy, ..item(tray::CMD_FIND, t("Подобрать стратегию", "Find a strategy")) },
            item(tray::CMD_GO + 3, t("Статистика", "Statistics")),
            item(tray::CMD_GO + 2, t("Проверить сайт…", "Check a site…")),
            Item::default(),
            item(CMD_EXIT, t("Выход", "Quit")),
        ]
    })
}

/// Настройки: у окна свои — размер и место.
pub fn with_prefs(f: impl FnOnce(&mut Prefs)) {
    APP.with_borrow_mut(|a| if let Some(a) = a { f(&mut a.c.prefs) });
}

fn command(id: usize) {
    if (tray::CMD_FIND..tray::CMD_GO_END).contains(&id) {
        GO.set(Some(id));
        return with_app(|a| {
            a.go();
            a.waker.open();
        });
    }
    with(|c| match id {
        tray::CMD_PICK => c.scheduled_pick(),
        tray::CMD_LINE..tray::CMD_LINE_END => c.command_line(id - tray::CMD_LINE),
        CMD_TOGGLE => c.toggle(),
        CMD_RESUME => c.resume(Dt::now()),
        CMD_STOP_PICK => c.cancel_pick(),
        CMD_STRATEGY.. => {
            if let Some(name) = c.strategies.get(id - CMD_STRATEGY).cloned() {
                c.select(&name);
            }
        }
        CMD_PAUSE.. => c.pause(Dt::now(), (id - CMD_PAUSE) as i64),
        _ => {}
    });
}

/// Идёт полноэкранная игра. Видео в браузере или плеере игрой не считается, иначе в статистике появляются пустые места.
fn playing() -> bool {
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    const NOT_GAMES: [&str; 25] = [
        "chrome.exe", "msedge.exe", "firefox.exe", "opera.exe", "opera_gx.exe", "brave.exe", "browser.exe", "vivaldi.exe", "yandex.exe",
        "vlc.exe", "mpc-hc.exe", "mpc-hc64.exe", "mpc-be.exe", "mpc-be64.exe", "potplayer.exe", "potplayermini64.exe", "wmplayer.exe",
        "explorer.exe", "powerpnt.exe", "obs64.exe", "discord.exe", "telegram.exe", "zapretgui.exe", "potplayermini.exe", "smplayer.exe",
    ];
    let mut state = 0;
    unsafe {
        if SHQueryUserNotificationState(&mut state) != 0 {
            return false;
        }
        if state != QUNS_BUSY {
            return state == QUNS_RUNNING_D3D_FULL_SCREEN;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        !zcore::sys::processes(&NOT_GAMES).contains(&pid)
    }
}
