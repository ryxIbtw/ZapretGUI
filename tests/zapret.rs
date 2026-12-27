//! Папка zapret: стратегии, настройки, ошибки winws, права. Проверки — на временной папке,
//! настоящие zapret, служба и процессы обхода не трогаются.
use std::fs;
use std::path::{Path, PathBuf};
use zcore::folder_acl;
use zcore::winws::{explain, parse_timestamps, service_up, spawn, trial};
use zcore::zapret::*;

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
impl Tmp {
    fn new(name: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("zapretgui-rs-z-{}-{name}", std::process::id()));
        for d in ["bin", "lists", "utils", "lua"] {
            fs::create_dir_all(p.join(d)).unwrap();
        }
        Tmp(p)
    }
    fn put(&self, rel: &str, text: &str) -> &Self {
        fs::write(self.0.join(rel), text).unwrap();
        self
    }
    fn text(&self, rel: &str) -> String {
        fs::read_to_string(self.0.join(rel)).unwrap()
    }
}

// как в zapret 2.0.0: пустые строки внутри команды, %LUA%, %YoutubeWSOptions%, %YoutubeWSProfile%
const V2_BAT: &str = "@echo off\r\nchcp 65001 > nul\r\n:: winws2.exe\r\nset \"LUA=%~dp0lua\\\"\r\ncd /d %BIN%\r\n\r\n\
start \"zapret: %~n0\" /min \"%BIN%winws2.exe\" --wf-tcp-out=80,443,%GameFilterTCP% %YoutubeWSOptions% ^\r\n\r\n\
--lua-init=@\"%LUA%zapret-lib.lua\" ^\r\n\r\n%YoutubeWSProfile% ^\r\n--name=\"Youtube\"   ^\r\n--new ^\r\n\r\n\
--filter-udp=%GameFilterUDP% ^\r\n--x=100%% --y=^!a --z=%Unknown%\r\nexit\r\n";
const V2_SERVICE: &str = "@echo off\r\nset \"LOCAL_VERSION=2.0.0\"\r\nset \"YoutubeWSOptions=\"\r\nset \"YoutubeWSProfile=\"\r\n\
call :youtube_ws_mode disabled\r\ncall :youtube_ws_mode ws-fake \"--a=1 --b=2\" \"--blob=gz:0x00\"\r\n\
call :youtube_ws_mode ws-disorder \"--lua-desync=multidisorder:pos=1\"\r\n\
set \"YoutubeWSOptions=--wf-new=1 --lua-init=@\"..\\lua\\retry.lua\"\"\r\n\
if defined YoutubeWSExtra set \"YoutubeWSOptions=%YoutubeWSOptions% %YoutubeWSExtra%\"\r\n\
set \"YoutubeWSProfile=--name=WS %YoutubeWSActions% --new\"\r\n:youtube_ws_mode\r\n";

fn v2(name: &str) -> (Tmp, Zapret) {
    let t = Tmp::new(name);
    t.put("bin/winws2.exe", "MZ").put("service.bat", V2_SERVICE).put("general (ALT).bat", V2_BAT);
    let z = Zapret::new(&t.0);
    (t, z)
}

#[test]
fn zapret2_command() {
    let (t, z) = v2("cmd");
    let root = t.0.display();
    let l = z.launch("general (ALT)").unwrap();
    assert_eq!(l.exe, "winws2.exe");
    // без файла настройки работает ws-disorder; настройки берутся из service.bat, а не из встроенной копии
    assert_eq!(
        l.args,
        format!(
            "--wf-tcp-out=80,443,12 --wf-new=1 --lua-init=@\"{root}\\lua\\retry.lua\" --lua-init=@\"{root}\\lua\\zapret-lib.lua\" \
             --name=WS --lua-desync=multidisorder:pos=1 --new --name=\"Youtube\" --new --filter-udp=12 --x=100% --y=!a --z=%Unknown%"
        )
    );
    assert!(z.is_v2() && z.is_supported() && z.version() == "2.0.0");
}

