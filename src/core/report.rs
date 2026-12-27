//! Письмо о проблеме: новая запись на GitHub. Отправляет её сам человек.
use crate::control::{Control, PickCheck};
use crate::diag::{Item, Level};
use crate::{lang::t, tf};
const URL: &str = "https://github.com/ryxIbtw/ZapretGUI/issues/new";
/// Ссылка открывается через Проводник, длинную он может обрезать.
const MAX_URL: usize = 1800;

pub struct Issue {
    pub url: String,
    /// Весь текст — для буфера обмена.
    pub full: String,
    /// Весь текст поместился в ссылку.
    pub fits: bool,
}

pub fn issue(what: &str, details: &str) -> Issue {
    let what = what.trim();
    let first = what.lines().next().unwrap_or_default().trim();
    let title = match first.chars().count() {
        0 => t("Проблема", "Problem").to_string(),
        1..=80 => first.into(),
        _ => first.chars().take(80).chain(['…']).collect(),
    };
    let head = if what.is_empty() { String::new() } else { format!("{what}\n\n") };
    let details = details.replace("\r\n", "\n");
    let full = tf!("{head}<details><summary>Сведения о системе и журнал</summary>\n\n```\n{details}\n```\n</details>\n", "{head}<details><summary>System info and log</summary>\n\n```\n{details}\n```\n</details>\n");
    let link = |title: &str, body: &str| format!("{URL}?title={}&body={}", escape(title), escape(body));
    let url = link(&title, &full);
    if url.len() <= MAX_URL {
        return Issue { url, full, fits: true };
    }
    let paste = t("<!-- Сведения скопированы: вставьте их сюда (Ctrl+V) -->", "<!-- The details are copied: paste them here (Ctrl+V) -->");
    // длинное описание тоже не влезет — оно есть в буфере обмена
    let short = [format!("{head}{paste}"), paste.into()].iter().map(|b| link(&title, b)).find(|u| u.len() <= MAX_URL);
    Issue { url: short.unwrap_or_else(|| link(t("Проблема", "Problem"), paste)), full, fits: false }
}

/// Что мешает обходу. None — проверка ещё идёт. Названий VPN и адресов здесь нет.
pub fn health(c: &Control, facts: Option<&(PickCheck, Vec<Item>)>) -> String {
    let wait = || t("проверяю…", "checking…").to_string();
    let vpn = facts.map_or_else(wait, |(v, _)| {
        let on = if v.fake.is_some() { t("включён, подменяет адреса", "on, fakes addresses") } else { t("включён", "on") };
        match (v.tun.is_some() || v.fake.is_some(), v.past) {
            (false, _) => t("нет", "no").into(),
            (_, true) => format!("{on}{}", t(", проверки идут мимо него", ", the checks go past it")),
            _ => format!("{on}{}", t(", проверки идут через него", ", the checks go through it")),
        }
    });
    let found = facts.map_or_else(wait, |(_, items)| {
        let bad: Vec<_> = items.iter().filter(|i| i.level != Level::Ok).map(|i| {
            format!("\r\n  [{}] {}", if i.level == Level::Bad { t("плохо", "bad") } else { t("внимание", "warning") }, i.title)
        }).collect();
        if bad.is_empty() { t("всё в порядке", "all good").into() } else { bad.concat() }
    });
    let ws = if c.z.has_ws() { c.z.ws_mode() } else { t("нет в этой версии", "not in this version").into() };
    tf!("Состояние: {}\r\nVPN: {vpn}  ·  YouTube WS: {ws}\r\nДиагностика: {found}", "State: {}\r\nVPN: {vpn}  ·  YouTube WS: {ws}\r\nDiagnostics: {found}", c.headline().title)
}

/// Журнал для чужих глаз: названия VPN и свои сайты скрыты.
pub fn hide_private(text: &str, vpn: &[String], own: &[(String, String)]) -> String {
    let hide = |text: String, what: &str, with: &str| if what.trim().chars().count() < 3 { text } else { text.replace(what, with) };
    let text = vpn.iter().fold(text.to_string(), |s, name| hide(s, name, "VPN"));
    own.iter().fold(text, |s, (name, url)| {
        let site = t("свой сайт", "own site");
        hide(hide(s, &format!("{name} ({url})"), site), url, site)
    })
}

fn escape(s: &str) -> String {
    s.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { out.push(b.into()) } else { out += &format!("%{b:02X}") }
        out
    })
}
