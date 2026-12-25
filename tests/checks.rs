//! Проверки сайтов, подбор и диагностика. Обход, служба и настройки Windows не трогаются, интернет не нужен.
use std::cell::RefCell;
use std::fs;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use zcore::diag::{self, Fix, Level};
use zcore::flow_test::*;
use zcore::net::{self, Client};
use zcore::net_check::*;
use zcore::pick::PickResult;
use zcore::winws::ServiceInfo;
use zcore::zapret::{Ipset, Zapret};

struct Tmp(PathBuf);
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn folder(name: &str) -> (Tmp, Zapret) {
    let p = std::env::temp_dir().join(format!("zapretgui-rs-c-{}-{name}", std::process::id()));
    for d in ["bin", "lists", "utils"] {
        fs::create_dir_all(p.join(d)).unwrap();
    }
    let z = Zapret::new(&p);
    (Tmp(p), z)
}
fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Свой веб-сервер на этом компьютере: отвечает заданным текстом, считает соединения.
fn server(reply: &'static str) -> (String, &'static AtomicUsize) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/a?b=1", l.local_addr().unwrap());
    let count: &'static AtomicUsize = Box::leak(Box::default());
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            count.fetch_add(1, Ordering::SeqCst);
            std::thread::spawn(move || {
                let mut s = s;
                let mut b = [0; 4096];
                while s.read(&mut b).is_ok_and(|n| n > 0) {
                    if reply.is_empty() || s.write_all(reply.as_bytes()).is_err() {
                        std::thread::sleep(Duration::from_secs(5));
                        return;
                    }
                }
            });
        }
    });
    (url, count)
}

