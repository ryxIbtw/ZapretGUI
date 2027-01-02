//! Подбор стратегии и страница «Стратегии»: что выбрать, что показать и что вернуть после подбора.
use super::*;
use crate::flow_test::{self, Event, Mode, Outcome};
use crate::pick::{self, PickResult, Run, levels_for, load_history, rank, save_history};
use crate::{diag, read_text, tf};
use std::cmp::Reverse;
use std::path::PathBuf;

/// Сколько прошлых подборов видно точками в таблице результатов.
const DOTS: usize = 5;
/// Сколько стратегий в быстром подборе.
const QUICK: usize = 5;

/// Что мешает подбору: узнаётся в фоне, пока человек выбирает стратегии.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickCheck {
    pub curl: bool,
    pub tun: Option<String>,
    /// VPN подменяет адреса: «www.youtube.com → 198.18.0.34».
    pub fake: Option<String>,
    /// Проверки могут идти мимо VPN, поэтому он не мешает.
    pub past: bool,
}

/// Окно «Подбор стратегии» до начала.
#[derive(Clone, Debug)]
pub struct Setup {
    /// Какие из `strategies` отмечены.
    pub on: Vec<bool>,
    pub mode: Mode,
    pub quick: Vec<String>,
    /// Сколько сайтов проверяется и взяты ли они из targets.txt.
    pub sites: (usize, bool),
    /// None — ещё проверяется.
    pub check: Option<PickCheck>,
    /// Показаны режимы и список стратегий, а не только «Проверить все» и «Быстро».
    pub details: bool,
    /// Человек выбрал проверять в самой программе, а не в окне теста Flowseal.
    pub inside: bool,
}

/// Идущий подбор.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Picking {
    count: usize,
    flowseal: bool,
    /// Обход работал до подбора, и с какой стратегией.
    was_active: bool,
    prev: String,
    done: usize,
    name: String,
    loading: bool,
    cancelled: bool,
    /// Лучшая из уже проверенных. Тест Flowseal о ней не сообщает.
    best: Option<PickResult>,
    /// Человек решил не ждать конца и взять её.
    take: bool,
    /// Начал планировщик, а не человек.
    scheduled: bool,
}

/// Подбор закончился: отсортировано и отчёт записан (в фоновом потоке, `conclude`).
#[derive(Debug, Default)]
pub struct Picked {
    pub ranked: Vec<PickResult>,
    pub report: Option<PathBuf>,
    pub error: Option<String>,
    /// Похоже, проверки шли через VPN.
    pub via_vpn: bool,
}

