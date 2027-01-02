//! Обслуживание: обновления программы и zapret, резервная копия, переносной режим, «Удалить всё» — и вопросы перед ними.
use super::*;
use crate::tf;
use crate::update::{Release, Sum, Updated, major, newer};
use crate::{backup, update};
use std::path::{Path, PathBuf};

/// Долгая работа, на время которой программа занята.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    App(Release),
    /// Что включить после обновления: стратегия и «службой».
    Zapret(Release, Option<(String, bool)>),
    /// Скачать пропавшие файлы zapret; true — согласны без контрольной суммы.
    Restore(bool),
    Remove,
}

impl Job {
    fn title(&self) -> &'static str {
        match self {
            Job::App(_) => t("Обновляю ZapretGUI…", "Updating ZapretGUI…"),
            Job::Zapret(..) => t("Обновляю zapret…", "Updating zapret…"),
            Job::Restore(_) => t("Скачиваю файлы zapret…", "Restoring zapret files…"),
            Job::Remove => t("Удаление…", "Removing…"),
        }
    }
}

/// Чем закончилась работа.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JobDone {
    pub zapret: Updated,
    /// GitHub не дал контрольную сумму — нужно согласие.
    pub no_sum: bool,
    /// Какие файлы есть в скачанном релизе zapret, строчными буквами.
    pub release: Vec<String>,
    /// Какие ярлыки «Удалить всё» убрать не смогло.
    pub left: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    App,
    Zapret,
}

/// Окно с вопросом или сообщением. Последняя кнопка — главная, первая — отказ.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dialog {
    pub title: String,
    pub text: String,
    pub buttons: Vec<&'static str>,
    /// Главное действие нельзя отменить: Enter его не нажимает.
    pub danger: bool,
    about: About,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum About {
    Info,
    /// Помощник «Обход мешает игре или программе?».
    Game(super::game::Ask),
    /// Новые стратегии — предложить их проверить.
    News(Vec<String>),
    Update(Target, Release),
    Restore(bool),
    Rollback(String),
    /// Прошлая версия zapret.
    ZapretBack(Release),
    /// Второй вопрос: старая версия не умеет работать с zapret 2.
    RollbackAnyway,
    Import(PathBuf),
    Restart,
    CleanOld(PathBuf, usize),
    Portable(bool),
    Remove,
    RemoveSure,
    /// Всё удалено, осталось закрыть программу.
    Removed,
    Shortcuts,
    ClearStats,
    Autostart,
}

/// Обновления и вопросы.
#[derive(Default)]
pub(super) struct Upkeep {
    dialogs: std::collections::VecDeque<Dialog>,
    pub(super) new_zapret: Option<String>,
    pub(super) new_app: Option<Release>,
    looking: bool,
    looked_at: Option<Dt>,
    zapret_tried: bool,
    /// Какой zapret стоял до начатого обновления и не возврат ли это на прошлую версию.
    zapret_was: Option<String>,
    going_back: bool,
    /// Прошлая версия программы, к которой можно вернуться.
    pub(super) prev_app: Option<String>,
    /// Файлы пропали, и обход не включился: когда они вернутся, включить его.
    start_after: bool,
    /// Пропавшие файлы, которых нет и в релизе: скачивать их снова незачем.
    absent: Vec<String>,
}

fn no_sum_text() -> &'static str {
    t("\n\nВнимание: на GitHub нет контрольной суммы этого файла, поэтому проверить, что он скачался без подмены, не получится.", "\n\nWarning: GitHub has no checksum for this file, so there is no way to check that the download was not tampered with.")
}

fn no_sum(r: &Release) -> &'static str {
    if r.sum == Sum::None { no_sum_text() } else { "" }
}

impl Control {
    // ---------- окна с вопросами ----------

    pub fn dialog(&self) -> Option<&Dialog> {
        if self.busy() { None } else { self.upkeep.dialogs.front() }
    }

    pub(super) fn ask_dialog(&mut self, title: &str, text: String, buttons: &[&'static str], about: About) {
        let danger = matches!(about, About::Remove | About::RemoveSure | About::ClearStats);
        let d = Dialog { title: title.into(), text, buttons: buttons.to_vec(), danger, about };
        if !self.upkeep.dialogs.contains(&d) {
            self.upkeep.dialogs.push_back(d);
        }
    }

    /// Окно закрыли: показанный вопрос — это отказ, непоказанные сообщения подождут.
    pub(super) fn drop_dialog(&mut self) {
        if self.helping() {
            // человек проверяет игру или программу: вопрос подождёт
            let text = t("Проверьте, стало ли лучше, и откройте ZapretGUI: он ждёт ответа.", "Check whether it got better and open ZapretGUI: it is waiting for your answer.");
            return self.notify(Notice::Info, t("Помощник ждёт", "The helper is waiting"), text);
        }
        if self.dialog().is_some() && self.upkeep.dialogs.pop_front().is_some_and(|d| d.about == About::Removed) {
            self.out.push(Effect::Exit(false));
        }
    }

    /// Проверка игры сорвалась: её вопрос больше не нужен.
    pub(super) fn drop_help_dialog(&mut self) {
        self.upkeep.dialogs.retain(|d| !matches!(d.about, About::Game(_)));
    }

    /// Нажата кнопка с этим номером.
    pub fn answer(&mut self, now: Dt, i: usize) {
        let Some(d) = self.dialog() else { return };
        if matches!(d.about, About::Restore(_)) && i == 1 && d.buttons.len() == 3 {
            // вопрос остаётся: сначала исключение в антивирусе, потом скачивать
            return self.out.push(Effect::Copy(self.z.root.display().to_string(), t("Путь к папке zapret скопирован", "The zapret folder path is copied")));
        }
        let Some(d) = self.upkeep.dialogs.pop_front() else { return };
        if d.about == About::Removed {
            return self.out.push(Effect::Exit(false));
        }
        if let About::Game(ask) = d.about {
            return self.game_answer(now, ask, i);
        }
        if i == 0 || i >= d.buttons.len() {
            return;
        }
        match d.about {
            About::Info | About::Removed | About::Game(_) => {}
            About::News(new) => {
                self.open_setup(now);
                if let Some(s) = &mut self.setup {
                    s.on = self.strategies.iter().map(|n| new.contains(n)).collect();
                    s.details = true; // видно, какие именно
                }
            }
            About::Update(Target::App, r) => self.job(Job::App(r)),
            About::Update(Target::Zapret, r) => self.update_zapret(r),
            About::ZapretBack(r) => self.update_zapret(r),
            About::Restore(blind) => self.job(Job::Restore(blind)),
            About::Rollback(prev) => {
                if major(&prev) < 3 && (self.z.is_v2() || self.z.has_ws()) {
                    let text = tf!("ZapretGUI v{prev} не умеет работать с zapret 2 (у вас zapret v{}): после возврата обход не включится.\n\nВозвращайтесь, только если вернёте и старый zapret 1.x.", "ZapretGUI v{prev} cannot work with zapret 2 (you have zapret v{}): the bypass won't turn on after the rollback.\n\nGo back only if you also restore the old zapret 1.x.",
                        self.z.version()
                    );
                    return self.ask_dialog(t("Прошлая версия", "Previous version"), text, &[t("Отмена", "Cancel"), t("Всё равно вернуть", "Roll back anyway")], About::RollbackAnyway);
                }
                self.out.push(Effect::Rollback);
            }
            About::RollbackAnyway => self.out.push(Effect::Rollback),
            About::Import(file) => self.import(now, &file),
            About::Restart => self.restart(),
            About::CleanOld(dir, n) => self.out.push(Effect::Recycle(dir, n)),
            About::Portable(on) => self.set_portable(on),
            About::Remove => self.ask_dialog(t("Удалить всё", "Remove everything"), t("Точно? Настройки программы вернуть будет нельзя.", "Are you sure? The app settings cannot be restored.").into(), &[t("Отмена", "Cancel"), t("Удалить", "Remove")], About::RemoveSure),
            About::RemoveSure => self.job(Job::Remove),
            About::Shortcuts => self.out.push(Effect::Shortcuts),
            About::Autostart if !self.tile_on(Tile::Autostart) => self.flip(Tile::Autostart),
            About::Autostart => {}
            About::ClearStats => match self.stats.clear() {
                Ok(()) => self.log(t("Статистика очищена", "Statistics cleared")),
                Err(e) => self.say(tf!("Не получилось очистить: {e}", "Could not clear: {e}"), true),
            },
        }
    }

    // ---------- долгая работа ----------

    fn job(&mut self, job: Job) {
        if self.busy() {
            return;
        }
        // программа обновляется при работающем обходе, и сторож должен его помнить
        if matches!(job, Job::Zapret(..) | Job::Remove) {
            self.begin(Op::Job(job.clone()));
        } else {
            self.op = Some(Op::Job(job.clone()));
        }
        self.out.push(Effect::Job(job));
    }

    pub(super) fn job_headline(&self, job: &Job) -> &'static str {
        if self.upkeep.going_back && matches!(job, Job::Zapret(..)) { t("Возвращаю прошлый zapret…", "Going back to the previous zapret…") } else { job.title() }
    }