#[test]
fn youtube_ws() {
    let (t, z) = v2("ws");
    assert_eq!(z.ws_modes().iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["disabled", "ws-fake", "ws-disorder"]);
    assert_eq!(z.ws_mode(), "ws-disorder");
    z.set_ws_mode("ws-fake").unwrap();
    assert_eq!(t.text("utils/youtube_ws.enabled"), "mode=ws-fake\r\n");
    let args = z.launch("general (ALT)").unwrap().args;
    assert!(args.contains("--blob=gz:0x00") && args.contains("--name=WS --a=1 --b=2 --new"));
    for off in ["disabled", "something-new"] {
        z.set_ws_mode(off).unwrap();
        assert_eq!(z.ws_mode(), "disabled");
        assert!(!z.launch("general (ALT)").unwrap().args.contains("WS"));
    }
    // service.bat обновился — новые данные видны сразу; описания режимов нет — встроенная копия
    t.put("service.bat", "set \"LOCAL_VERSION=2.1\"\r\n:youtube_ws_mode\r\n");
    assert_eq!((z.version().as_str(), z.ws_modes().len()), ("2.1", 4));
}

#[test]
fn zapret1_command() {
    let t = Tmp::new("v1");
    t.put("bin/winws.exe", "MZ").put("service.bat", "set \"LOCAL_VERSION=1.10.4\"\r\n").put(
        "general.bat",
        "start \"zapret\" /min \"%BIN%winws.exe\" --wf-tcp=80,443,%GameFilter% ^\r\n--filter-udp=443 --dpi-desync=fake\r\n",
    );
    let z = Zapret::new(&t.0);
    let l = z.launch("general").unwrap();
    assert_eq!((l.exe.as_str(), l.args.as_str()), ("winws.exe", "--wf-tcp=80,443,12 --filter-udp=443 --dpi-desync=fake"));
    assert!(!z.is_v2() && !z.has_ws() && z.is_supported());
    assert!(z.launch("нет такой").is_err() && z.parse_launch("echo привет").is_err());
}

#[test]
fn unknown_format_is_refused() {
    let t = Tmp::new("v3");
    t.put("bin/winws3.exe", "MZ").put("service.bat", "").put("general.bat", "start \"\" \"%~dp0bin\\winws3.exe\" --x\r\n");
    assert!(!Zapret::new(&t.0).is_supported());
}

#[test]
fn strategies_order_and_root() {
    let t = Tmp::new("order");
    for n in ["general (ALT10)", "general (ALT2)", "general", "General (ALT)", "service", "Service_x"] {
        t.put(&format!("{n}.bat"), "");
    }
    let z = Zapret::new(&t.0);
    assert_eq!(z.strategies(), ["general", "General (ALT)", "general (ALT2)", "general (ALT10)"]);
    assert!(Zapret::is_valid_root(&t.0) && !Zapret::is_valid_root(&t.0.join("bin")));
    assert_eq!(Zapret::new(&t.0.join("")).root, t.0);
}

#[test]
fn game_filter() {
    let (t, z) = v2("game");
    assert_eq!(z.game(), Game::default());
    let g = Game { mode: GameMode::Udp, tcp: "1-2".into(), udp: "5000-6000,7000".into() };
    z.set_game(&g).unwrap();
    assert_eq!((z.game(), t.text("utils/game_filter.enabled")), (g, "mode=udp\r\ntcp=1-2\r\nudp=5000-6000,7000\r\n".into()));
    let args = z.launch("general (ALT)").unwrap().args;
    assert!(args.contains("443,12 ") && args.contains("--filter-udp=5000-6000,7000 "));
    // старый вид файла — одно слово; негодные порты не берутся
    t.put("utils/game_filter.enabled", "ALL\r\ntcp=99999\r\nudp=10 - 20\r\n");
    assert_eq!(z.game(), Game { mode: GameMode::All, tcp: "1024-65535".into(), udp: "10-20".into() });
    for bad in ["", "0", "65536", "5-1", "1,,2", "a", "1-2-3", "-"] {
        assert!(port_ranges(bad).is_none(), "{bad}");
    }
}