/// Таблица результатов на экране.
#[derive(Clone, Debug)]
pub struct Results {
    pub ranked: Vec<PickResult>,
    past: Vec<Run>,
    /// Дата прошлого подбора, если смотрят его.
    pub old: Option<String>,
    pub report: Option<PathBuf>,
    pub partial: bool,
    pub via_vpn: bool,
    pub chosen: Option<String>,
    /// Что вернуть, если ничего не выберут. Пока выбор ждёт, обход выключен.
    back: Option<(bool, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub tone: Tone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultRow {
    pub name: String,
    /// Место или «=1» — наравне с лучшей.
    pub place: String,
    pub tie: bool,
    pub works: bool,
    pub cells: Vec<Cell>,
    /// Уровни в прошлых подборах; None — не проверялась.
    pub dots: Vec<Option<i32>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StrategyLine {
    pub name: String,
    pub favorite: bool,
    pub current: bool,
    pub month: Cell,
    pub last: String,
    pub note: String,
}

/// Порядок результатов и отчёт. Отчёт пишется несколько секунд, поэтому не в главном потоке.
pub fn conclude(z: &Zapret, out: Outcome, prev: &str) -> Picked {
    let mut ranked = rank(&out.results, Some(prev));
    let mut report = out.report;
    if let Some(r) = &report {
        // первой — та, которую назвал лучшей сам тест Flowseal
        let best = read_text(r).ok().and_then(|s| flow_test::flowseal_best(&s));
        ranked = flow_test::put_first(ranked, best.as_deref());
        // он считает и Google, и Cloudflare: его лучшая могла не открыть YouTube или Discord
        ranked.sort_by_key(|r| (!r.works(), Reverse(r.opened())));
    } else if !ranked.is_empty() {
        let best = ranked.iter().find(|r| r.works()).map(|r| r.name.as_str());
        let vpn = if out.past { None } else { diag::tunnel_vpn() };
        report = flow_test::save_report(z, &out.results, best, vpn.as_deref()).ok();
    }
    Picked { via_vpn: flow_test::picked_through_vpn(&out.results), ranked, report, error: out.error }
}

pub(super) fn cell(text: impl Into<String>, tone: Tone) -> Cell {
    Cell { text: text.into(), tone }
}

impl Results {
    /// Ждёт выбора после подбора, а не показывает старый.
    pub fn waiting(&self) -> bool {
        self.back.is_some()
    }

    fn mode(&self) -> &str {
        self.ranked.iter().find(|r| r.is_new()).map_or("", |r| &r.mode)
    }

    pub fn title(&self) -> String {
        match &self.old {
            Some(when) => format!("{}{when}", t("Прошлый подбор · ", "Last test · ")),
            None => t("Результаты подбора", "Strategy test results").into(),
        }
    }

    /// YouTube и Discord посчитаны отдельно.
    fn split(&self) -> bool {
        self.ranked.iter().any(PickResult::split)
    }

    pub fn columns(&self) -> Vec<&'static str> {
        if self.split() {
            return vec!["YouTube", "Discord", t("Всего", "Total"), t("Пинг", "Ping"), t("Скорость", "Speed")];
        }
        let mut c = vec![t("Успешно", "Passed"), t("Ошибки", "Errors"), t("Нет TLS", "No TLS")];
        match self.mode() {
            "" => return vec!["YouTube", "Discord", t("Отклик", "Ping"), t("Скорость", "Speed")],
            "dpi" => c.push(t("Обрыв", "Freeze")),
            _ => c.extend([t("Пинг", "Ping"), t("Скорость", "Speed")]),
        }
        c
    }

    fn best(&self) -> Option<&PickResult> {
        self.ranked.iter().find(|r| r.works())
    }

    pub fn rows(&self) -> Vec<ResultRow> {
        let best = self.best();
        let (old, split) = (self.mode().is_empty(), self.split());
        self.ranked
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let tie = best.is_some_and(|b| b.name != r.name && r.same_score(b));
                ResultRow {
                    name: r.name.clone(),
                    place: if tie { "=1".into() } else { (i + 1).to_string() },
                    tie,
                    works: r.works(),
                    cells: cells(r, old, split),
                    dots: levels_for(&r.name, &self.past, DOTS),
                }
            })
            .collect()
    }

    /// Пояснение над таблицей.
    pub fn lead(&self) -> String {
        let mut s = String::new();
        if self.partial {
            s += t("Подбор прерван, показаны проверенные стратегии. ", "Testing was stopped; showing tested strategies. ");
        }
        let split: Vec<_> = self.ranked.iter().filter(|r| r.split()).collect();
        let none = |ok: fn(&PickResult) -> i32, max: fn(&PickResult) -> i32| split.iter().any(|r| max(r) > 0) && split.iter().all(|r| ok(r) == 0);
        for (name, closed) in [("YouTube", none(|r| r.yt_ok, |r| r.yt_max)), ("Discord", none(|r| r.dc_ok, |r| r.dc_max))] {
            if closed {
                s += &tf!("{name} не открылся ни с одной стратегией. ", "{name} didn't open with any strategy. ");
            }
        }
        // лучшая открывает только одно: сказать, с какой открывается другое
        if let Some(best) = self.best().filter(|b| b.opened() == 1) {
            let (has, other) = if best.both()[0] { ("YouTube", "Discord") } else { ("Discord", "YouTube") };
            if let Some(r) = self.ranked.iter().find(|r| r.opened() == 1 && r.both() != best.both()) {
                s += &tf!(
                    "Сразу и YouTube, и Discord не открыла ни одна: «{}» открывает {has}, а «{}» — {other}. ",
                    "No strategy opened both YouTube and Discord: “{}” opens {has} and “{}” opens {other}. ",
                    best.name, r.name
                );
            }
        }
        s += match self.mode() {
            _ if self.split() => t(
                "Лучшая — с которой открываются и YouTube, и Discord, а среди таких — у которой больше успешных проверок. «Всего» — вместе с Google и Cloudflare, они открываются и без обхода. ",
                "Best = opens both YouTube and Discord, then most passed checks. “Total” includes Google and Cloudflare, which open without the bypass too. ",
            ),
            "dpi" => t(
                "«Обрыв» — сервер принял данные и замолчал: признак блокировки на 16–20 КБ. ",
                "“Freeze” — the server took the data and went silent (16–20 KB block). ",
            ),
            "std" => t(
                "Лучшая — у которой больше всего успешных проверок, при равенстве больше ответов на пинг. ",
                "Best = most passed checks, then most ping replies. ",
            ),
            _ => "",
        };
        let ties = self.rows().iter().filter(|r| r.tie).count();
        if ties > 0 {
            s += &format!("{}{ties}{}", t("«=1» — такой же результат, как у лучшей (", "“=1” — same result as the best ("), t(" шт.). ", "). "));
        }
        s += t("Точки — прошлые подборы.", "Dots are past tests.");
        s
    }