    /// Идёт работа, которую при выходе можно прервать.
    pub fn is_job(&self) -> bool {
        matches!(self.op, Some(Op::Job(_)))
    }

    pub fn job_done(&mut self, now: Dt, r: JobDone, seen: &Seen) {
        let Some(Op::Job(job)) = self.op.take_if(|op| matches!(op, Op::Job(_))) else { return };
        self.epoch += 1;
        let title = self.job_headline(&job).trim_end_matches('…').to_string();
        if let Some(e) = &r.zapret.error {
            self.log(format!("{}{title}): {e}", t("Ошибка (", "Error (")));
        }
        if let Some(e) = &r.zapret.not_started {
            self.log(format!("{}{title}): {}{e}", t("Ошибка (", "Error ("), t("обход не включился обратно: ", "the bypass did not turn back on: ")));
        }
        match job {
            Job::App(rel) if r.zapret.error.is_none() => {
                let sum = if rel.sum == Sum::None { t(" (в релизе нет контрольной суммы)", " (no checksum in the release)") } else { t(" (контрольная сумма совпала)", " (checksum verified)") };
                self.log(format!("{}{} → v{}{sum}", t("ZapretGUI обновлён: v", "ZapretGUI updated: v"), env!("CARGO_PKG_VERSION"), rel.version));
                self.out.push(Effect::Exit(true));
            }
            Job::Zapret(_, on) => self.zapret_updated(now, &r.zapret, on),
            Job::Restore(false) if r.no_sum => {
                self.ask_dialog(t("Файлы zapret", "zapret files"), format!("{}{}", t("Скачать файлы без проверки?", "Download the files without a check?"), no_sum_text()), &[t("Отмена", "Cancel"), t("Скачать", "Download")], About::Restore(true));
            }
            Job::Restore(_) if r.zapret.error.is_none() => self.restored(&r.release),
            Job::Remove if r.zapret.error.is_none() => {
                self.log(t(
                    "«Удалить всё»: служба, задачи, ярлыки и настройки ZapretGUI удалены",
                    "“Remove everything”: service, tasks, shortcuts and settings removed",
                ));
                self.prefs.wipe();
                if r.left.is_empty() || !self.window {
                    self.out.push(Effect::Exit(false));
                } else {
                    let text = tf!("Служба, задачи и настройки ZapretGUI удалены, а эти ярлыки Windows удалить не дала:\n•  {}\n\nУдалите их сами. Программа сейчас закроется.", "The service, tasks and ZapretGUI settings are removed, but Windows did not let these shortcuts be deleted:\n•  {}\n\nDelete them yourself. The app will close now.",
                        r.left.join("\n•  ")
                    );
                    self.ask_dialog(t("Удалить всё", "Remove everything"), text, &[t("Понятно", "Got it")], About::Removed);
                }
            }
            _ => {}
        }
        self.refresh(seen);
        if let Some(e) = r.zapret.error.filter(|_| !r.no_sum) {
            self.out.push(Effect::Failed(title, e)); // важнее показать, почему не обновилось
        } else if let Some(e) = r.zapret.not_started {
            let v = self.z.version();
            let what = if self.prev_zapret().is_some() {
                t(
                    "Попробуйте другую стратегию или верните прошлый zapret: «Настройки» → «Обслуживание».",
                    "Try another strategy or go back to the previous zapret: Settings → Maintenance.",
                )
            } else {
                t("Попробуйте другую стратегию.", "Try another strategy.")
            };
            let text = tf!("Сейчас стоит zapret v{v}, но обход с ним не включился. {what}\n\n{e}", "zapret v{v} is installed now, but the bypass did not turn on with it. {what}\n\n{e}");
            self.out.push(Effect::NotStarted(t("Включение обхода", "Turning the bypass on").into(), text));
        }
    }

