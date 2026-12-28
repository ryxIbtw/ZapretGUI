//! Помощник «Игра сломалась из-за обхода?»: по очереди выключает лишнее, а человек проверяет игру.
//! Прежние настройки записаны до первой перемены, поэтому вернутся, даже если программу закрыли посередине.
use super::upkeep::About;
use super::*;

const SAVED: &str = "GameHelp";
const TITLE: Text = Text("Игра сломалась", "The game is broken");

/// Что выключено на этом шаге.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Try {
    Bypass,
    Game,
    Ipset,
}

/// О чём спрашивает окно.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Begin,
    /// Заработала ли игра.
    Works(Try),
    /// Виновник найден: оставить его выключенным?
    Keep(Try),
    /// Виновата стратегия: подобрать другую?
    Strategy,
}

/// Что проверить дальше и сколько шагов всего.
pub(super) struct GameHelp {
    left: Vec<Try>,
    total: usize,
}

impl Control {
    /// Помощник ждёт, пока человек проверит игру.
    pub(super) fn helping(&self) -> bool {
        self.help.is_some()
    }

    /// То же, но с ответом человеку: обход сейчас переключает помощник, и другие кнопки сбили бы проверку.
    pub(super) fn help_first(&mut self) -> bool {
        if self.helping() {
            let text = t(
                "Идёт проверка «Игра сломалась». Сначала ответьте на вопрос в окне программы",
                "The “game is broken” check is running. First answer the question in the app window",
            );
            self.say(text, true);
        }
        self.helping()
    }

    pub fn game_help(&mut self) {
        if self.busy() || self.helping() {
            return;
        }
        if !self.running {
            let text = t(
                "Обход сейчас выключен, поэтому игре он не мешает.\n\nЕсли она ломается, когда обход включён, включите его и откройте помощника ещё раз.",
                "The bypass is off now, so it can't get in the game's way.\n\nIf the game breaks when the bypass is on, turn it on and open this helper again.",
            );
            return self.ask_dialog(TITLE.get(), text.into(), &[t("Понятно", "Got it")], About::Info);
        }
        let text = t(
            "Проверим, виноват ли обход. Программа по очереди выключит лишнее, а вы каждый раз перезапустите игру и ответите, заработала ли она.\n\nВ конце всё вернётся как было. Пока идёт проверка, YouTube и Discord могут не открываться.",
            "Let's check whether the bypass is to blame. The app turns things off one by one; each time you restart the game and say whether it works.\n\nEverything is put back at the end. YouTube and Discord may not open during the check.",
        );
        self.ask_dialog(TITLE.get(), text.into(), &[t("Отмена", "Cancel"), t("Начать", "Start")], About::Game(Ask::Begin));
    }

    pub(super) fn game_answer(&mut self, now: Dt, ask: Ask, i: usize) {
        match (ask, i) {
            (Ask::Begin, 1) => self.begin_help(),
            (Ask::Begin, _) => {}
            (Ask::Works(_) | Ask::Keep(_), 0) => {
                self.end_help();
                self.say(t("Всё вернулось как было", "Everything is back as it was"), false);
            }
            (Ask::Works(Try::Bypass), 1) => {
                self.log(t("Помощник: игра не работает и без обхода", "Helper: the game fails without the bypass too"));
                self.end_help();
                let text = t(
                    "Игра не работает и без обхода, значит, дело не в нём. Всё вернулось как было.\n\nПроверьте, не идут ли на серверах игры работы, и перезагрузите компьютер.",
                    "The game fails without the bypass too, so the bypass is not to blame. Everything is back as it was.\n\nCheck whether the game servers are under maintenance, and restart the computer.",
                );
                self.ask_dialog(TITLE.get(), text.into(), &[t("Понятно", "Got it")], About::Info);
            }
            // без обхода работает или выключенное не помогло — пробовать дальше
            (Ask::Works(Try::Bypass), _) | (Ask::Works(_), 1) => self.next_try(),
            (Ask::Works(what), _) => {
                let (name, why) = match what {
                    Try::Game => (
                        t("игровой фильтр", "the game filter"),
                        t("Без него обход не трогает порты игр. YouTube и Discord он не нужен.", "Without it the bypass leaves game ports alone. YouTube and Discord don't need it."),
                    ),
                    _ => (
                        "IPSet",
                        t("Без него обход работает только по названиям сайтов. Если какой-то сайт перестанет открываться, включите IPSet снова.", "Without it the bypass works only by site names. If some site stops opening, turn IPSet on again."),
                    ),
                };
                self.log(tf!("Помощник: игре мешает {name}", "Helper: {name} gets in the game's way"));
                let text = tf!("Нашлось: игре мешает {name}.\n\n{why}", "Found it: {name} gets in the game's way.\n\n{why}");
                self.ask_dialog(TITLE.get(), text, &[t("Вернуть как было", "Put it back"), t("Оставить выключенным", "Keep it off")], About::Game(Ask::Keep(what)));
            }
            (Ask::Keep(what), _) => {
                self.help = None;
                self.save(SAVED, "");
                let name = if what == Try::Game { t("игровой фильтр", "the game filter") } else { "IPSet" };
                self.say(tf!("Готово: {name} остался выключенным, остальное как было", "Done: {name} stays off, the rest is as it was"), false);
            }
            (Ask::Strategy, 1) => self.open_setup(now),
            (Ask::Strategy, _) => {}
        }
    }