    /// Текст для «Скопировать результаты».
    pub fn share(&self) -> String {
        let head = t("Подбор стратегии zapret (ZapretGUI v", "zapret strategy test (ZapretGUI v");
        let mut s = format!("{head}{})\n", env!("CARGO_PKG_VERSION"));
        for (i, r) in self.ranked.iter().filter(|r| !r.failed).take(10).enumerate() {
            s += &format!("{}. {} — ", i + 1, r.name);
            if r.is_new() {
                s += &format!("{}/{}{}", r.ok, r.total, t(" успешно", " passed"));
                if r.split() {
                    s += &format!(", {}", r.score());
                }
                if r.mode == "std" {
                    s += &format!("{}{}/{}", t(", пинг ", ", ping "), r.ping_ok, r.ping_ok + r.ping_fail);
                }
                if r.speed_kbps > 0.0 {
                    s += &format!(", {}", pick::format_speed(r.speed_kbps));
                }
            } else {
                let max = pick::OLD_EACH;
                s += &format!("YouTube {}/{max}, Discord {}/{max}", r.yt_ok, r.dc_ok);
            }
            s.push('\n');
        }
        s
    }
}

fn cells(r: &PickResult, old: bool, split: bool) -> Vec<Cell> {
    let ratio = |ok: i32, max: i32| if ok >= max && max > 0 { Tone::Good } else if ok > 0 { Tone::Warn } else { Tone::Danger };
    let count = |n: i32, bad: Tone| cell(n.to_string(), if n > 0 { bad } else { Tone::Muted });
    let of = |ok: i32, max: i32| cell(format!("{ok}/{max}"), ratio(ok, max));
    let speed = cell(pick::format_speed(r.speed_kbps), Tone::Muted);
    if r.failed {
        return vec![cell(t("не запустилась", "failed to start"), Tone::Muted)];
    }
    if old {
        let ms = if r.samples > 0 { format!("{}{}", r.total_ms / i64::from(r.samples), t(" мс", " ms")) } else { "—".into() };
        return vec![of(r.yt_ok, pick::OLD_EACH), of(r.dc_ok, pick::OLD_EACH), cell(ms, Tone::Muted), speed];
    }
    if split {
        let one = |ok: i32, max: i32| if max > 0 { of(ok, max) } else { cell("—", Tone::Muted) };
        return vec![one(r.yt_ok, r.yt_max), one(r.dc_ok, r.dc_max), of(r.ok, r.total), of(r.ping_ok, r.ping_ok + r.ping_fail), speed];
    }
    let mut c = vec![of(r.ok, r.total), count(r.err, Tone::Danger), count(r.unsup, Tone::Warn)];
    if r.mode == "dpi" {
        c.push(count(r.blocked, Tone::Warn));
    } else {
        c.extend([of(r.ping_ok, r.ping_ok + r.ping_fail), speed]);
    }
    c
}

impl Control {
    fn history(&self) -> PathBuf {
        self.prefs.data_dir().join("pick-history.tsv")
    }

    // ---------- окно перед подбором ----------

    pub fn setup(&self) -> Option<&Setup> {
        self.setup.as_ref()
    }

    pub fn open_setup(&mut self, now: Dt) {
        if self.busy() || self.setup.is_some() {
            return;
        }
        self.strategies = self.z.strategies();
        if self.strategies.is_empty() {
            return self.say(t("Не найдено ни одной стратегии (.bat)", "No strategies (.bat) found"), true);
        }
        let own = flow_test::targets_from_file(&self.z);
        self.setup = Some(Setup {
            on: vec![true; self.strategies.len()],
            mode: Mode::Standard,
            quick: self.quick_list(now),
            sites: (own.as_ref().map_or_else(|| flow_test::load_targets(&self.z).len(), Vec::len), own.is_some()),
            check: None,
            details: self.prefs.flag("PickDetails", false),
            inside: self.prefs.flag("PickInside", false),
        });
        self.out.push(Effect::CheckPick);
    }