    fn keep_selected(&mut self) {
        if !self.is_active() && let Some(back) = self.lost.take_if(|s| self.strategies.contains(s)) {
            self.selected = back; // пропавшая вернулась
            self.banners.remove(&LOST);
        } else if !self.strategies.contains(&self.selected) {
            let other = self.strategies.iter().find(|s| *s == "general").or(self.strategies.first()).cloned().unwrap_or_default();
            let old = std::mem::replace(&mut self.selected, other);
            if !old.is_empty() && !self.strategies.is_empty() {
                self.lost = Some(old);
                self.tell_lost(!self.window);
            }
        }
    }

    // ---------- статистика ----------

    /// Сколько дней хранить записи.
    pub fn stats_keep(&self) -> i64 {
        self.prefs.get_or("StatsKeep", "30").parse().ok().filter(|d| [7, 30, 90].contains(d)).unwrap_or(30)
    }

    pub fn keep_stats(&mut self, days: i64) {
        if [7, 30, 90].contains(&days) && days != self.stats_keep() {
            self.save("StatsKeep", &days.to_string());
            self.log(tf!("Статистика хранится {days} дней", "Statistics kept for {days} days"));
        }
    }

    pub fn ask_clear_stats(&mut self) {
        let text = t("Удалить всю статистику? Это нельзя отменить.", "Delete all statistics? This can't be undone.");
        self.ask_dialog(t("Статистика", "Statistics"), text.into(), &[t("Отмена", "Cancel"), t("Удалить", "Delete")], About::ClearStats);
    }

    // ---------- обновления ----------

    /// Новая версия zapret, если она вышла.
    pub fn new_zapret(&self) -> Option<&str> {
        self.upkeep.new_zapret.as_deref()
    }

    /// Щелчок по версии внизу меню.
    pub fn press_version(&mut self) {
        if self.upkeep.new_zapret.is_some() {
            self.find_release(Target::Zapret, false);
        }
    }

    /// Раз в сутки, начиная с запуска, если проверка включена.
    pub(super) fn look_for_updates(&mut self, now: Dt) {
        let recent = self.upkeep.looked_at.is_some_and(|at| (0.0..86400.0).contains(&now.since(at)));
        if !recent && self.z.updates_enabled() {
            self.upkeep.looked_at = Some(now);
            self.out.push(Effect::CheckUpdates);
        }
    }

    /// Что вышло; None — не узнали.
    pub fn updates_seen(&mut self, zapret: Option<String>, app: Option<Release>) {
        // с этой версии человек сам вернулся на прошлую: не предлагать её снова, пока не выйдет следующая
        let skip = self.prefs.get_or("ZapretSkip", "");
        self.upkeep.new_zapret = zapret.filter(|v| newer(v, &self.z.version()) && *v != skip);
        self.upkeep.new_app = app.filter(|r| newer(&r.version, env!("CARGO_PKG_VERSION")));
        if let Some(r) = self.upkeep.new_app.clone().filter(|_| self.prefs.flag("GuiAutoUpdate", false) && !self.busy() && !self.helping()) {
            if r.sum != Sum::None {
                self.log(format!("{}{}", t("Автообновление ZapretGUI до v", "Auto-updating ZapretGUI to v"), r.version));
                return self.job(Job::App(r));
            }
            self.log(t("Автообновление ZapretGUI отложено: в релизе нет контрольной суммы", "ZapretGUI auto-update postponed: no checksum in the release"));
        }
        if let Some(v) = self.upkeep.new_zapret.clone() {
            if self.prefs.flag("ZapretAutoUpdate", false) && !self.busy() && !self.helping() && !self.upkeep.zapret_tried {
                self.upkeep.zapret_tried = true;
                self.log(format!("{}{v}", t("Автообновление zapret до v", "Auto-updating zapret to v")));
                self.find_release(Target::Zapret, true);
            } else if self.prefs.get_or("ZapretNotified", "") != v {
                self.save("ZapretNotified", &v);
                if !self.window {
                    let title = format!("{}{v}{}", t("Вышла zapret v", "zapret v"), t("", " is out"));
                    self.notify(Notice::Info, title, t("Откройте программу, чтобы обновить", "Open the app to update"));
                }
            }
        }
        self.update_banner();
    }

    fn update_banner(&mut self) {
        let (text, target) = match (&self.upkeep.new_app, &self.upkeep.new_zapret) {
            (Some(r), _) => (format!("{}{}{}", t("Вышла ZapretGUI v", "ZapretGUI v"), r.version, t("", " is out")), Target::App),
            (_, Some(v)) => (format!("{}{v}{}", t("Вышла zapret v", "zapret v"), t("", " is out")), Target::Zapret),
            _ => return drop(self.banners.remove(&UPDATE)),
        };
        self.banner(UPDATE, text, Some(BannerAction::Update(target)), Tone::Accent);
    }

    /// quiet — автообновление: без вопроса.
    pub fn find_release(&mut self, target: Target, quiet: bool) {
        if self.busy() || self.upkeep.looking {
            return;
        }
        self.upkeep.looking = true;
        let text = t("Проверяю обновления…", "Checking for updates…");
        if target == Target::Zapret {
            self.update_step(text.into(), "");
        }
        if !quiet {
            self.say(text, false);
        }
        self.out.push(Effect::FindRelease(target, quiet));
    }

    pub fn release_found(&mut self, target: Target, quiet: bool, r: Result<Release, String>) {
        self.upkeep.looking = false;
        let r = match r {
            Ok(r) => r,
            Err(e) => {
                let text = format!("{}{e}", t("Не удалось проверить обновления: ", "Update check failed: "));
                if target == Target::Zapret {
                    self.update_step(text.clone(), t("Повторить", "Retry"));
                }
                return if quiet { self.log(text) } else { self.say(text, true) };
            }
        };
        let local = if target == Target::App { env!("CARGO_PKG_VERSION").to_string() } else { self.z.version() };
        let new = newer(&r.version, &local);
        match target {
            Target::App => self.upkeep.new_app = new.then(|| r.clone()),
            Target::Zapret => self.upkeep.new_zapret = new.then(|| r.version.clone()),
        }
        self.update_banner();
        let latest = format!("{}{local}", t("Установлена последняя версия: v", "Latest version installed: v"));
        if target == Target::Zapret {
            if new {
                self.update_step(tf!("Вышла v{}: в новых версиях появляются новые стратегии.", "v{} is out: new versions bring new strategies.", r.version), t("Обновить", "Update"));
            } else {
                self.update_step(latest.clone(), "");
            }
        }
        if !new {
            if !quiet {
                self.say(latest, false);
            }
            return;
        }
        if self.busy() {
            return; // пока искали, началось что-то другое; строка с кнопкой «Обновить» осталась
        }
        if quiet {
            if r.sum == Sum::None {
                return self.log(t("Автообновление zapret отложено: GitHub не дал контрольную сумму", "zapret auto-update postponed: GitHub gave no checksum"));
            }
            return self.update_zapret(r);
        }
        let v = &r.version;
        let (title, text) = match target {
            Target::App => (
                t("Обновление программы", "App update"),
                tf!("Обновить ZapretGUI с v{local} до v{v}?\n\nПрограмма перезапустится. Обход продолжит работать, настройки сохранятся.{}", "Update ZapretGUI from v{local} to v{v}?\n\nThe app will restart. The bypass keeps running, settings are kept.{}", no_sum(&r)),
            ),
            Target::Zapret => (
                t("Обновление zapret", "zapret update"),
                tf!("Обновить zapret с v{local} до v{v}?\n\nОбход ненадолго выключится. Ваши списки, настройки и fake-файлы сохранятся. \
                     Стратегии, которых нет в новой версии, будут перенесены в папку old-strategies.{}", "Update zapret from v{local} to v{v}?\n\nThe bypass turns off for a moment. Your lists, settings and fake files are kept. Strategies missing from the new version move to the old-strategies folder.{}",
                    no_sum(&r)
                ),
            ),
        };
        self.ask_dialog(title, text, &[t("Отмена", "Cancel"), t("Обновить", "Update")], About::Update(target, r));
    }

