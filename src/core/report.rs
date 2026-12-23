//! Письмо о проблеме: новая запись на GitHub. Отправляет её сам человек.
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

fn escape(s: &str) -> String {
    s.bytes().fold(String::new(), |mut out, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { out.push(b.into()) } else { out += &format!("%{b:02X}") }
        out
    })
}