    /// Сравнить выбранную стратегию с другой: отмечена только она, вторую отмечает человек.
    pub fn open_compare(&mut self, now: Dt) {
        self.open_setup(now);
        if let Some(s) = &mut self.setup {
            s.on = self.strategies.iter().map(|n| *n == self.selected).collect();
            s.details = true; // вторую стратегию выбирают в списке
        }
    }

    /// Поверх страницы ничего не открыто: окно можно убрать, ничего не потеряв.
    pub fn nothing_open(&self) -> bool {
        self.setup.is_none() && self.editor.is_none() && self.prompt.is_none() && self.results.is_none() && self.steps.is_none() && self.dialog().is_none()
    }

    pub fn setup_checked(&mut self, check: PickCheck) {
        if let Some(s) = &mut self.setup {
            s.check = Some(check);
        }
    }

    pub fn close_setup(&mut self) {
        self.setup = None;
    }

    /// «Подробнее» и «Простой вид»: выбор запоминается.
    pub fn setup_details(&mut self, on: bool) {
        if let Some(s) = &mut self.setup {
            s.details = on;
            self.save("PickDetails", if on { "1" } else { "0" });
        }
    }

    /// Проверять в самой программе или в окне теста Flowseal: выбор запоминается.
    pub fn setup_inside(&mut self, on: bool) {
        if let Some(s) = &mut self.setup {
            s.inside = on;
            self.save("PickInside", if on { "1" } else { "0" });
        }
    }

    /// Отмечены все стратегии и отмечены ровно лучшие.
    pub fn setup_choice(&self) -> (bool, bool) {
        let Some(s) = &self.setup else { return (false, false) };
        let all = s.on.iter().all(|on| *on);
        (all, !all && self.strategies.iter().zip(&s.on).all(|(n, on)| s.quick.contains(n) == *on))
    }

    pub fn setup_flip(&mut self, i: usize) {
        if let Some(on) = self.setup.as_mut().and_then(|s| s.on.get_mut(i)) {
            *on = !*on;
        }
    }

    pub fn setup_all(&mut self, on: bool) {
        if let Some(s) = &mut self.setup {
            s.on.fill(on);
        }
    }

    /// Отметить только те, что раньше были лучшими.
    pub fn setup_quick(&mut self) {
        if let Some(s) = &mut self.setup {
            s.on = self.strategies.iter().map(|n| s.quick.contains(n)).collect();
        }
    }

    pub fn setup_mode(&mut self, mode: Mode) {
        if let Some(s) = &mut self.setup {
            s.mode = mode;
        }
    }

    /// VPN включён, но подбору не мешает.
    pub fn setup_past(&self) -> bool {
        self.setup.as_ref().and_then(|s| s.check.as_ref()).is_some_and(|c| c.past)
    }

    /// Предупреждение и можно ли сказать «исключения настроены».
    pub fn setup_warning(&self) -> Option<(String, bool)> {
        let mut c = self.setup.as_ref()?.check.clone()?;
        if c.past {
            (c.fake, c.tun) = (None, None);
        }
        if let Some(fake) = &c.fake {
            // подставные адреса: исключения по программам не помогают — предупреждать всегда
            let s = format!(
                "{}{fake}{}{}",
                t("VPN подменяет адреса сайтов: ", "The VPN fakes site addresses: "),
                t(
                    ". Проверки идут через него, и подбор покажет, что работают все стратегии. ",
                    ". Checks go through it, so the test will show that every strategy works. ",
                ),
                diag::fake_ip_help()
            );
            return Some((s, false));
        }
        if let Some(tun) = c.tun.as_ref().filter(|n| **n != self.prefs.get_or("TunAccepted", "")) {
            let s = format!(
                "{}{tun}{}",
                t("Работает VPN или прокси в режиме TUN: ", "A VPN or proxy in TUN mode is running: "),
                t(
                    ". Если он пропускает проверки через себя, «работают» все стратегии. \
                     Добавьте ZapretGUI.exe и curl.exe в исключения VPN или выключите его на время подбора.",
                    ". If it routes the checks, every strategy “works”. \
                     Exclude ZapretGUI.exe and curl.exe in the VPN or turn it off while testing.",
                )
            );
            return Some((s, true));
        }
        (!c.curl).then(|| {
            let s = t(
                "В Windows нет curl.exe, поэтому подбор упрощённый: одна проверка на сайт вместо трёх, режима DPI нет.",
                "Windows has no curl.exe, so the test is simplified: one check per site instead of three, no DPI mode.",
            );
            (s.into(), false)
        })
    }