    fn update_zapret(&mut self, r: Release) {
        let on = self.is_active().then(|| (self.active.clone().unwrap_or_else(|| self.selected.clone()), self.service));
        self.upkeep.zapret_was = update::same_version(&self.z);
        self.upkeep.going_back = newer(&self.z.version(), &r.version);
        self.job(Job::Zapret(r, on));
    }

    fn zapret_updated(&mut self, now: Dt, r: &Updated, on: Option<(String, bool)>) {
        let (back, was) = (std::mem::take(&mut self.upkeep.going_back), self.upkeep.zapret_was.take().unwrap_or_default());
        self.z.refresh();
        self.strategies = self.z.strategies();
        self.keep_selected();
        if let Some((name, pid)) = &r.started {
            self.save("RunPid", &pid.unwrap_or(0).to_string());
            self.save("RunStrategy", name);
            self.just_started = true;
        }
        // не запустился — поднимет сторож
        self.guard.expected = on.is_some();
        self.check_at = Some(now.add_secs(6));
        self.pages_rev += 1;
        if r.error.is_some() {
            return;
        }
        self.upkeep.new_zapret = None;
        self.upkeep.absent.clear();
        self.update_banner();
        let v = self.z.version();
        self.save("ZapretPrev", if back { "" } else { &was });
        self.save("ZapretSkip", if back { &was } else { "" });
        let text = if back { tf!("Возвращён zapret v{v}", "Went back to zapret v{v}") } else { tf!("zapret обновлён до v{v}", "zapret updated to v{v}") };
        if back {
            self.save("ZapretAutoUpdate", "0");
        }
        self.log(&text);
        self.update_step(text.clone() + t(". Повторите подбор.", ". Test again."), "");
        self.say(text, false);
        if !r.moved.is_empty() {
            self.log(format!(
                "{}{}",
                t("Свои стратегии для другой версии zapret перенесены в old-strategies: ", "Own strategies for another zapret version moved to old-strategies: "),
                r.moved.join(", ")
            ));
            let text = if back {
                tf!("Свои стратегии были написаны для zapret 2 и в v{v} не запустятся:\n\n•  {}\n\nОни перенесены в папку old-strategies.", "Your own strategies were written for zapret 2 and won't start in v{v}:\n\n•  {}\n\nThey were moved to the old-strategies folder.",
                    r.moved.join("\n•  ")
                )
            } else {
                tf!("Свои стратегии были написаны для старого zapret 1.x и в zapret 2 не запустятся:\n\n•  {}\n\n\
                     Они перенесены в папку old-strategies. Сделайте новые на основе стратегий zapret 2.", "Your own strategies were written for the old zapret 1.x and won't start in zapret 2:\n\n•  {}\n\nThey were moved to the old-strategies folder. Make new ones from the zapret 2 strategies.",
                    r.moved.join("\n•  ")
                )
            };
            self.ask_dialog(if back { t("Прошлый zapret", "Previous zapret") } else { t("Обновление zapret", "zapret update") }, text, &[t("Понятно", "Got it")], About::Info);
        }
        self.strategy_news();
    }

    /// Сравнивает стратегии с прошлым запуском: zapret могли обновить и без программы.
    pub fn strategy_news(&mut self) {
        let (now, v) = (self.strategies.clone(), self.z.version());
        let (known, old_v) = (self.prefs.get("KnownStrategies"), self.prefs.get_or("KnownZapretVersion", ""));
        if known.as_deref() != Some(&now.join("|")) {
            self.save("KnownStrategies", &now.join("|"));
        }
        if old_v != v {
            self.save("KnownZapretVersion", &v);
        }
        let Some(known) = known.filter(|_| old_v != v) else { return }; // первый запуск или свои .bat
        let known = split(&known, '|');
        let added: Vec<String> = now.iter().filter(|s| !known.contains(s)).cloned().collect();
        let gone: Vec<String> = known.into_iter().filter(|s| !now.contains(s)).collect();
        if added.is_empty() && gone.is_empty() {
            return;
        }
        self.log(format!(
            "zapret v{old_v} → v{v}{}{}{}{}",
            t(": новых стратегий ", ": new strategies "),
            added.len(),
            t(", убрано ", ", removed "),
            gone.len()
        ));
        let list = |title: &str, all: &[String]| {
            let more = if all.len() > 12 { tf!("\nи ещё {}", "\nand {} more", all.len() - 12) } else { String::new() };
            if all.is_empty() { String::new() } else { format!("\n\n{title}: {}\n•  {}{more}", all.len(), all[..all.len().min(12)].join("\n•  ")) }
        };
        let was = if old_v.is_empty() { t("Список стратегий изменился.", "The list of strategies has changed.").into() } else { tf!("Была v{old_v}. Вот что изменилось в стратегиях.", "It was v{old_v}. Here is what changed in the strategies.") };
        let kept = if gone.is_empty() || old_v.is_empty() || !self.z.root.join("old-strategies").join(format!("v{old_v}")).is_dir() {
            String::new()
        } else {
            tf!("\n\nУбранные не удалены — они в папке old-strategies\\v{old_v}", "\n\nRemoved ones are not deleted — they are in old-strategies\\v{old_v}")
        };
        let mine = match &self.lost {
            Some(s) if gone.contains(s) => tf!("Вашей стратегии «{s}» больше нет, сейчас выбрана «{}». Подберите новую.\n\n", "Your strategy “{s}” is gone, “{}” is selected now. Find a new one.\n\n", self.selected),
            _ => String::new(),
        };
        let text = format!("{mine}{was}{}{}{kept}", list(t("Новые", "New"), &added), list(t("Убраны", "Removed"), &gone));
        let buttons: &[_] = if added.is_empty() { &[t("Понятно", "Got it")] } else { &[t("Закрыть", "Close"), t("Проверить новые", "Test the new ones")] };
        self.ask_dialog(&tf!("Что нового в zapret v{v}", "What's new in zapret v{v}"), text, buttons, About::News(added));
    }

