//! Помощник «Обход мешает игре или программе?»: по очереди выключает лишнее, а человек смотрит, стало ли лучше.
//! Прежние настройки записаны до первой перемены, поэтому вернутся, даже если программу закрыли посередине.
use super::upkeep::About;
use super::*;

const SAVED: &str = "GameHelp";
const TITLE: Text = Text("Что мешает игре или программе", "What gets in the way");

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
    /// Стало ли лучше.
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
    /// Помощник ждёт, пока человек проверит, стало ли лучше.
    pub(super) fn helping(&self) -> bool {
        self.help.is_some()
    }

    /// То же, но с ответом человеку: обход сейчас переключает помощник, и другие кнопки сбили бы проверку.
    pub(super) fn help_first(&mut self) -> bool {
        if self.helping() {
            let text = t(
                "Программа ищет, чем мешает обход. Сначала ответьте на вопрос в её окне",
                "The app is finding out how the bypass gets in the way. First answer the question in its window",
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
                "Обход сейчас выключен, поэтому ничему не мешает.\n\nЕсли игра или программа ломается либо тормозит, когда обход включён, включите его и откройте помощника ещё раз.",
                "The bypass is off now, so it can't get in the way of anything.\n\nIf a game or an app breaks or slows down when the bypass is on, turn it on and open this helper again.",
            );
            return self.ask_dialog(TITLE.get(), text.into(), &[t("Понятно", "Got it")], About::Info);
        }
        let text = t(
            "Помощник пригодится, если с обходом ломается игра, тормозит программа или загрузка, не открывается обычный сайт.\n\nZapretGUI по очереди выключит лишнее, а вы каждый раз проверите и ответите, стало ли лучше. В конце всё вернётся как было. Пока идёт проверка, YouTube и Discord могут не открываться.",
            "This helper is for when the bypass breaks a game, slows down an app or a download, or an ordinary site doesn't open.\n\nZapretGUI turns things off one by one; each time you check and say whether it got better. Everything is put back at the end. YouTube and Discord may not open during the check.",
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
                self.log(t("Помощник: без обхода не лучше", "Helper: no better without the bypass"));
                self.end_help();
                let text = t(
                    "Без обхода не лучше, значит, дело не в нём. Всё вернулось как было.\n\nПерезагрузите компьютер. Если это игра, проверьте, не идут ли на её серверах работы.",
                    "It is no better without the bypass, so the bypass is not to blame. Everything is back as it was.\n\nRestart the computer. If it's a game, check whether its servers are under maintenance.",
                );
                self.ask_dialog(TITLE.get(), text.into(), &[t("Понятно", "Got it")], About::Info);
            }
            // без обхода лучше или выключенное не помогло — пробовать дальше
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
                self.log(tf!("Помощник: мешает {name}", "Helper: {name} gets in the way"));
                let text = tf!("Нашлось: мешает {name}.\n\n{why}", "Found it: {name} gets in the way.\n\n{why}");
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
        self.log(t("Помощник начал искать, чем мешает обход", "The helper started finding out how the bypass gets in the way"));
        self.help = Some(GameHelp { total: left.len(), left });
        self.next_try();
    }

    fn next_try(&mut self) {
        let Some(h) = &mut self.help else { return };
        if h.left.is_empty() {
            self.log(t("Помощник: мешает стратегия", "Helper: the strategy gets in the way"));
            self.end_help();
            let text = t(
                "Без обхода всё хорошо, а с ним нет, даже когда лишнее выключено. Значит, мешает сама стратегия. Всё вернулось как было.\n\nПодберите другую стратегию или ставьте обход на паузу на это время. Некоторые античиты не пускают в игру, пока обход включён: с ними помогает только пауза.",
                "It's fine without the bypass but not with it, even with the extras off. So the strategy itself gets in the way. Everything is back as it was.\n\nFind another strategy or pause the bypass for that time. Some anti-cheats don't let you in while a bypass is on: then only a pause helps.",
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
            "Шаг {n} из {total}. {off}\n\nПерезапустите игру или программу и проверьте. Окно ZapretGUI можно закрыть: вопрос подождёт.\n\nСтало лучше?",
            "Step {n} of {total}. {off}\n\nRestart the game or the app and check. You can close the ZapretGUI window: the question will wait.\n\nIs it better now?"
        );
        self.ask_dialog(TITLE.get(), text, &[t("Вернуть как было", "Put it back"), t("Не лучше", "No"), t("Лучше", "Yes")], About::Game(Ask::Works(what)));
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
        self.log(t("Помощник не закончил проверку: настройки вернулись как были", "The helper did not finish its check: the settings are back as they were"));
        if changed || !self.running {
            self.start(OnFail::Show);
        }
    }
}