    pub fn accept_tunnel(&mut self) {
        let Some(tun) = self.setup.as_ref().and_then(|s| s.check.as_ref()?.tun.clone()) else { return };
        self.save("TunAccepted", &tun);
        self.log(format!(
            "{}{tun}{}",
            t("VPN «", "VPN “"),
            t("»: исключения настроены, предупреждение отключено", "”: exclusions set, warning off")
        ));
    }

    /// Сколько выбрано и сколько минут это займёт.
    pub fn setup_count(&self) -> (usize, usize) {
        let n = self.setup.as_ref().map_or(0, |s| s.on.iter().filter(|on| **on).count());
        (n, self.setup_minutes(n))
    }

    /// Сколько минут займут n стратегий.
    pub fn setup_minutes(&self, n: usize) -> usize {
        let dpi = self.setup.as_ref().is_some_and(|s| s.mode == Mode::Dpi);
        // запуск около 1,5 с и три проверки по 4 с (обычный) или по 5 с (DPI), сайты проверяются одновременно
        (n * if dpi { 17 } else { 14 }).div_ceil(60).max(1)
    }

    /// До пяти стратегий, которые раньше были лучшими: по прошлым подборам, статистике и избранному.
    pub(super) fn quick_list(&mut self, now: Dt) -> Vec<String> {
        let mut order: Vec<String> = Vec::new();
        let add = |order: &mut Vec<String>, name: &str| {
            if !order.iter().any(|o| o == name) {
                order.push(name.into());
            }
        };
        for run in load_history(&self.history()).iter().rev() {
            if order.len() >= QUICK {
                break;
            }
            rank(&run.results, None).iter().filter(|r| r.works()).take(QUICK).for_each(|r| add(&mut order, &r.name));
        }
        let low = |s: &crate::stats::ByStrategy| s.yt_pct().unwrap_or(-1.0).min(s.dc_pct().unwrap_or(-1.0));
        let mut by = self.month(now);
        by.retain(|s| s.on_sec > 600.0);
        by.sort_by(|a, b| low(b).total_cmp(&low(a)));
        by.iter().for_each(|s| add(&mut order, &s.name));
        self.favorites().iter().for_each(|f| add(&mut order, f));
        order.retain(|n| self.strategies.contains(n));
        order.truncate(QUICK);
        order
    }

    fn month(&mut self, now: Dt) -> Vec<crate::stats::ByStrategy> {
        let from = now.date().add_days(-30);
        let recs = self.stats.load(from);
        View { recs: &recs, from, to: now.date().add_days(1), now }.by_strategy()
    }

    // ---------- сам подбор ----------

    pub fn start_pick(&mut self) {
        let Some(s) = self.setup.clone() else { return };
        let Some(check) = s.check else { return }; // ещё не известно, есть ли VPN и curl
        let list: Vec<String> = self.strategies.iter().zip(&s.on).filter(|(_, on)| **on).map(|(n, _)| n.clone()).collect();
        if list.is_empty() {
            return;
        }
        if self.busy() {
            return self.say(t("Подождите: обход сейчас включается или выключается", "Please wait: the bypass is being switched"), true);
        }
        self.setup = None;
        let mode = if check.curl { s.mode } else { Mode::Standard };
        let flowseal = !s.inside && self.can_flowseal(Some(&check));
        self.log(flow_test::started_text(list.len(), mode, flowseal));
        self.begin_pick(list, mode, flowseal, check.past, false);
    }

    /// Подбор можно провести в окне теста Flowseal. Нельзя, если теста нет (старый zapret), нет curl или включён VPN:
    /// мимо VPN тест Flowseal проверять не умеет. None — VPN и curl ещё ищутся.
    pub fn can_flowseal(&self, check: Option<&PickCheck>) -> bool {
        check.is_none_or(|c| c.curl && !c.past) && flow_test::flowseal_script(&self.z).is_file()
    }

    pub(super) fn begin_pick(&mut self, list: Vec<String>, mode: Mode, flowseal: bool, past: bool, scheduled: bool) {
        self.begin(Op::Pick(Picking {
            count: list.len(), flowseal, was_active: self.is_active(), prev: self.selected.clone(),
            done: 0, name: String::new(), loading: false, cancelled: false, best: None, take: false, scheduled,
        }));
        self.out.push(Effect::Pick { list, mode, flowseal, past, prev: self.selected.clone() });
    }