    /// Программу обновили? Ответ — нужно ли показать, что в ней нового.
    pub fn app_updated(&mut self) -> bool {
        let now = env!("CARGO_PKG_VERSION");
        let last = self.prefs.get("LastVersion");
        if last.as_deref() != Some(now) {
            self.save("LastVersion", now);
        }
        last.is_some_and(|l| newer(now, &l))
    }

    pub fn app_news(&mut self, markdown: &str) {
        // описание релиза: сначала по-русски, после черты — по-английски
        let english = markdown.split_once("\n---").map(|(_, en)| en).filter(|_| crate::lang::is_en());
        let text = plain_notes(english.unwrap_or(markdown));
        if !text.is_empty() {
            self.ask_dialog(&tf!("Что нового в ZapretGUI v{}", "What's new in ZapretGUI v{}", env!("CARGO_PKG_VERSION")), text, &[t("Понятно", "Got it")], About::Info);
        }
    }

    // ---------- прошлая версия, файлы, ярлыки ----------

    pub fn prev_seen(&mut self, prev: Option<String>) {
        self.upkeep.prev_app = prev;
    }

    pub(super) fn ask_rollback(&mut self) {
        let Some(prev) = self.upkeep.prev_app.clone() else {
            return self.say(t("Прошлая версия не сохранена — она появится после следующего обновления", "No previous version saved — it appears after the next update"), false);
        };
        let text = tf!("Вернуть ZapretGUI v{prev} вместо v{}?\n\nПрограмма перезапустится, обход продолжит работать. \
             Автообновление программы выключится, чтобы она не обновилась снова.", "Go back to ZapretGUI v{prev} from v{}?\n\nThe app will restart, the bypass keeps running. App auto-update turns off so that it doesn't update again.",
            env!("CARGO_PKG_VERSION")
        );
        self.ask_dialog(t("Прошлая версия", "Previous version"), text, &[t("Отмена", "Cancel"), t("Вернуть", "Roll back")], About::Rollback(prev));
    }

    /// Какой zapret стоял до последнего обновления.
    fn prev_zapret(&self) -> Option<String> {
        self.prefs.get("ZapretPrev").filter(|v| !v.is_empty() && newer(&self.z.version(), v))
    }

    fn find_past(&mut self) {
        let Some(v) = self.prev_zapret() else {
            return self.say(t("Прошлая версия zapret неизвестна — она запомнится при следующем обновлении", "The previous zapret version is unknown — it will be remembered at the next update"), false);
        };
        if !self.upkeep.looking {
            self.upkeep.looking = true;
            self.say(tf!("Ищу zapret v{v} на GitHub…", "Looking for zapret v{v} on GitHub…"), false);
            self.out.push(Effect::FindPast(v));
        }
    }

    pub fn past_found(&mut self, r: Result<Release, String>) {
        self.upkeep.looking = false;
        let r = match r {
            Ok(r) => r,
            Err(e) if e == update::NOT_FOUND => return self.say(t("Этой версии zapret на GitHub больше нет", "This zapret version is no longer on GitHub"), true),
            Err(e) => return self.say(format!("{}{e}", t("Не удалось найти прошлую версию: ", "Could not find the previous version: ")), true),
        };
        if self.busy() {
            return;
        }
        let text = tf!("Вернуть zapret v{} вместо v{}?\n\nПрограмма скачает её с GitHub. Обход ненадолго выключится. Ваши списки, настройки и fake-файлы сохранятся. \
             Стратегии, которых там нет, будут перенесены в папку old-strategies.\n\nАвтообновление zapret выключится, чтобы он не обновился снова.{}", "Go back to zapret v{} from v{}?\n\nThe app downloads it from GitHub. The bypass turns off for a moment. Your lists, settings and fake files are kept. Strategies missing there move to the old-strategies folder.\n\nzapret auto-update turns off so that it doesn't update again.{}",
            r.version, self.z.version(), no_sum(&r)
        );
        self.ask_dialog(t("Прошлый zapret", "Previous zapret"), text, &[t("Отмена", "Cancel"), t("Вернуть", "Go back")], About::ZapretBack(r));
    }

    pub fn rolled_back(&mut self, r: Result<(), String>) {
        match r {
            Ok(()) => {
                self.save("GuiAutoUpdate", "0");
                let prev = self.upkeep.prev_app.clone().unwrap_or_default();
                self.log(format!("{}{prev}", t("Возврат на ZapretGUI v", "Rolled back to ZapretGUI v")));
                self.out.push(Effect::Exit(true));
            }
            Err(e) => self.out.push(Effect::Failed(t("Прошлая версия", "Previous version").into(), e)),
        }
    }

    /// Проверяет файлы — и общие, и те, что нужны выбранной стратегии. Текст ответа, если всё на месте.
    pub(super) fn verify_files(&mut self) -> Option<String> {
        let mut list = self.z.missing_for(&self.selected);
        let n = self.z.strategies().len();
        if list.is_empty() && n > 0 {
            let text = format!("{}{n}", t("Все нужные файлы zapret на месте. Стратегий: ", "All required zapret files are in place. Strategies: "));
            self.say(text.clone(), false);
            return Some(text);
        }
        if n == 0 {
            list.push(t("стратегии (.bat)", "strategies (.bat)").into());
        }
        self.ask_restore(t("Не хватает файлов:", "Missing files:"), &list, false);
        None
    }

    /// Пропавшие файлы скачаны и разложены. release — что есть в релизе.
    fn restored(&mut self, release: &[String]) {
        self.z.refresh();
        self.strategies = self.z.strategies();
        self.keep_selected();
        let start = std::mem::take(&mut self.upkeep.start_after);
        let (again, absent): (Vec<_>, Vec<_>) = self.z.missing_for(&self.selected).into_iter().partition(|f| release.contains(&f.to_lowercase()));
        if !again.is_empty() {
            self.log(format!("{}{}", t("Скачанные файлы zapret снова пропали: ", "Downloaded zapret files are gone again: "), again.join(", ")));
            return self.ask_restore(t("Файлы скачались, но снова пропали:", "The files were downloaded but are gone again:"), &again, start);
        }
        if !absent.is_empty() {
            self.log(format!("{}{}", t("В релизе zapret нет файлов: ", "The zapret release has no files: "), absent.join(", ")));
            self.upkeep.absent.clone_from(&absent);
            return self.tell_absent(&absent);
        }
        self.log(t("Файлы zapret восстановлены", "zapret files restored"));
        self.say(t("Файлы zapret восстановлены", "zapret files restored"), false);
        self.files_step(t("Файлы вернулись. Повторите подбор.", "The files are back. Test again.").into());
        if start && !self.running {
            self.start(OnFail::Show);
        }
    }

