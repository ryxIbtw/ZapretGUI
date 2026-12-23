//! Настройки программы: обычно в реестре (HKCU\Software\ZapretGUI), в переносном режиме — в ZapretGUI.ini рядом с exe.
//! Имена настроек и место те же, что у версии на C#.
use super::read_text;
use super::sys::{reg_delete, reg_get, reg_set, wide};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::*;

// сборки для показа и замеров настоящих настроек не касаются
const NAME: &str = if cfg!(feature = "beside") { "ZapretGUI-demo" } else { "ZapretGUI" };
const INI_HEAD: &str = "# Настройки ZapretGUI (переносной режим). Удалите файл, чтобы вернуться к настройкам в реестре.\r\n";

pub enum Prefs {
    Registry { key: String },
    Ini { path: PathBuf, values: BTreeMap<String, String> },
    /// «Удалить всё»: настройки стёрты, программа закрывается — ничего больше не записывать.
    Wiped { data: PathBuf },
}

impl Prefs {
    /// Есть ZapretGUI.ini рядом с программой — переносной режим, иначе реестр.
    pub fn open(exe_dir: &Path) -> Prefs {
        let ini = exe_dir.join("ZapretGUI.ini");
        if ini.is_file() { Prefs::open_ini(ini) } else { Prefs::Registry { key: format!(r"Software\{NAME}") } }
    }

    pub fn open_ini(path: PathBuf) -> Prefs {
        let values = parse_ini(&read_text(&path).unwrap_or_default());
        Prefs::Ini { path, values }
    }

    pub fn portable(&self) -> bool {
        matches!(self, Prefs::Ini { .. })
    }

    /// Где журнал, статистика и история подборов: %APPDATA%\ZapretGUI или папка ZapretGUI-data рядом с программой.
    pub fn data_dir(&self) -> PathBuf {
        match self {
            Prefs::Ini { path, .. } => path.with_file_name("ZapretGUI-data"),
            Prefs::Registry { .. } => PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(NAME),
            Prefs::Wiped { data } => data.clone(),
        }
    }

    pub fn get(&self, name: &str) -> Option<String> {
        match self {
            Prefs::Ini { values, .. } => values.get(name).cloned(),
            Prefs::Registry { key } => reg_get(HKEY_CURRENT_USER, key, name),
            Prefs::Wiped { .. } => None,
        }
    }

    pub fn get_or(&self, name: &str, def: &str) -> String {
        self.get(name).unwrap_or_else(|| def.into())
    }

    pub fn flag(&self, name: &str, def: bool) -> bool {
        self.get(name).map_or(def, |v| v == "1")
    }

    pub fn set(&mut self, name: &str, value: &str) -> std::io::Result<()> {
        match self {
            Prefs::Ini { path, values } => {
                values.insert(name.into(), value.into());
                std::fs::write(path, format_ini(values))
            }
            Prefs::Registry { key } => reg_set(HKEY_CURRENT_USER, key, name, value),
            Prefs::Wiped { .. } => Ok(()),
        }
    }

    /// Все настройки (имя → значение) — для резервной копии.
    pub fn all(&self) -> BTreeMap<String, String> {
        match self {
            Prefs::Ini { values, .. } => values.clone(),
            Prefs::Registry { key } => reg_all(key),
            Prefs::Wiped { .. } => BTreeMap::new(),
        }
    }

    /// Переносной режим: настройки — в ZapretGUI.ini рядом с программой, журнал и статистика — в папку рядом.
    pub fn to_ini(&mut self, exe_dir: &Path) -> std::io::Result<()> {
        let path = exe_dir.join("ZapretGUI.ini");
        let values = self.all();
        std::fs::write(&path, format_ini(&values))?;
        let new = Prefs::Ini { path, values };
        copy_data(&self.data_dir(), &new.data_dir());
        *self = new;
        Ok(())
    }

    /// Обратно в реестр. Файл не удаляется, а переименовывается.
    pub fn to_registry(&mut self) -> std::io::Result<()> {
        self.to_key(&format!(r"Software\{NAME}"))
    }

    pub fn to_key(&mut self, key: &str) -> std::io::Result<()> {
        let Prefs::Ini { path, values } = self else { return Ok(()) };
        for (k, v) in values.iter() {
            reg_set(HKEY_CURRENT_USER, key, k, v)?;
        }
        std::fs::rename(&path, aside(path, "bak"))?;
        let new = Prefs::Registry { key: key.into() };
        copy_data(&self.data_dir(), &new.data_dir());
        *self = new;
        Ok(())
    }

    /// Стирает все настройки программы. Файл переносного режима остаётся под другим именем.
    pub fn wipe(&mut self) {
        let data = self.data_dir();
        match self {
            Prefs::Registry { key } => reg_delete(HKEY_CURRENT_USER, key),
            Prefs::Ini { path, .. } => drop(std::fs::rename(&path, aside(path, "deleted"))),
            Prefs::Wiped { .. } => {}
        }
        *self = Prefs::Wiped { data };
    }
}

fn aside(ini: &Path, tail: &str) -> PathBuf {
    let time = super::dt::Dt::now().iso().replace(['-', ':'], "").replace(' ', "-");
    ini.with_file_name(format!("ZapretGUI.ini.{tail}-{time}"))
}

/// Журнал, статистика и история подборов копируются на новое место; старые остаются, готовые не заменяются.
fn copy_data(from: &Path, to: &Path) {
    for name in ["events.log", "stats.tsv", "pick-history.tsv"] {
        let (from, to) = (from.join(name), to.join(name));
        if from.is_file() && !to.exists() {
            let _ = std::fs::create_dir_all(to.parent().unwrap_or(&to));
            let _ = std::fs::copy(from, to);
        }
    }
}

pub fn parse_ini(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter(|l| !l.starts_with(['#', ';', '=']))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), unescape(v)))
        .collect()
}

pub fn format_ini(values: &BTreeMap<String, String>) -> String {
    values.iter().fold(INI_HEAD.to_string(), |s, (k, v)| s + k + "=" + &escape(v) + "\r\n")
}

pub fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\r', "").replace('\n', "\\n")
}

/// За один проход: иначе «C:\\new» (так записан путь C:\new) читался бы как «C:», перенос строки и «ew».
pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match (c, it.peek()) {
            ('\\', Some('\\')) => {
                it.next();
                out.push('\\');
            }
            ('\\', Some('n')) => {
                it.next();
                out.push('\n');
            }
            _ => out.push(c), // одиночная «\» (файл правили руками) остаётся как есть
        }
    }
    out
}

fn reg_all(key: &str) -> BTreeMap<String, String> {
    let mut res = BTreeMap::new();
    let mut h: HKEY = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(key).as_ptr(), 0, KEY_READ, &mut h) } != ERROR_SUCCESS {
        return res;
    }
    let mut name = vec![0u16; 16_384]; // самое длинное имя значения в реестре
    for i in 0.. {
        let mut len = name.len() as u32;
        let null = std::ptr::null_mut();
        let r = unsafe { RegEnumValueW(h, i, name.as_mut_ptr(), &mut len, null, null.cast(), null.cast(), null.cast()) };
        if r == ERROR_NO_MORE_ITEMS || r != ERROR_SUCCESS {
            break;
        }
        let n = String::from_utf16_lossy(&name[..len as usize]);
        if let Some(v) = reg_get(HKEY_CURRENT_USER, key, &n) {
            res.insert(n, v);
        }
    }
    unsafe { RegCloseKey(h) };
    res
}