    fn picking(&self) -> Option<&Picking> {
        if let Some(Op::Pick(p)) = &self.op { Some(p) } else { None }
    }

    pub fn is_picking(&self) -> bool {
        self.picking().is_some()
    }

    /// Доля сделанного; None — подбор не идёт.
    pub fn pick_progress(&self) -> Option<f32> {
        self.picking().map(|p| if p.count == 0 { 0.0 } else { (p.done as f32 / p.count as f32).min(1.0) })
    }

    pub fn pick_event(&mut self, e: Event) {
        let Some(Op::Pick(p)) = &mut self.op else { return };
        match e {
            Event::LoadingServers => p.loading = true,
            Event::Testing(i, name) => (p.loading, p.done, p.name) = (false, i, name),
            Event::Tested(r) if r.works() => {
                let both: Vec<PickResult> = p.best.take().into_iter().chain([r]).collect();
                p.best = rank(&both, None).into_iter().next();
            }
            Event::Tested(_) => {}
            Event::FlowsealStarted(n) => p.done = n.saturating_sub(1),
            Event::NotStarted(name, why) => {
                self.log(format!("{}{name}{}{why}", t("Подбор: «", "Test: “"), t("» не запустилась — ", "” did not start — ")));
            }
        }
    }

    pub fn cancel_pick(&mut self) {
        if let Some(Op::Pick(p)) = &mut self.op
            && !p.cancelled
        {
            p.cancelled = true;
            self.out.push(Effect::CancelPick);
        }
    }

    /// Рабочая стратегия уже нашлась, и её можно взять, не дожидаясь конца.
    pub fn can_take(&self) -> bool {
        self.picking().is_some_and(|p| !p.cancelled && p.best.is_some())
    }

    /// Остановить подбор и включить лучшую из проверенных.
    pub fn take_best(&mut self) {
        if self.can_take() && let Some(Op::Pick(p)) = &mut self.op {
            p.take = true;
            self.cancel_pick();
        }
    }

    pub(super) fn pick_headline(p: &Picking) -> Headline {
        let title = if p.take {
            t("Включаю лучшую…", "Turning on the best…").into()
        } else if p.cancelled {
            t("Останавливаю подбор…", "Stopping the test…").into()
        } else if p.loading {
            t("Загружаю список серверов…", "Loading the server list…").into()
        } else {
            format!("{}{} / {}", t("Подбор: ", "Testing: "), (p.done + 1).min(p.count), p.count)
        };
        let sub = if p.flowseal {
            t("идёт в окне теста Flowseal, не закрывайте его", "running in the Flowseal window, don't close it").into()
        } else if let Some(b) = &p.best {
            tf!("{}\nпока лучшая: {} — {}", "{}\nbest so far: {} — {}", p.name, b.name, b.score())
        } else {
            p.name.clone()
        };
        Headline { title, sub, tone: Tone::Accent }
    }