    /// Этих файлов нет и в релизе: скачивание не поможет.
    fn tell_absent(&mut self, files: &[String]) {
        let text = tf!("Стратегии «{}» нужны файлы, которых нет ни в папке, ни в релизе zapret:\n•  {}\n\nБез них она не включится. Верните файлы в папку zapret сами или выберите другую стратегию.", "The strategy “{}” needs files that are neither in the folder nor in the zapret release:\n•  {}\n\nIt won't turn on without them. Put the files back into the zapret folder yourself or pick another strategy.",
            self.selected, files.join("\n•  ")
        );
        self.ask_dialog(t("Файлы zapret", "zapret files"), text, &[t("Понятно", "Got it")], About::Info);
    }

    /// start — после скачивания включить обход.
    fn ask_restore(&mut self, head: &str, missing: &[String], start: bool) {
        if missing.iter().all(|f| self.upkeep.absent.contains(f)) {
            return self.tell_absent(missing);
        }
        self.upkeep.start_after = start;
        const MAX: usize = 8;
        let list = missing.iter().take(MAX).map(|f| format!("•  {f}")).collect::<Vec<_>>().join("\n");
        let more = if missing.len() > MAX { tf!("\nи ещё {}", "\nand {} more", missing.len() - MAX) } else { String::new() };
        let then = if start { t(" Потом обход включится сам.", " Then the bypass turns on by itself.") } else { "" };
        let text = tf!("{head}\n{list}{more}\n\nЧаще всего их удаляет антивирус. Сначала добавьте в его исключения папку {}, иначе он удалит файлы снова.\n\n\
             Скачать недостающие из релиза zapret на GitHub? Ваши списки и настройки не меняются.{then}", "{head}\n{list}{more}\n\nUsually an antivirus removes them. First add the folder {} to its exclusions, or it will remove the files again.\n\nDownload the missing ones from the zapret release on GitHub? Your lists and settings stay as they are.{then}",
            self.z.root.display()
        );
        let buttons = [t("Отмена", "Cancel"), t("Скопировать путь", "Copy the path"), t("Скачать", "Download")];
        self.ask_dialog(t("Файлы zapret", "zapret files"), text, &buttons, About::Restore(false));
    }

    /// Обход не включился. Не хватает файлов — назвать их и предложить вернуть; false — файлы на месте, дело не в них.
    pub(super) fn lost_files(&mut self, strategy: &str, notify: bool) -> bool {
        let missing = self.z.missing_for(strategy);
        if missing.is_empty() {
            return false;
        }
        self.log(format!("{}{}", t("Не хватает файлов zapret: ", "Missing zapret files: "), missing.join(", ")));
        self.ask_restore(t("Обход не включился: не хватает файлов.", "The bypass did not turn on: files are missing."), &missing, true);
        if notify {
            self.notify(
                Notice::Error,
                t("Обход не включился", "The bypass did not turn on"),
                t("Не хватает файлов zapret — похоже, их удалил антивирус. Откройте программу.", "zapret files are missing — an antivirus probably removed them. Open the app."),
            );
        }
        true
    }

    fn old_dir(&self) -> PathBuf {
        self.z.root.join("old-strategies")
    }

    /// Сколько файлов лежит в old-strategies.
    pub(super) fn old_count(&self) -> usize {
        fn count(dir: &Path) -> usize {
            let all = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
            all.map(|p| if p.is_dir() { count(&p) } else { 1 }).sum()
        }
        count(&self.old_dir())
    }

