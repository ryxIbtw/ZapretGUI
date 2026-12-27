//! Страница «О программе» и письмо о проблеме.
use zcore::{lang::t, tf};
#[cfg(not(feature = "demo"))]
use super::bypass;
#[cfg(feature = "demo")]
use super::demo as bypass;
use super::engine::{App, with, with_app};
use super::stats_page::model;
use super::{pick_page, tray};
use crate::{About, Faq, MainWindow};
use slint::ComponentHandle;
use zcore::control::Control;
use zcore::journal::hide_profile;
use zcore::report;
use zcore::sys;

/// Вопрос, под которым есть кнопка помощника.
const GAME: usize = 3;

fn faq() -> [(&'static str, &'static str); 12] {
    [
    (t("Обход включён, но YouTube не открывается", "The bypass is on, but YouTube doesn't open"), t("Нажмите «Подобрать» — программа проверит все стратегии и покажет лучшую. Если не помогло, откройте «Диагностику»: часто мешают VPN, прокси, AdGuard или другой обход.", "Click Find — the app tests all strategies and shows the best one. If that doesn't help, open Diagnostics: a VPN, proxy, AdGuard or another bypass often gets in the way.")),
    (t("Что такое стратегия?", "What is a strategy?"), t("Набор настроек zapret (файл .bat в папке zapret). Разные провайдеры блокируют по-разному, поэтому у каждого работает своя стратегия.", "A set of zapret settings (a .bat file in the zapret folder). Providers block differently, so each needs its own strategy.")),
    (t("Работает YouTube, но не Discord (или наоборот)", "YouTube works but Discord doesn't (or vice versa)"), t("Попробуйте другую стратегию стрелками. Для голоса в Discord и игр включите «Игровой фильтр». Если Discord завис на подключении — «Диагностика» → «Очистить кэш Discord».", "Try another strategy with the arrows. For Discord voice and games turn on the Game filter. If Discord is stuck connecting — Diagnostics → Clear Discord cache.")),
    (t("Игра сломалась из-за обхода?", "Did the bypass break a game?"), t("Чаще всего мешает «Игровой фильтр»: с ним через обход идут и порты игр. Реже мешает IPSet, а некоторые античиты не пускают в игру, пока обход включён. Помощник по очереди выключит лишнее, найдёт виновника и вернёт остальное как было.", "Usually it's the Game filter: with it, game ports go through the bypass too. Less often it's IPSet, and some anti-cheats don't let you in while the bypass is on. The helper turns things off one by one, finds the culprit and puts the rest back.")),
    (t("Плашка Discord зелёная, а голос не работает", "The Discord card is green but voice doesn't work"), t("Плашка проверяет сайт, чат и картинки Discord. Голосовые серверы видны только после входа в аккаунт, поэтому программа их не проверяет. Зайдите в голосовой канал: если не подключается — включите «Игровой фильтр» (режим UDP или TCP и UDP) или попробуйте другую стратегию.", "The card checks the Discord site, chat and images. Voice servers are only visible after signing in, so the app doesn't check them. Join a voice channel: if it won't connect, turn on the Game filter (UDP or TCP and UDP) or try another strategy.")),
    (t("Проверки или подбор показывают, что работает всё", "Checks or the test say everything works"), t("Скорее всего, включён VPN или прокси в режиме TUN (FlClashX, Clash, Happ и другие): проверки идут через него, а не через zapret. Выключите его на время подбора. В режиме fake-ip исключения по программам не помогают.", "Most likely a TUN-mode VPN or proxy is on (FlClashX, Clash, Happ and others): the checks go through it, not through zapret. Turn it off while testing. In fake-ip mode per-app exclusions don't help.")),
    (t("Нужен другой сайт, кроме YouTube и Discord", "I need another site, not only YouTube and Discord"), t("«Сайты и списки» → «Проверить сайт». Если он не открывается, добавьте его в «Мои домены» — он тоже пойдёт через обход.", "Sites and lists → Check a site. If it doesn't open, add it to My domains — it will go through the bypass too.")),
    (t("Что такое IPSet и игровой фильтр?", "What are IPSet and the game filter?"), t("IPSet — обход по IP-адресам из списка, а не только по названиям сайтов. Обычно лучше всего «По списку». Игровой фильтр — обход ещё и для портов игр; без надобности его лучше не включать.", "IPSet is bypass by IP addresses from a list, not only by site names. “List” is usually best. The game filter also bypasses game ports; leave it off unless you need it.")),
    (t("Как сделать, чтобы обход включался сам?", "How do I make the bypass start by itself?"), t("Включите «Обход с Windows» — zapret станет службой и будет работать даже без программы. Чтобы программа сама открывалась в трее — «Программа с Windows».", "Turn on “Bypass with Windows” — zapret becomes a service and runs even without the app. To have the app open in the tray — “App with Windows”.")),
    (t("Безопасно ли это?", "Is it safe?"), t("Программа ничего не отправляет о вас. Она только запускает zapret от Flowseal и проверяет, открываются ли сайты. Код открыт на GitHub.", "The app sends nothing about you. It only runs zapret by Flowseal and checks whether sites open. The code is open on GitHub.")),
    (t("Антивирус ругается на winws или WinDivert", "My antivirus complains about winws or WinDivert"), t("Это частая ложная тревога: WinDivert перехватывает трафик, как и вирусы. Добавьте папку zapret в исключения антивируса.", "A common false alarm: WinDivert intercepts traffic, like malware does. Add the zapret folder to the antivirus exclusions.")),
    (t("Как удалить всё?", "How do I remove everything?"), t("Настройки → «Обслуживание» → «Удалить всё». Служба, задачи, ярлыки и настройки ZapretGUI удалятся, папка zapret останется — её можно удалить вручную.", "Settings → Maintenance → Remove everything. The service, tasks, shortcuts and ZapretGUI settings are removed; delete the zapret folder by hand if you want.")),
    ]
}