#[test]
fn ipset() {
    let (t, z) = v2("ipset");
    assert_eq!(z.ipset_mode(), Ipset::Any);
    assert!(z.set_ipset(Ipset::Loaded).is_err());
    t.put("lists/ipset-all.txt", "1.2.3.0/24\r\n");
    assert_eq!(z.ipset_mode(), Ipset::Loaded);
    z.set_ipset(Ipset::None).unwrap();
    assert_eq!((z.ipset_mode(), t.text("lists/ipset-all.txt.backup")), (Ipset::None, "1.2.3.0/24\r\n".into()));
    z.set_ipset(Ipset::Any).unwrap();
    assert_eq!((z.ipset_mode(), t.text("lists/ipset-all.txt")), (Ipset::Any, String::new()));
    // новый список при выключенном IPSet лежит про запас
    assert_eq!(z.store_ipset("5.6.7.8\n2a00:1450::/32\n"), Ok(false));
    z.set_ipset(Ipset::Loaded).unwrap();
    assert_eq!((z.ipset_mode(), t.0.join("lists/ipset-all.txt.backup").exists()), (Ipset::Loaded, false));
    assert_eq!(z.store_ipset("9.9.9.9\n"), Ok(true));
    assert!(z.store_ipset("<html><body>404</body></html>\n<p>x</p>").is_err());
    assert_eq!(t.text("lists/ipset-all.txt"), "9.9.9.9\n");
    assert!(looks_like_ip_list("# list\n1.2.3.0/24\n2a00:1450::/32\n") && !looks_like_ip_list("# пусто\n"));
}

#[test]
fn fakes_flags_and_user_files() {
    let (t, z) = v2("fakes");
    t.put("bin/b.bin", "two").put("bin/A.bin", "one").put("bin/ACTIVE_GAME_UDP.bin", "two");
    assert_eq!(z.fake_files(), ["A", "b"]);
    assert_eq!((z.current_fake(FAKE_GAME).as_deref(), z.current_fake(FAKE_DISCORD)), (Some("b"), None));
    z.set_fake(FAKE_DISCORD, "A").unwrap();
    assert_eq!(z.current_fake(FAKE_DISCORD).as_deref(), Some("A"));

    z.set_updates_enabled(true).unwrap();
    assert!(z.updates_enabled());
    z.set_updates_enabled(false).unwrap();
    z.set_updates_enabled(false).unwrap();
    assert!(!z.updates_enabled());

    t.put("lists/list-general-user.txt", "мой.рф\r\n");
    z.ensure_user_files().unwrap();
    assert_eq!(t.text("lists/list-general-user.txt"), "мой.рф\r\n");
    assert_eq!(t.text("lists/list-exclude-user.txt"), "domain.example.abc\r\n");
    assert_eq!(t.text("lists/ipset-exclude-user.txt"), "203.0.113.113/32\r\n");
    assert_eq!(t.text("utils/youtube_ws.enabled"), "mode=ws-disorder\r\n");
}

#[test]
fn winws_errors() {
    for (code, out, want) in [
        (5, "error opening filter: Access is denied", "администратора"),
        (577, "driver signature", "WinDivert"),
        (2, "windivert: cannot find", "Не найден драйвер"),
        (1, "cannot open file list.txt", "которого нет"),
        (1, "lua error", "lua"),
        (1, "unknown option --foo\r\n\r\n", "параметр"),
        (7, "", "код 7"),
    ] {
        assert!(explain(code, out).contains(want), "{code} {out}: {}", explain(code, out));
    }
    assert!(explain(1, "a\r\nunknown option --foo\r\n\r\n").ends_with("Сообщение winws: unknown option --foo"));
}

/// Запуск проверяется на безобидной системной программе: настоящий winws не нужен.
#[test]
fn process_start() {
    let sys = Path::new(r"C:\Windows\System32");
    let e = spawn(&sys.join("cmd.exe"), "/c \"echo unknown option& exit 3\"").unwrap_err();
    assert!(e.contains("код 3") && e.contains("параметр"), "{e}");
    let pid = spawn(&sys.join("ping.exe"), "-n 4 127.0.0.1").unwrap();
    assert!(pid > 0);
    assert!(spawn(&sys.join("no-such.exe"), "").is_err());

    // пробный запуск, когда не включилась служба: причина или «запустился»
    let e = trial(&sys.join("cmd.exe"), "/c \"echo unknown option& exit 3\"").unwrap_err();
    assert!(e.contains("код 3") && e.contains("параметр"), "{e}");
    assert!(trial(&sys.join("no-such.exe"), "").unwrap_err().contains("no-such.exe"), "не запустился — не говорить, что запускается");
    assert_eq!(trial(&sys.join("ping.exe"), "-n 9 127.0.0.1"), Ok(()));
}