    pub(super) fn ask_clean_old(&mut self) {
        let (dir, n) = (self.old_dir(), self.old_count());
        if n == 0 {
            return self.say(t("Старых стратегий нет", "There are no old strategies"), false);
        }
        let mut versions: Vec<String> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into()).collect();
        versions.sort();
        let text = tf!("В папке old-strategies лежат файлы от прошлых версий zapret: {n} шт. ({}).\n\nПереместить папку в Корзину? Оттуда её можно вернуть.", "The old-strategies folder holds files from previous zapret versions: {n} ({}).\n\nMove the folder to the Recycle Bin? You can restore it from there.",
            versions.join(", ")
        );
        self.ask_dialog(t("Старые стратегии", "Old strategies"), text, &[t("Отмена", "Cancel"), t("В Корзину", "Move to Bin")], About::CleanOld(dir, n));
    }

    pub fn recycled(&mut self, n: usize, ok: bool) {
        if !ok {
            return self.say(t("Не удалось переместить в Корзину", "Could not move to the Recycle Bin"), true);
        }
        self.log(format!("{}{n})", t("Папка old-strategies перемещена в Корзину (файлов: ", "old-strategies moved to the Recycle Bin (files: ")));
        self.say(t("Старые стратегии перемещены в Корзину", "Old strategies moved to the Recycle Bin"), false);
    }

    /// Программа только что переехала в папку zapret.
    pub fn offer_shortcuts(&mut self) {
        let text = tf!("Программа теперь лежит в папке {}.\n\nСоздать ярлык на рабочем столе и в меню «Пуск»?", "The app now lives in {}.\n\nCreate a shortcut on the desktop and in the Start menu?", self.app_dir.display());
        self.ask_dialog(t("Ярлыки", "Shortcuts"), text, &[t("Не нужно", "No thanks"), t("Создать", "Create")], About::Shortcuts);
    }

    /// Обход включили, и он заработал: один раз спросить, включать ли его вместе с Windows.
    /// Не спрашивает тех, кто уже решил это сам или включает обход вместе с программами.
    pub(super) fn offer_autostart(&mut self) {
        let decided = self.autostart || self.service || self.by_program || !self.programs().is_empty() || self.prefs.get("Autostart").is_some();
        if decided || !self.window || self.tour() || !self.nothing_open() || self.prefs.flag("AutostartAsked", false) {
            return;
        }
        self.save("AutostartAsked", "1");
        let text = t(
            "Обход заработал: YouTube и Discord открываются.\n\nВключать его вместе с Windows? Тогда он будет работать сразу после включения компьютера, даже если программа закрыта.\n\nСейчас обход перезапустится, это несколько секунд. Передумать можно в «Настройках», переключатель «Обход с Windows».",
            "The bypass works: YouTube and Discord open.\n\nTurn it on together with Windows? Then it works right after the computer starts, even if the app is closed.\n\nThe bypass will restart now, it takes a few seconds. You can change this in Settings, the “Bypass with Windows” switch.",
        );
        self.ask_dialog(t("Обход с Windows", "Bypass with Windows"), text.into(), &[t("Не нужно", "No thanks"), t("Включать", "Turn on")], About::Autostart);
    }

    pub fn shortcuts_done(&mut self, r: Result<(), String>) {
        match r {
            Ok(()) => {
                self.log(t("Созданы ярлыки на рабочем столе и в меню «Пуск»", "Shortcuts created on the desktop and in the Start menu"));
                self.say(t("Ярлыки созданы: рабочий стол и «Пуск»", "Shortcuts created: desktop and Start menu"), false);
            }
            Err(e) => self.say(format!("{}{e}", t("Не удалось создать ярлыки: ", "Could not create shortcuts: ")), true),
        }
    }

    // ---------- резервная копия ----------

    pub fn export(&mut self, now: Dt, to: &Path) {
        match backup::export(&self.z, &self.prefs, to, now) {
            Ok(()) => {
                self.log(format!("{}{}", t("Настройки сохранены в файл: ", "Settings saved to: "), to.display()));
                self.say(format!("{}{}", t("Настройки сохранены: ", "Settings saved: "), to.file_name().unwrap_or_default().to_string_lossy()), false);
            }
            Err(e) => self.say(format!("{}{e}", t("Не удалось сохранить: ", "Could not save: ")), true),
        }
    }

    pub fn ask_import(&mut self, file: &Path) {
        match backup::describe(file) {
            Ok(what) => {
                let text = tf!("{what}\nТекущие файлы с этими настройками будут заменены. Перед этим их копия сохранится в\n{}", "{what}\nThe current files with these settings will be replaced. A copy of them is saved first to\n{}",
                    backup::auto_dir(&self.prefs).display()
                );
                self.ask_dialog(t("Загрузить настройки из файла?", "Load settings from the file?"), text, &[t("Отмена", "Cancel"), t("Загрузить", "Load")], About::Import(file.into()));
            }
            Err(e) => self.say(e, true),
        }
    }

    fn import(&mut self, now: Dt, file: &Path) {
        if self.busy() {
            return;
        }
        let r = backup::import(&self.z, &mut self.prefs, file, now);
        match &r {
            Ok(copy) => {
                self.log(format!(
                    "{}{}{}{})",
                    t("Настройки загружены из файла: ", "Settings loaded from: "),
                    file.display(),
                    t(" (прежние сохранены в ", " (previous saved to "),
                    copy.display()
                ));
                self.say(t("Настройки загружены", "Settings loaded"), false);
            }
            Err(e) => {
                self.log(format!("{}{e}", t("Не удалось загрузить: ", "Could not load: ")));
                self.out.push(Effect::Failed(t("Загрузка настроек", "Load settings").into(), e.clone()));
            }
        }
        // часть могла записаться и при ошибке — программа показывает то, что есть на самом деле
        self.strategies = self.z.strategies();
        let before = self.selected.clone();
        self.selected = self.prefs.get_or("Strategy", "");
        self.keep_selected();
        self.pages_rev += 1;
        self.out.extend([Effect::Look, Effect::Hotkey(self.hotkey())]);
        self.reschedule();
        if r.is_ok() && self.is_active() {
            let strategy = if before == self.selected { String::new() } else { tf!("\n\nСтратегия: {before} → {}", "\n\nStrategy: {before} → {}", self.selected) };
            self.ask_dialog(t("Загрузка настроек", "Load settings"), tf!("Перезапустить обход с новыми настройками?{strategy}", "Restart the bypass with the new settings?{strategy}"), &[t("Не сейчас", "Not now"), t("Перезапустить", "Restart")], About::Restart);
        }
    }

    // ---------- переносной режим и «Удалить всё» ----------

    pub(super) fn ask_portable(&mut self) {
        let on = !self.prefs.portable();
        let text = if on {
            t("Настройки будут храниться в файле ZapretGUI.ini рядом с программой. Удобно, если переносите папку на флешке или на другой компьютер.", "Settings will be stored in ZapretGUI.ini next to the app. Handy if you carry the folder on a USB stick or to another PC.")
        } else {
            t("Настройки вернутся в реестр Windows, а ZapretGUI.ini будет переименован, но не удалён.", "Settings go back to the Windows registry, and ZapretGUI.ini is renamed, not deleted.")
        };
        self.ask_dialog(t("Переносной режим", "Portable mode"), text.into(), &[t("Отмена", "Cancel"), if on { t("Включить", "Enable") } else { t("Выключить", "Turn off") }], About::Portable(on));
    }

    fn set_portable(&mut self, on: bool) {
        if on == self.prefs.portable() {
            return;
        }
        let r = if on { self.prefs.to_ini(&self.app_dir) } else { self.prefs.to_registry() };
        if let Err(e) = r {
            return self.out.push(Effect::Failed(t("Переносной режим", "Portable mode").into(), e.to_string()));
        }
        // журнал и статистика теперь пишутся в другом месте
        let dir = self.prefs.data_dir();
        self.journal.path = dir.join("events.log");
        self.stats = StatsFile::new(dir.join("stats.tsv"));
        self.log(if on { t("Переносной режим включён (ZapretGUI.ini)", "Portable mode on (ZapretGUI.ini)") } else { t("Переносной режим выключен", "Portable mode off") });
    }

    pub(super) fn ask_remove(&mut self) {
        let text = t("Будет сделано:\n•  обход выключится, служба zapret и драйвер WinDivert будут удалены;\n\
                    •  уберутся задачи планировщика ZapretGUI: запуск с Windows и подбор по расписанию;\n\
                    •  уберутся ярлыки ZapretGUI на рабочем столе и в меню «Пуск», если их создала программа;\n•  сотрутся все настройки ZapretGUI.\n\n\
                    Папка zapret, ваши списки, журнал и статистика останутся. Программа закроется.", "What will happen:\n•  the bypass turns off, the zapret service and the WinDivert driver are removed;\n•  ZapretGUI scheduled tasks are removed: start with Windows and the scheduled test;\n•  ZapretGUI shortcuts on the desktop and in the Start menu are removed if the app created them;\n•  all ZapretGUI settings are erased.\n\nThe zapret folder, your lists, the log and statistics stay. The app will close.");
        self.ask_dialog(t("Удалить всё", "Remove everything"), text.into(), &[t("Отмена", "Cancel"), t("Продолжить", "Continue")], About::Remove);
    }

    pub(super) fn upkeep_rows(&self, more: bool) -> Vec<Row> {
        let mut v = Vec::new();
        let mut add = |id, name, hint: &str, look| v.push(Row { id, name, hint: hint.into(), look });
        let on = |name: &str| Look::Switch(self.prefs.flag(name, false));
        let version = |now: String, new: Option<&String>| Look::Button(new.map_or(format!("v{now}"), |n| format!("v{now} → v{n}")));
        add(Setting::UpdateZapret, t("Обновить zapret", "Update zapret"), t("скачать новую версию с GitHub", "download the new version from GitHub"), version(self.z.version(), self.upkeep.new_zapret.as_ref()));
        let app = self.upkeep.new_app.as_ref().map(|r| &r.version);
        add(Setting::UpdateApp, t("Обновить ZapretGUI", "Update ZapretGUI"), t("скачать новую версию с GitHub", "download the new version from GitHub"), version(env!("CARGO_PKG_VERSION").into(), app));
        add(Setting::CheckUpdates, t("Проверять обновления", "Check for updates"), t("при запуске и раз в сутки", "at startup and once a day"), Look::Switch(self.z.updates_enabled()));
        add(Setting::AutoZapret, t("Обновлять zapret без вопросов", "Update zapret automatically"), t("обход ненадолго выключится", "the bypass turns off for a moment"), on("ZapretAutoUpdate"));
        add(Setting::AutoApp, t("Обновлять ZapretGUI без вопросов", "Update ZapretGUI automatically"), t("программа перезапустится сама", "the app restarts by itself"), on("GuiAutoUpdate"));
        let prev = self.upkeep.prev_app.as_ref().map_or(t("нет", "none").into(), |p| format!("v{p}"));
        add(Setting::Rollback, t("Вернуть прошлую версию", "Roll back to the previous version"), t("если новая ZapretGUI работает хуже", "if the new ZapretGUI works worse"), Look::Button(prev));
        let prev = self.prev_zapret().map_or(t("нет", "none").into(), |p| format!("v{p}"));
        add(Setting::ZapretBack, t("Вернуть прошлый zapret", "Go back to the previous zapret"), t("если с новым обход работает хуже", "if the bypass works worse with the new one"), Look::Button(prev));
        add(Setting::Export, t("Сохранить настройки в файл", "Save settings to a file"), t("списки, стратегия, вид программы", "lists, strategy, app look"), Look::Button(String::new()));
        add(Setting::Import, t("Загрузить настройки из файла", "Load settings from a file"), t("прежние перед этим сохранятся", "the current ones are saved first"), Look::Button(String::new()));
        add(Setting::Verify, t("Проверить файлы zapret", "Verify zapret files"), t("не удалил ли антивирус winws или драйвер", "did an antivirus remove winws or the driver"), Look::Button(String::new()));
        let row = settings::more_row(t("старые стратегии, ярлыки, переносной режим, удаление", "old strategies, shortcuts, portable mode, removal"), self.more);
        add(row.id, row.name, &row.hint, row.look);
        if !more { return v }
        let old = self.old_count();
        add(Setting::Old, t("Старые стратегии", "Old strategies"), t("остались от прошлых версий zapret", "left from previous zapret versions"), Look::Button(if old == 0 { t("нет", "none").into() } else { tf!("{old} шт.", "{old} files") }));
        add(Setting::Shortcuts, t("Создать ярлыки", "Create shortcuts"), t("на рабочем столе и в меню «Пуск»", "on the desktop and in the Start menu"), Look::Button(String::new()));
        add(Setting::Portable, t("Переносной режим", "Portable mode"), t("настройки в файле рядом с программой", "settings in a file next to the app"), Look::Switch(self.prefs.portable()));
        add(Setting::Remove, t("Удалить всё", "Remove everything"), t("службу, задачи планировщика, ярлыки и настройки", "the service, scheduled tasks, shortcuts and settings"), Look::Button(String::new()));
        v
    }

    pub(super) fn press_upkeep(&mut self, id: Setting) {
        if self.busy() {
            return;
        }
        match id {
            Setting::UpdateZapret => self.find_release(Target::Zapret, false),
            Setting::UpdateApp => self.find_release(Target::App, false),
            Setting::CheckUpdates => {
                let on = !self.z.updates_enabled();
                self.upkeep.looked_at = None;
                if let Err(e) = self.z.set_updates_enabled(on) {
                    self.say(e.to_string(), true);
                }
            }
            Setting::Rollback => self.ask_rollback(),
            Setting::ZapretBack => self.find_past(),
            Setting::Export => self.out.push(Effect::AskExport),
            Setting::Import => self.out.push(Effect::AskImport),
            Setting::Old => self.ask_clean_old(),
            Setting::Shortcuts => self.out.push(Effect::Shortcuts),
            Setting::Portable => self.ask_portable(),
            Setting::Remove => self.ask_remove(),
            _ => {}
        }
    }
}

