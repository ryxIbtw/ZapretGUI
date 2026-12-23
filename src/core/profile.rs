//! Профили настроек: стратегия, игровой фильтр, IPSet и режим YouTube WS под одним именем.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: String,
    pub strategy: String,
    pub game: String,
    pub ipset: String,
    /// Режим YouTube WS; пусто — профиль сохранён старой версией, режим не трогать.
    pub ws: String,
}

pub fn clean(s: &str) -> String {
    s.replace(['|', ';'], " ")
}

/// Режим WS лежит отдельно (ProfilesWs): прошлые версии программы понимают только четыре поля в Profiles.
pub fn load(main: &str, ws: &str) -> Vec<Profile> {
    let modes: Vec<(&str, &str)> =
        ws.split(';').filter_map(|p| p.split_once('|')).filter(|(_, m)| !m.contains('|')).collect();
    main.split(';')
        .filter_map(|part| {
            let p: Vec<&str> = part.split('|').collect();
            let [name, strategy, game, ipset] = p[..] else { return None };
            let ws = modes.iter().rev().find(|(n, _)| *n == name).map_or("", |(_, m)| *m);
            Some(Profile { name: name.into(), strategy: strategy.into(), game: game.into(), ipset: ipset.into(), ws: ws.into() })
        })
        .collect()
}

pub fn save_main(list: &[Profile]) -> String {
    let v: Vec<String> =
        list.iter().map(|p| format!("{}|{}|{}|{}", clean(&p.name), clean(&p.strategy), p.game, p.ipset)).collect();
    v.join(";")
}

pub fn save_ws(list: &[Profile]) -> String {
    let v: Vec<String> =
        list.iter().filter(|p| !p.ws.is_empty()).map(|p| format!("{}|{}", clean(&p.name), clean(&p.ws))).collect();
    v.join(";")
}

impl Profile {
    /// Строка файла профилей: имя|стратегия|игровой фильтр|ipset и, если известен, |режим WS.
    pub fn to_line(&self) -> String {
        let ws = if self.ws.is_empty() { String::new() } else { format!("|{}", clean(&self.ws)) };
        save_main(std::slice::from_ref(self)) + &ws
    }

    /// None — строка не похожа на профиль.
    pub fn from_line(line: &str) -> Option<Profile> {
        let p: Vec<&str> = line.split('|').collect();
        if line.starts_with('#') || !(4..=5).contains(&p.len()) || p[0].trim().is_empty() || p[0].chars().count() > 60 {
            return None;
        }
        if !["disabled", "all", "tcp", "udp"].contains(&p[2]) || !["any", "none", "loaded"].contains(&p[3].trim()) {
            return None;
        }
        Some(Profile {
            name: clean(p[0].trim()),
            strategy: p[1].trim().into(),
            game: p[2].into(),
            ipset: p[3].trim().into(),
            ws: p.get(4).map(|w| clean(w.trim())).unwrap_or_default(),
        })
    }
}