    fn begin_help(&mut self) {
        if self.busy() || !self.running {
            return;
        }
        let (game, ipset) = (self.z.game().mode, self.z.ipset_mode());
        let mut left = vec![Try::Bypass];
        if game != GameMode::Disabled {
            left.push(Try::Game);
        }
        if ipset != Ipset::None {
            left.push(Try::Ipset);
        }
        self.save(SAVED, &format!("{}|{}", game.name(), ipset.name()));
        self.log(t("Помощник «Игра сломалась» начал проверку", "The “game is broken” helper started"));
        self.help = Some(GameHelp { total: left.len(), left });
        self.next_try();
    }

    fn next_try(&mut self) {
        let Some(h) = &mut self.help else { return };
        if h.left.is_empty() {
            self.log(t("Помощник: игре мешает стратегия", "Helper: the strategy gets in the game's way"));
            self.end_help();
            let text = t(
                "Без обхода игра работает, а с ним нет, даже когда лишнее выключено. Значит, ей мешает сама стратегия. Всё вернулось как было.\n\nПодберите другую стратегию или ставьте обход на паузу на время игры. Некоторые античиты не пускают в игру, пока обход включён: с ними помогает только пауза.",
                "The game works without the bypass but not with it, even with the extras off. So the strategy itself gets in its way. Everything is back as it was.\n\nFind another strategy or pause the bypass while you play. Some anti-cheats don't let you in while a bypass is on: then only a pause helps.",
            );
            return self.ask_dialog(TITLE.get(), text.into(), &[t("Закрыть", "Close"), t("Подобрать", "Find")], About::Game(Ask::Strategy));
        }
        let what = h.left.remove(0);
        let (n, total) = (h.total - h.left.len(), h.total);
        let done = match what {
            Try::Bypass => Ok(()),
            Try::Game => self.set_game_mode(GameMode::Disabled),
            // фильтр не виноват: вернуть его, чтобы выключенным остался только IPSet
            Try::Ipset => self.saved_help().map_or(Ok(()), |(mode, _)| self.set_game_mode(mode)).and_then(|()| self.z.set_ipset(Ipset::None)),
        };
        if let Err(e) = done {
            self.end_help();
            return self.say(e, true);
        }
        let off = match what {
            Try::Bypass => t("Обход выключен.", "The bypass is off."),
            Try::Game => t("Обход включён, но без игрового фильтра.", "The bypass is on, but without the game filter."),
            Try::Ipset => t("Обход включён, но без IPSet.", "The bypass is on, but without IPSet."),
        };
        self.log(tf!("Помощник, шаг {n} из {total}: {off}", "Helper, step {n} of {total}: {off}"));
        if what == Try::Bypass { self.stop() } else { self.start(OnFail::Show) }
        let text = tf!(
            "Шаг {n} из {total}. {off}\n\nПерезапустите игру и проверьте. Окно программы можно закрыть: вопрос подождёт.\n\nИгра заработала?",
            "Step {n} of {total}. {off}\n\nRestart the game and check. You can close the app window: the question will wait.\n\nDoes the game work now?"
        );
        self.ask_dialog(TITLE.get(), text, &[t("Вернуть как было", "Put it back"), t("Не работает", "It doesn't"), t("Работает", "It works")], About::Game(Ask::Works(what)));
    }

    /// Вернуть настройки и включить обход: до помощника он работал.
    fn end_help(&mut self) {
        self.help = None;
        if self.put_back() || !self.running {
            self.start(OnFail::Show);
        }
    }

    /// Настройки, которые были до помощника.
    fn saved_help(&self) -> Option<(GameMode, Ipset)> {
        let saved = self.prefs.get_or(SAVED, "");
        let (game, ipset) = saved.split_once('|')?;
        Some((GameMode::from_name(game)?, Ipset::from_name(ipset)?))
    }

    fn set_game_mode(&self, mode: GameMode) -> Result<(), String> {
        let mut g = self.z.game();
        g.mode = mode;
        self.z.set_game(&g).map_err(|e| e.to_string())
    }

    /// Возвращает записанные настройки. true — что-то изменилось.
    fn put_back(&mut self) -> bool {
        let Some((game, ipset)) = self.saved_help() else { return false };
        let changed = self.z.game().mode != game || self.z.ipset_mode() != ipset;
        let done = self.set_game_mode(game).and(self.z.set_ipset(ipset));
        match done {
            Ok(()) => self.save(SAVED, ""),
            Err(e) => self.say(e, true), // запись осталась: программа попробует снова при запуске
        }
        changed
    }

    /// Обход не включился на середине проверки: вернуть настройки, включит его сторож или человек.
    pub(super) fn help_failed(&mut self) {
        if self.help.take().is_some() {
            self.drop_help_dialog();
            self.put_back();
            self.guard.expected = true;
        }
    }

    /// Прошлый раз программу закрыли посередине проверки.
    pub(super) fn help_leftover(&mut self) {
        if self.prefs.get_or(SAVED, "").is_empty() {
            return;
        }
        let changed = self.put_back();
        self.log(t("Помощник «Игра сломалась» не был закончен: настройки вернулись как были", "The “game is broken” helper was not finished: the settings are back as they were"));
        if changed || !self.running {
            self.start(OnFail::Show);
        }
    }
}