    /// Подбор закончился. visible — окно открыто и результаты есть кому показать.
    pub fn picked(&mut self, now: Dt, r: Picked, seen: &Seen, visible: bool) {
        let Some(Op::Pick(run)) = self.op.take_if(|op| matches!(op, Op::Pick(_))) else { return };
        self.epoch += 1;
        self.refresh(seen);
        self.check_at = Some(now.add_secs(2));
        if let Some(e) = &r.error {
            self.log(format!("{}{e}", t("Ошибка (Подбор): ", "Error (Test): ")));
            self.say(e.clone(), true);
        }
        let partial = run.cancelled || r.error.is_some();
        let past = load_history(&self.history());
        if (!partial || run.take) && !r.ranked.is_empty() {
            let run = Run { when: pick::when_text(now), results: r.ranked.clone() };
            if let Err(e) = save_history(&self.history(), run) {
                self.say(format!("{}{e}", t("История подборов не записалась: ", "The test history was not saved: ")), true);
            }
        }
        let best = r.ranked.iter().find(|r| r.works()).cloned();
        let kind = if run.flowseal { t(" (тест Flowseal)", " (Flowseal's test)") } else { t(" (встроенный подбор)", " (built-in test)") };
        self.log(format!(
            "{}{kind}{}{}{}{}",
            if partial { t("Подбор прерван", "Strategy test stopped") } else { t("Подбор завершён", "Strategy test finished") },
            t(": проверено ", ": tested "),
            r.ranked.len(),
            match &best {
                Some(b) => format!("{}{} ({})", t(", лучшая — ", ", best — "), b.name, b.score()),
                None => t(", рабочих нет", ", none worked").into(),
            },
            r.report.as_ref().map(|p| format!("{}{}", t(" · отчёт: ", " · report: "), p.display())).unwrap_or_default(),
        ));
        if r.via_vpn {
            self.log(t(
                "Подбор: похоже, проверки шли через VPN (пинг 0 мс до YouTube и Google) — результат может быть неверным",
                "Test: checks seem to have gone through a VPN (0 ms ping to YouTube and Google) — the result may be wrong",
            ));
        }
        if let Some(b) = run.best.filter(|b| run.take && self.strategies.contains(&b.name)) {
            return self.apply(b.name);
        }
        if run.scheduled {
            return self.scheduled_done(&r.ranked, !partial && !r.via_vpn, run.was_active, run.prev);
        }
        let back = (run.was_active, run.prev);
        let Some(best) = best else {
            if r.error.is_none() {
                if partial {
                    self.say(t("Подбор остановлен", "Testing stopped"), false);
                } else {
                    self.nothing_helped(r.ranked.len(), r.via_vpn);
                }
            }
            if !visible && !partial {
                self.notify(Notice::Warning, t("Подбор закончен", "Strategy test finished"), t("Рабочая стратегия не найдена. Откройте программу — она подскажет, что делать.", "No working strategy found. Open the app — it will suggest what to do."));
            }
            return self.go_back(back);
        };
        if !visible {
            // окно закрыто: вернуть всё как было, а результаты показать, когда его откроют
            self.unseen_pick = !partial;
            if !partial {
                let text = format!(
                    "{}{}{}",
                    t("Лучшая — ", "Best — "),
                    best.name,
                    t(". Откройте программу, чтобы применить.", ". Open the app to apply it.")
                );
                self.notify(Notice::Info, t("Подбор закончен", "Strategy test finished"), text);
            }
            return self.go_back(back);
        }
        self.results = Some(Results {
            ranked: r.ranked, past, old: None, report: r.report, partial, via_vpn: r.via_vpn, chosen: Some(best.name), back: Some(back),
        });
    }

    fn go_back(&mut self, (was_active, prev): (bool, String)) {
        self.results = None;
        if was_active {
            if self.strategies.contains(&prev) {
                self.selected = prev;
            }
            self.start(OnFail::Show);
        }
    }

    // ---------- результаты ----------

    pub fn results(&self) -> Option<&Results> {
        self.results.as_ref()
    }

    pub fn show_last_pick(&mut self) {
        if self.busy() {
            return;
        }
        let mut past = load_history(&self.history());
        let Some(last) = past.pop() else {
            return self.say(t("Подбора ещё не было", "No strategy test has been run yet"), false);
        };
        let ranked = rank(&last.results, None);
        let when = last.time().map_or(last.when.clone(), |d| d.ru()[..16].to_string());
        self.results = Some(Results {
            chosen: ranked.iter().find(|r| r.works() && self.strategies.contains(&r.name)).map(|r| r.name.clone()),
            ranked, past, old: Some(when), report: None, partial: false, via_vpn: false, back: None,
        });
    }

    /// Окно открыли: показать подбор, который закончился без него.
    pub fn window_opened(&mut self) {
        self.window = true;
        if std::mem::take(&mut self.unseen_pick) {
            self.show_last_pick();
        }
    }

    /// Окно закрыли: несделанный выбор — это отмена.
    pub fn window_closed(&mut self) {
        (self.setup, self.editor, self.prompt) = (None, None, None);
        self.window = false;
        self.steps = None;
        self.drop_dialog();
        self.dismiss_results();
    }

    pub fn choose_result(&mut self, i: usize) {
        let Some(r) = &mut self.results else { return };
        if let Some(p) = r.ranked.get(i).filter(|p| p.works() && self.strategies.contains(&p.name)) {
            r.chosen = Some(p.name.clone());
        }
    }

    /// Закрыть таблицу и вернуть то, что работало до подбора.
    pub fn dismiss_results(&mut self) {
        if let Some(back) = self.results.take().and_then(|r| r.back) {
            self.go_back(back);
        }
    }

    pub fn apply_result(&mut self) {
        let Some(name) = self.results.as_ref().and_then(|r| r.chosen.clone()) else { return };
        self.results = None;
        if !self.busy() {
            self.apply(name);
        }
    }