/// Закрылся без причины — программа запускает его ещё раз и стратегию не винит.
#[test]
fn second_try() {
    let t = Tmp::new("second");
    let cmd = Path::new(r"C:\Windows\System32\cmd.exe");
    let [a, b, c] = ["a", "b", "c"].map(|n| t.0.join(n).display().to_string());
    // первый запуск закрывается, следующие работают
    assert!(spawn(cmd, &format!("/c \"if exist {a} (ping -n 5 127.0.0.1) else (echo 1>{a}& exit 3)\"")).unwrap() > 0);
    // обычный запуск оба раза закрывается, а пробный работает
    fs::remove_file(&a).unwrap();
    let ping = "ping -n 5 127.0.0.1";
    let e = spawn(cmd, &format!("/c \"if exist {c} ({ping}) else if exist {b} (echo 1>{c}& exit 3) else if exist {a} (echo 1>{b}& {ping}) else (echo 1>{a}& exit 3)\"")).unwrap_err();
    assert!(e.contains("то запускается") && !e.contains("другую стратегию"), "{e}");
}

/// Служба: сама она здесь не создаётся, проверяется только порядок действий.
#[test]
fn service_second_try() {
    const STOPPED: u32 = 1;
    const RUNNING: u32 = 4;
    let up = |states: &[u32], trial: Result<(), String>| {
        let (mut left, mut tried) = (states.iter(), 0);
        let r = service_up(|| *left.next().unwrap(), || { tried += 1; trial });
        (r, tried, left.len())
    };
    assert_eq!(up(&[RUNNING], Ok(())), (Ok(()), 0, 0));
    assert_eq!(up(&[STOPPED, RUNNING], Ok(())), (Ok(()), 1, 0));
    let (r, _, left) = up(&[STOPPED, RUNNING], Err("причина".into()));
    assert!(r.unwrap_err().ends_with("причина") && left == 1, "причина известна — второй раз незачем");
    assert!(up(&[STOPPED, STOPPED], Ok(())).0.unwrap_err().contains("дело не в стратегии"));
    assert!(up(&[2], Ok(())).0.unwrap_err().contains("другую стратегию"));
}

#[test]
fn tcp_timestamps() {
    let line = |v: &str| format!("Общие параметры TCP\r\nRFC 1323 Timestamps                 : {v}\r\nx : y\r\n");
    assert_eq!(parse_timestamps(&line("enabled ")), Some(true));
    assert_eq!(parse_timestamps(&line("allowed")), Some(false));
    assert_eq!(parse_timestamps(&line("отключено")), Some(false));
    assert_eq!(parse_timestamps(&line("?")), None);
    assert_eq!(parse_timestamps("пусто"), None);
}

#[test]
fn folder_rights() {
    assert_eq!(folder_acl::others_in(folder_acl::HARD), None);
    // пустой список прав — запрет всем; его отсутствие — доступ всем
    assert_eq!(folder_acl::others_in("O:BAD:"), None);
    assert!(folder_acl::others_in("O:BA").is_some());
    // «только для вложенных» и чужой владелец тоже опасны
    assert!(folder_acl::others_in("O:BAG:SYD:PAI(A;OICI;FA;;;BA)(A;OICIIO;GA;;;AU)").is_some());
    assert!(folder_acl::others_in("O:BUD:P(A;;FA;;;BA)").is_some_and(|w| w.contains("владелец")));
    assert_eq!(folder_acl::others_in("O:BAD:P(D;;FA;;;WD)(A;;0x1200a9;;;BU)"), None);
    let t = Tmp::new("acl");
    assert!(folder_acl::writable_by(&t.0, None).is_some());
    assert_eq!(folder_acl::writable_by(Path::new(r"C:\Program Files"), None), None);
}