#[test]
fn http_client() {
    let sec = Duration::from_secs(2);
    let (ok, count) = server("HTTP/1.1 200 OK\r\nDate: Wed, 23 Dec 2026 00:00:00 GMT\r\nContent-Length: 11\r\n\r\nhello world");
    let mut c = Client::new(net::APP, sec).unwrap();
    c.keep_alive = true;
    for _ in 0..3 {
        let mut r = c.send("GET", &ok, "X: y").unwrap();
        assert_eq!((r.status, r.date()), (200, Some((134_774 + 20_810) * 864_000_000_000)));
        assert_eq!(r.body(100).unwrap().len(), 11);
    }
    assert_eq!(count.load(Ordering::SeqCst), 1); // одно соединение на все запросы
    assert!(net::probe(&ok, sec).is_some() && net::probe(&ok, sec).is_some());
    // проверки — каждая новым соединением, хотя рядом есть готовое открытое
    assert_eq!(count.load(Ordering::SeqCst), 3);

    // любой ответ значит, что сайт открылся; по перенаправлению не ходим
    let (missing, _) = server("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
    let (moved, _) = server("HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/\r\nContent-Length: 0\r\n\r\n");
    assert!(net::probe(&missing, sec).is_some() && net::probe(&moved, sec).is_some());
    assert!(net::download(&missing, net::APP, "", sec, 100).unwrap_err().contains("404"));

    // молчащий сервер: ждём не дольше заданного
    let (silent, _) = server("");
    let t = Instant::now();
    assert!(net::probe(&silent, Duration::from_millis(400)).is_none() && t.elapsed() < sec);
    assert!(net::probe("http://127.0.0.1:1/", sec).is_none() && net::probe("ерунда", sec).is_none());
}

/// Где остановился сайт, который не открылся.
#[test]
fn where_the_site_stopped() {
    use zcore::net::{Stop, where_stopped};
    let limit = Duration::from_secs(4);
    let (url, _) = server(""); // соединение есть, ответа нет
    assert_eq!(where_stopped(&url, limit), Some(Stop::Answer));
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port(); // уже закрыт
    assert_eq!(where_stopped(&format!("http://127.0.0.1:{port}"), limit), Some(Stop::Address));
    assert_eq!(where_stopped("http://localhost/x", limit), Some(Stop::Local));
    assert_eq!(where_stopped("https://a..b", limit), Some(Stop::Name));
    assert_eq!(where_stopped("ftp://x", limit), None);
}

#[test]
fn recheck() {
    let urls = names(&["https://a.com", "https://b.com/x", "https://c.com"]);
    let run = |first: [Option<u32>; 3], second: Vec<Option<u32>>| {
        let calls = RefCell::new(vec![second, first.to_vec()]);
        check_with(&urls, |_| calls.borrow_mut().pop().unwrap(), Duration::ZERO)
    };
    let c = run([Some(1), None, None], vec![Some(7), None]);
    assert_eq!((c.ms, c.fails.as_str()), (vec![Some(1), Some(7), None], "b.com~,c.com!"));
    // не открылось ничего — второй проверки нет
    let c = run([None; 3], vec![Some(1); 3]);
    assert_eq!((c.ms, c.fails.as_str()), (vec![None; 3], "a.com!,b.com!,c.com!"));
    assert_eq!(run([Some(1); 3], vec![]).fails, "");
}

#[test]
fn video_node() {
    let page = "x---sn-ab.googlevideo.com rr123---sn-abcd.googlevideo.com \"https://rr4---sn-u15hn5-5o.googlevideo.com/videoplayback";
    assert_eq!(find_video_node(page), Some("rr4---sn-u15hn5-5o.googlevideo.com"));
    assert_eq!(find_video_node("rr4---sn-ab.googlevideo.com ---sn-abcd.googlevideo.com и привет---sn-abcd"), None);
    assert_eq!(urls()[2], "https://redirector.googlevideo.com");
}

#[test]
fn targets() {
    let (t, z) = folder("targets");
    assert_eq!((targets_from_file(&z), load_targets(&z).len()), (None, 17));
    fs::write(t.0.join("utils/targets.txt"), "# A = \"x\"\r\nA = \"https://a.com/x\"\r\nB=\"ping: 1.1.1.1\"\r\nплохо\r\nC D = \"x\"\r\nA = \"http://b.com:80\"\r\n").unwrap();
    let v = targets_from_file(&z).unwrap();
    let show: Vec<_> = v.iter().map(|t| (t.name.as_str(), t.url.as_deref(), t.ping.as_str())).collect();
    assert_eq!(show, [("B", None, "1.1.1.1"), ("A", Some("http://b.com:80"), "b.com")]);

    let d = parse_dpi_suite(r#"{"v":2,"list":[{"id":"X-1","provider":"П","country":"DE","host":"x.com"},{"host":""},{"host":"y.com"}]}"#);
    assert_eq!(d.iter().map(|d| (d.id.as_str(), d.host.as_str())).collect::<Vec<_>>(), [("X-1", "x.com"), ("y.com", "y.com")]);
    assert!(parse_dpi_suite("<html>").is_empty());
}

#[test]
fn curl_verdicts() {
    let r = |code, out: &str, err: &str| CurlResult { code, out: out.into(), err: err.into() };
    for (code, err, want) in [
        (0, "", Verdict::Ok),
        (28, "curl: (28) Connection timed out", Verdict::Error),
        (6, "curl: (6) Could not resolve host: x", Verdict::Ssl),
        (60, "SSL certificate problem", Verdict::Ssl),
        (35, "", Verdict::Unsupported),
        (2, "curl: option --tlsv1.3: Unknown option", Verdict::Unsupported),
    ] {
        assert_eq!(judge(&r(code, "", err)), want, "{err}");
    }
    let d = |code, out: &str| judge_dpi(&r(code, out, ""));
    assert_eq!(d(0, "200 65536 1536 0.25"), (DpiStatus::Ok, "code=200  up=64 KB  down=1.5 KB  time=0.25s  status=OK".into()));
    assert_eq!(d(28, "000 17000 0 5.001").0, DpiStatus::Blocked);
    assert_eq!(d(28, "000 0 0 5.001").0, DpiStatus::Fail);
    assert_eq!(d(35, ""), (DpiStatus::Unsupported, "code=UNSUP  up=0 KB  down=0 KB  time=-1s  status=UNSUPPORTED".into()));
    assert_eq!(d(-1, "").0, DpiStatus::Fail);
}

#[test]
fn pick_loop() {
    let log = RefCell::new(Vec::new());
    let run = |list: &[&str], stop_after: &str| {
        log.borrow_mut().clear();
        let stop_now = AtomicBool::new(false);
        let tries = RefCell::new(0);
        let mut start = |s: &str| {
            log.borrow_mut().push(format!("+{s}"));
            *tries.borrow_mut() += 1;
            // bad не запускается никогда, flaky — со второго раза
            if s == "bad" || s == "flaky" && *tries.borrow() == 1 { Err("сбой".to_string()) } else { Ok(()) }
        };
        let mut stop = || log.borrow_mut().push("stop".into());
        let bypass = Bypass { start: &mut start, stop: &mut stop, retry: Duration::ZERO };
        let mut events = Vec::new();
        let out = pick_with(&names(list), Mode::Standard, bypass, &|| stop_now.load(Ordering::SeqCst), &mut |e| events.push(e), |s| {
            stop_now.store(s == stop_after, Ordering::SeqCst);
            PickResult { name: s.into(), mode: "std".into(), ok: 1, total: 1, ..Default::default() }
        });
        (out.results.iter().map(|r| (r.name.clone(), r.failed, r.is_new())).collect::<Vec<_>>(), events, log.borrow().join(" "))
    };
    let (res, events, log1) = run(&["flaky", "bad", "ok"], "");
    assert_eq!(res, [("flaky".into(), false, true), ("bad".into(), true, true), ("ok".into(), false, true)]);
    assert_eq!(log1, "+flaky +flaky +bad +bad +ok stop");
    assert!(events.contains(&Event::NotStarted("bad".into(), "сбой".into())) && events.contains(&Event::Testing(2, "ok".into())));
    // отмена: недопроверенная не показывается, обход всё равно выключается
    let (res, _, log2) = run(&["a", "b", "c"], "b");
    assert_eq!((res.len(), log2.as_str()), (1, "+a +b stop"));
}

#[test]
fn ipset_for_dpi() {
    let (t, z) = folder("ipset");
    let list = t.0.join("lists/ipset-all.txt");
    assert!(!switch_ipset_to_any(&z).unwrap());
    fs::write(&list, "1.2.3.4\r\n").unwrap();
    assert!(switch_ipset_to_any(&z).unwrap() && ipset_switched(&z) && z.ipset_mode() == Ipset::Any);
    restore_leftover_ipset(&z);
    assert_eq!((fs::read_to_string(&list).unwrap().as_str(), ipset_switched(&z)), ("1.2.3.4\r\n", false));
    assert!(!t.0.join("lists/ipset-all.test-backup.txt").exists());
    restore_leftover_ipset(&z);
    assert_eq!(z.ipset_mode(), Ipset::Loaded);
}

const REPORT: &str = "=== ZAPRET TEST REPORT ===\r\n\r\nConfig: general (ALT).bat (Type: standard)\r\n\
  YouTubeWeb           : HTTP:OK    | Ping: 23 ms\r\n  DiscordMain          : HTTP:ERROR | Ping: 10 ms\r\n\r\n\
Config: general (ALT2).bat (Type: standard)\r\n  YouTubeWeb : HTTP:OK | Ping: 24 ms\r\n\r\n=== ANALYTICS ===\r\n\
general (ALT).bat  : HTTP OK:  35, ERR:   1, UNSUP:   0, Ping OK:  16, Fail:   0\r\n\
general (ALT2).bat : OK:  20, FAIL:  15, UNSUP:   1, BLOCKED:  4\r\nBest strategy: general (ALT).bat\r\n";

#[test]
fn flowseal() {
    let all = names(&["general", "general (ALT)", "general (ALT2)", "general (ALT3)", "general (ALT4)", "general (EXP)"]);
    let pick = |i: &[usize]| i.iter().map(|i| all[*i].clone()).collect::<Vec<_>>();
    assert_eq!(flowseal_answers(&all, &pick(&[1, 2, 3, 5, 0]), Mode::Standard), ["1", "2", "1-4,6"]);
    assert_eq!(flowseal_answers(&all, &pick(&[0, 1, 3]), Mode::Standard), ["1", "2", "1,2,4"]);
    assert_eq!(flowseal_answers(&all, &all, Mode::Dpi), ["2", "1"]);

    // в константе строки с двумя пробелами в начале съедает «\» — возвращаем их
    let text = REPORT.replace("YouTubeWeb ", "  YouTubeWeb ").replace("    YouTubeWeb", "  YouTubeWeb");
    let r = parse_flowseal_report(&text, &pick(&[1, 2, 3]), Mode::Standard);
    assert_eq!((r[0].ok, r[0].total, r[0].ping_ok, r[0].details.len()), (35, 36, 16, 2));
    assert_eq!((r[1].mode.as_str(), r[1].blocked, r[1].total), ("dpi", 4, 40));
    assert!(r[2].failed && r[2].is_new());
    assert_eq!(flowseal_best(&text).as_deref(), Some("general (ALT)"));
    assert_eq!(flowseal_best("Best strategy: \r\n"), None);

    let list: Vec<_> = ["a", "b", "c"].map(|n| PickResult { name: n.into(), ..Default::default() }).into();
    let order = |v: Vec<PickResult>| v.into_iter().map(|r| r.name).collect::<String>();
    assert_eq!((order(put_first(list.clone(), Some("C"))), order(put_first(list, Some("x")))), ("cab".into(), "abc".into()));
}

#[test]
fn reports() {
    let (_t, z) = folder("report");
    let before = report_files(&z);
    let r = PickResult { name: "general".into(), mode: "std".into(), ok: 5, err: 1, total: 6, ping_ok: 2, details: names(&["  A : HTTP:OK | Ping: 5 ms"]), ..Default::default() };
    let failed = PickResult { name: "x".into(), failed: true, ..Default::default() };
    let f = save_report(&z, &[r.clone(), failed.clone()], Some("general"), Some("TUN")).unwrap();
    assert_eq!(new_flowseal_report(&z, &before), Some(f.clone()));
    assert_eq!(new_flowseal_report(&z, &report_files(&z)), None);
    let text = fs::read_to_string(f).unwrap();
    assert!(text.starts_with('\u{feff}') && text.contains("Configs    : 1 of 2 tested\r\n") && text.contains("VPN        : TUN"));
    // свой отчёт читается тем же разбором, что и отчёт Flowseal
    let back = parse_flowseal_report(&text, &names(&["general", "x"]), Mode::Standard);
    assert_eq!((&back[0], back[1].failed), (&r, true));
}

#[test]
fn vpn_by_ping() {
    let r = |lines: &[&str]| PickResult { details: names(lines), ..Default::default() };
    assert!(picked_through_vpn(&[r(&["  YouTubeWeb : | Ping: 0 ms", "  GoogleMain : | Ping: 0 ms"])]));
    assert!(!picked_through_vpn(&[r(&["  YouTubeWeb : | Ping: 23 ms", "  GoogleMain : | Ping: 0 ms", "  Cloudflare : | Ping: 0 ms"])]));
    assert!(!picked_through_vpn(&[]));
}

#[test]
fn services_and_vpn() {
    let s = |name: &str, display: &str, running| ServiceInfo { name: name.into(), display: display.into(), running };
    let level = |list: &[diag::Item], word: &str| list.iter().find(|i| (i.title.clone() + &i.detail).contains(word)).unwrap().level;
    let good = diag::service_checks(&[s("BFE", "", true), s("NordVPN", "", false)]);
    assert!(good.iter().all(|i| i.level == Level::Ok));
    let list = diag::service_checks(&[s("x", "Intel(R) Connectivity Network Service", true), s("KillerSvc", "", true), s("a", "My VPN", true), s("WINWS2", "", false)]);
    for w in ["Base Filtering", "Intel", "Killer", "winws2"] {
        assert_eq!(level(&list, w), Level::Bad, "{w}");
    }
    assert_eq!(level(&list, "службы VPN"), Level::Warn);
    assert!(list.iter().any(|i| i.fix == Some(Fix::RemoveServices(names(&["winws2"])))));

    for yes in ["FlClashX", "Meta Tunnel", "sing-tun", "TAP-Windows Adapter V9", "my tap", "wg0", "OpenVPN Wintun", "tun0 tun"] {
        assert!(diag::looks_like_tunnel(yes), "{yes}");
    }
    for no in ["Realtek PCIe GbE", "Teredo Tunneling Pseudo-Interface", "vEthernet (tun)", "Fortune", "staples", "wgx"] {
        assert!(!diag::looks_like_tunnel(no), "{no}");
    }
    let item = |tun: Option<&str>, fake: Option<&str>, acc| diag::vpn_item(tun.map(Into::into), fake.map(Into::into), acc);
    assert_eq!(item(None, None, ""), None);
    assert_eq!(item(Some("T"), None, "T").unwrap().level, Level::Ok);
    assert_eq!(item(Some("T"), None, "").unwrap().level, Level::Warn);
    assert_eq!(item(Some("T"), Some("x"), "T").unwrap().level, Level::Warn);
}

#[test]
fn dns_hosts_clock() {
    let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
    let level = |sys: &[&str], doh: &[&str]| {
        let v = |l: &[&str]| l.iter().map(|s| ip(s)).collect::<Vec<_>>();
        diag::dns_item(Some(v(sys)), &v(doh)).level
    };
    assert_eq!(level(&["142.250.1.1"], &[]), Level::Ok);
    assert_eq!(level(&["5.5.5.5"], &["5.5.5.5"]), Level::Ok);
    assert_eq!(level(&["5.5.5.5"], &["6.6.6.6"]), Level::Warn);
    assert_eq!(level(&["127.0.0.1", "172.16.0.1"], &[]), Level::Bad);
    assert_eq!(level(&[], &[]), Level::Bad);
    assert_eq!(diag::dns_item(None, &[]).level, Level::Warn);
    assert_eq!(diag::parse_doh(r#"{"Answer":[{"data":"alias."},{"data":"1.2.3.4"}]}"#), [ip("1.2.3.4")]);
    assert!(diag::parse_doh("нет").is_empty());

    assert_eq!(diag::hosts_item("# 1.1.1.1 youtube.com\r\n127.0.0.1 localhost").level, Level::Ok);
    assert_eq!(diag::hosts_item("  1.1.1.1 www.YouTube.com").level, Level::Warn);

    // список Flowseal: сайту хватает одного из адресов, чужой адрес мешает
    let list = "149.154.167.220 web.telegram.org\n149.154.167.220 t.me\n\n1.1.1.1 discord.com\n2.2.2.2 discord.com\n1.1.1.1 cdn.discordapp.com\n<b>мусор</b>\n3.3.3.3 a;b.com\n";
    let d = diag::hosts_diff("# 149.154.167.220 t.me\r\n9.9.9.9\tWEB.telegram.org\r\n2.2.2.2  discord.com # моё\r\n", list).unwrap();
    assert_eq!(d.lines, ["149.154.167.220 web.telegram.org", "149.154.167.220 t.me", "1.1.1.1 cdn.discordapp.com"]);
    assert_eq!(d.missing, [("Telegram", 2), ("Discord", 1)]);
    assert_eq!(d.other, ["web.telegram.org"]);
    let all = d.lines.join("\r\n") + "\r\n2.2.2.2 discord.com";
    assert_eq!(diag::hosts_diff(&all, list).unwrap(), diag::HostsDiff::default());
    // правильный адрес есть, но рядом старый: копировать нечего, старую строку надо убрать
    let d = diag::hosts_diff(&format!("9.9.9.9 t.me\n{all}"), list).unwrap();
    assert_eq!((d.lines.len(), d.other), (0, vec!["t.me".to_string()]));
    assert!(diag::hosts_diff("", "<html>404</html>").is_err());

    assert_eq!(diag::clock_item(-4.0).level, Level::Ok);
    assert!(diag::clock_item(-90.0).title.ends_with("отстают на 90 мин"));
    assert!(diag::clock_item(300.0).title.ends_with("спешат на 5 ч"));
    assert!(diag::clock_item(14400.0).title.ends_with("на 10 дн."));
}

#[test]
fn folder_and_discord() {
    let (t, z) = folder("папка");
    let app = t.0.join("ZapretGUI.exe");
    fs::write(&app, "").unwrap();
    let list = diag::folder_checks(&z, &app, Some(&t.0.parent().unwrap().to_string_lossy()));
    let levels: Vec<_> = list.iter().map(|i| i.level).collect();
    // кириллица, OneDrive, запись открыта, программу можно подменить, драйвера нет
    assert_eq!(levels, [Level::Warn, Level::Bad, Level::Bad, Level::Warn, Level::Bad]);

    for d in ["discord/Cache", "discord/Local Storage", "discordptb/GPUCache"] {
        fs::create_dir_all(t.0.join(d)).unwrap();
    }
    let closed = RefCell::new(Vec::new());
    assert_eq!(diag::clear_discord_cache(&t.0, |e| closed.borrow_mut().push(e.to_string())), 2);
    assert_eq!(*closed.borrow(), ["Discord.exe", "DiscordPTB.exe"]);
    assert!(!t.0.join("discord/Cache").exists() && t.0.join("discord/Local Storage").exists());
}
