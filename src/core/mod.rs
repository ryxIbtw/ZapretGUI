pub mod backup;
pub mod control;
pub mod diag;
pub mod direct;
pub mod dt;
pub mod flow_test;
pub mod folder_acl;
pub mod journal;
pub mod lang;
pub mod list_file;
pub mod net;
pub mod net_check;
pub mod net_id;
pub mod pick;
pub mod place;
pub mod prefs;
pub mod profile;
pub mod recovery;
pub mod report;
pub mod shell;
pub mod stats;
pub mod stats_text;
pub mod sys;
pub mod task;
pub mod theme;
pub mod update;
pub mod winws;
pub mod zapret;
pub mod zip;

/// Файл целиком: UTF-8 с меткой BOM или без неё; битые байты не мешают прочитать остальное.
pub fn read_text(path: &std::path::Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_string())
}

/// Дописать строку в конец файла, создав папку, если её ещё нет.
pub(crate) fn append_line(path: &std::path::Path, line: &str) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    f.write_all(format!("{line}\r\n").as_bytes())
}