    /// Включить стратегию, выбранную по итогам подбора.
    fn apply(&mut self, name: String) {
        if name != self.selected {
            let old = std::mem::replace(&mut self.selected, name.clone());
            self.save("PrevStrategy", &old);
            self.log(format!("{}{old} → {name}", t("Стратегия сменена: ", "Strategy changed: ")));
        }
        self.save("Strategy", &name);
        self.start(OnFail::Show);
        self.say(format!("{}{name}{}", t("Применена стратегия «", "Applied strategy “"), t("»", "”")), false);
    }

    // ---------- страница «Стратегии» ----------

    pub fn strategy_lines(&mut self, now: Dt) -> Vec<StrategyLine> {
        let by = self.month(now);
        let runs = load_history(&self.history());
        let fav = self.favorites();
        let line = |name: &String| StrategyLine {
            favorite: fav.contains(name),
            current: *name == self.selected,
            month: match by.iter().find(|s| s.name == *name).and_then(|s| Some((s.yt_pct()?.min(s.dc_pct().unwrap_or(100.0)), s.on_sec))) {
                Some((pct, sec)) => {
                    let tone = if pct >= 95.0 { Tone::Good } else if pct >= 70.0 { Tone::Warn } else { Tone::Danger };
                    cell(format!("{}%  ·  {}", pct.floor(), hours(sec)), tone)
                }
                None => cell("—", Tone::Muted),
            },
            last: runs
                .iter()
                .rev()
                .find_map(|run| Some((run, run.results.iter().find(|r| r.name == *name)?)))
                .map_or("—".into(), |(run, r)| {
                    let day = run.time().map_or(String::new(), |d| format!("  ·  {}", &d.ru()[..5]));
                    let what = match (r.failed, r.is_new()) {
                        (true, _) => t("не запустилась", "failed").into(),
                        _ if !r.works() => t("не помогла", "didn't help").into(),
                        (_, true) => format!("{}/{}", r.ok, r.total),
                        _ => format!("{}/{}", r.yt_ok + r.dc_ok, pick::OLD_EACH * 2),
                    };
                    what + &day
                }),
            note: self.prefs.get_or(&format!("Note:{name}"), ""),
            name: name.clone(),
        };
        self.strategies.iter().map(line).collect()
    }

    pub fn flip_favorite(&mut self, i: usize) {
        let Some(name) = self.strategies.get(i).cloned() else { return };
        // незнакомые имена остаются: стратегия могла временно пропасть при обновлении zapret
        let mut all = split(&self.prefs.get_or("Favorites", ""), '|');
        let before = all.len();
        all.retain(|f| *f != name);
        if all.len() == before {
            all.push(name);
        }
        self.save("Favorites", &all.join("|"));
        self.pages_rev += 1;
    }

    pub fn set_note(&mut self, i: usize, text: &str) {
        let Some(name) = self.strategies.get(i).cloned() else { return };
        let key = format!("Note:{name}");
        if self.prefs.get_or(&key, "") != text.trim() {
            self.save(&key, text.trim());
            self.pages_rev += 1;
        }
    }

    // ---------- журнал ----------

    /// Сведения о системе, которые добавляются к скопированному журналу.
    pub fn journal_header(&self) -> String {
        let on_off = |on: bool| if on { t("включён", "on") } else { t("выключен", "off") };
        format!(
            "ZapretGUI v{}  ·  zapret v{}  ·  {}\r\n{}{}{}{}{}{}{}  ·  IPSet: {}{}{}",
            env!("CARGO_PKG_VERSION"),
            self.z.version(),
            flow_test::windows_name(),
            t("Обход: ", "Bypass: "),
            on_off(self.running),
            t("  ·  стратегия: ", "  ·  strategy: "),
            self.active.as_ref().unwrap_or(&self.selected),
            if self.service { t(" (служба)", " (service)") } else { "" },
            t("  ·  игровой фильтр: ", "  ·  game filter: "),
            game_label(self.z.game().mode),
            ipset_label(self.z.ipset_mode()),
            t("  ·  сторож: ", "  ·  watchdog: "),
            on_off(self.watchdog()),
        )
    }
}

fn hours(sec: f64) -> String {
    if sec < 3600.0 {
        format!("{}{}", (sec / 60.0).round().max(1.0), t(" мин", " min"))
    } else {
        format!("{}{}", (sec / 3600.0).round(), t(" ч", " h"))
    }
}
