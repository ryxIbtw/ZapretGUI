//! По-английски — без русских слов. Отдельный файл: язык общий на всю программу.
use std::sync::Arc;
use zcore::control::*;
use zcore::prefs::Prefs;
use zcore::zapret::Zapret;

fn clean(s: &str) {
    assert!(!s.chars().any(|c| ('а'..='я').contains(&c.to_ascii_lowercase()) || ('А'..='Я').contains(&c)), "{s}");
}

#[test]
fn no_russian_words() {
    zcore::lang::set_en(true);
    let dir = std::env::temp_dir().join(format!("zapretgui-rs-en-{}", std::process::id()));
    for d in ["bin", "lists", "utils", "old-strategies"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    std::fs::write(dir.join("ZapretGUI.ini"), "Lang=en\r\n").unwrap();
    std::fs::write(dir.join("general.bat"), "start \"x\" \"%BIN%winws.exe\" --wf-tcp=80 --filter-tcp=80\r\n").unwrap();
    std::fs::write(dir.join(r"bin\winws.exe"), "x").unwrap();
    std::fs::write(dir.join(r"old-strategies\a.bat"), "x").unwrap();
    let mut c = Control::new(Prefs::open(&dir), Arc::new(Zapret::new(&dir)), &Seen::default());
    TABS.iter().for_each(|t| clean(t.get()));
    let mut ids = Vec::new();
    for tab in 0..4 {
        for r in c.settings(tab) {
            ids.push(r.id);
            clean(r.name);
            clean(&r.hint);
            clean(r.id.help());
            match r.look {
                Look::Choice(v, all) if r.id != Setting::Lang => {
                    clean(&v);
                    all.iter().for_each(|(s, _)| clean(s));
                }
                Look::Button(v) => clean(&v),
                _ => {}
            }
        }
    }
    let now = zcore::dt::Dt::now();
    // что показывают окна с вопросами
    for id in ids {
        if matches!(id, Setting::Tile(_) | Setting::Schedule) {
            continue;
        }
        c.press_setting(id);
        if let Some(p) = c.prompt() {
            clean(p.title);
            clean(p.hint);
        }
        c.accept_prompt(&["?".into(), "?".into()]);
        if let Some(p) = c.prompt() {
            clean(&p.error);
        }
        c.close_prompt();
        while let Some(d) = c.dialog() {
            clean(&d.title);
            clean(&d.text);
            d.buttons.iter().for_each(|b| clean(b));
            c.answer(now, 0);
        }
        c.close_editor();
        c.effects();
    }
    for k in [EditKind::Domains, EditKind::Exclude, EditKind::Ips, EditKind::Targets, EditKind::Services, EditKind::Apps, EditKind::Profiles] {
        clean(k.title());
        clean(k.hint());
        clean(k.placeholder());
    }
    // не запустился обход, потому что не хватает файлов; ни одна стратегия не подошла
    c.toggle();
    c.finished(now, Err("x".into()), &Seen::default());
    let d = c.dialog().unwrap().clone();
    d.buttons.iter().for_each(|b| clean(b));
    clean(&(d.title + &d.text));
    c.answer(now, 0);
    c.open_setup(now);
    c.setup_checked(PickCheck { curl: true, ..Default::default() });
    c.start_pick();
    c.picked(now, Picked::default(), &Seen::default(), true);
    for s in c.steps().unwrap() {
        clean(&s.title);
        clean(&s.text);
        clean(s.button);
    }
    c.close_steps();
    use zcore::net::Stop;
    for stop in [Stop::Name, Stop::Dns, Stop::Local, Stop::Address, Stop::Cert, Stop::Secure, Stop::Answer] {
        c.check_site("shop.com");
        c.probed(None, Some(stop), None, false);
        clean(&c.site_check().unwrap().text.text);
    }
    let h = c.headline();
    clean(&h.title);
    clean(&h.sub);
    clean(&c.tray_tip());
    let _ = std::fs::remove_dir_all(&dir);
}