pub fn connect(ui: &MainWindow) {
    let p = ui.global::<About>();
    let weak = ui.as_weak();
    p.on_opened(move || {
        let Some(ui) = weak.upgrade() else { return };
        with_app(|a| {
            ui.global::<About>().set_faq(model(faq().into_iter().enumerate().map(|(i, (q, a))| {
                let button = if i == GAME { t("Найти, что мешает", "Find what's wrong") } else { "" };
                Faq { q: q.into(), a: a.into(), button: button.into() }
            })));
            let text = tf!("Версия {}  ·  zapret v{}  ·  GUI by ryxIbtw", "Version {}  ·  zapret v{}  ·  GUI by ryxIbtw", env!("CARGO_PKG_VERSION"), a.c.z.version());
            ui.global::<About>().set_version(text.into());
            if ui.global::<About>().get_sha().is_empty() {
                a.work(|| std::env::current_exe().ok().and_then(|p| sys::file_sha256(&p)), |a, sha| {
                    if let Some(ui) = a.window() {
                        ui.global::<About>().set_sha(sha.unwrap_or_else(|| t("не удалось прочитать файл", "could not read the file").into()).into());
                    }
                });
            }
        });
    });
    p.on_help(|| with(Control::game_help));
    p.on_open(|i| {
        with_app(|a| {
            let root = &a.c.z.root;
            match i {
                0 => sys::open_unelevated("https://github.com/ryxIbtw/ZapretGUI"),
                1 => sys::open_unelevated("https://github.com/Flowseal/zapret-discord-youtube"),
                2 => sys::open_unelevated("https://github.com/ryxIbtw/ZapretGUI/blob/main/LICENSE"),
                3 => sys::open_unelevated("https://github.com/ryxIbtw/ZapretGUI/discussions"),
                4 => sys::open_unelevated(&root.to_string_lossy()),
                5 if cfg!(feature = "demo") => a.say(t("В показе service.bat не запускается", "service.bat does not run in the demo"), false),
                5 => sys::open_console(&root.join("service.bat"), "admin"),
                _ => sys::open_unelevated("https://slint.dev"),
            }
        })
    });
    let weak = ui.as_weak();
    p.on_copy_sha(move || {
        let sha = weak.upgrade().map(|ui| ui.global::<About>().get_sha()).unwrap_or_default();
        with_app(|a| pick_page::copy(a, &sha, t("SHA256 скопирован", "SHA256 copied")));
    });
    let weak = ui.as_weak();
    p.on_report(move || {
        let Some(ui) = weak.upgrade() else { return };
        with_app(|a| {
            a.facts = None;
            ui.global::<About>().set_details(details(a).into());
            ui.global::<About>().set_reporting(true);
            // проверка занимает несколько секунд: окно её не ждёт
            let (z, accepted) = (a.c.z.clone(), a.c.prefs.get_or("TunAccepted", ""));
            a.work(
                move || (bypass::pick_check(), bypass::diagnose(&z, &std::env::current_exe().unwrap_or_default(), &accepted)),
                |a, facts| {
                    a.facts = Some(facts);
                    if let Some(ui) = a.window() {
                        ui.global::<About>().set_details(details(a).into());
                    }
                },
            );
        });
    });
    p.on_send(|what| {
        with_app(|a| {
            let r = report::issue(&what, &details(a));
            let copied = sys::copy_text(tray::window_handle(), &r.full);
            sys::open_unelevated(&r.url);
            a.c.log(t("Открыта страница «Сообщить о проблеме» на GitHub", "Opened the GitHub “Report a problem” page"));
            a.say(
                match (r.fits, copied) {
                    (true, _) => t("Страница открыта в браузере", "The page is open in the browser"),
                    (false, true) => t("Страница открыта. Сведения в буфере обмена — вставьте их туда (Ctrl+V)", "The page is open. The details are on the clipboard — paste them there (Ctrl+V)"),
                    (false, false) => t("Страница открыта, но сведения не скопировались: буфер обмена занят", "The page is open, but the details were not copied: the clipboard is busy"),
                },
                !r.fits && !copied,
            );
        })
    });
}

/// Сведения о системе и последние записи журнала без имени пользователя.
fn details(a: &App) -> String {
    let log = a.c.journal.read();
    let vpn: Vec<String> = a.facts.iter().filter_map(|(v, _)| v.tun.clone()).chain(a.c.prefs.get("TunAccepted")).collect();
    let log = report::hide_private(&log[log.len().saturating_sub(60)..].join("\n"), &vpn, &a.c.own_services());
    hide_profile(&tf!("{}\n{}\n\nЖурнал (последние записи):\n{log}", "{}\n{}\n\nLog (latest entries):\n{log}", a.c.journal_header(), report::health(&a.c, a.facts.as_ref())))
}