/// Описание релиза без разметки: заголовки и пункты. Как обновиться и английская часть — не нужны.
pub fn plain_notes(markdown: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut skip = false;
    for raw in markdown.lines().map(str::trim).take_while(|l| *l != "---") {
        let text = raw.replace("**", "").replace('`', "");
        let head = raw.starts_with('#') || raw.len() > 4 && raw.starts_with("**") && raw.ends_with("**");
        let text = if head { text.trim_start_matches(['#', ' ']) } else { &text };
        if head {
            skip = text == t("Установка", "Installation") || text == "Installation";
        }
        if skip || text.is_empty() {
            continue;
        }
        if head && !out.is_empty() {
            out.push(String::new());
        }
        out.push(match text.strip_prefix("- ").or(text.strip_prefix("* ")) {
            Some(item) => format!("•  {item}"),
            None => text.into(),
        });
    }
    out.join("\n")
}

/// Работа, у которой нет своего места в `bypass`: скачать и разложить пропавшие файлы zapret.
pub fn restore(root: &Path, blind: bool, cancelled: update::Cancel) -> JobDone {
    let mut done = JobDone::default();
    let r = update::release_for(&Zapret::new(root)).and_then(|rel| {
        done.no_sum = rel.sum == Sum::None && !blind;
        if done.no_sum {
            return Ok(Vec::new());
        }
        update::copy_missing(&update::prepare(root, &rel, blind, cancelled)?, root)
    });
    match r {
        Ok(files) => done.release = files,
        Err(e) => done.zapret.error = Some(e),
    }
    done
}
