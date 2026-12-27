//! Мелочи Windows: строки, реестр, запуск системных программ без окна.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows_sys::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::*;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

pub(crate) fn reg_get(root: HKEY, key: &str, name: &str) -> Option<String> {
    let (k, n) = (wide(key), wide(name));
    let mut size = 0u32;
    let read = |buf: *mut u16, size: &mut u32| unsafe {
        RegGetValueW(root, k.as_ptr(), n.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.cast(), size)
    };
    if read(std::ptr::null_mut(), &mut size) != ERROR_SUCCESS {
        return None;
    }
    let mut buf = vec![0u16; size as usize / 2 + 1];
    size = buf.len() as u32 * 2;
    (read(buf.as_mut_ptr(), &mut size) == ERROR_SUCCESS).then(|| from_wide(&buf))
}

/// Удаляет раздел со всем, что в нём.
pub(crate) fn reg_delete(root: HKEY, key: &str) {
    unsafe { RegDeleteTreeW(root, wide(key).as_ptr()) };
}

pub(crate) fn reg_set(root: HKEY, key: &str, name: &str, value: &str) -> std::io::Result<()> {
    let (k, n, v) = (wide(key), wide(name), wide(value));
    let r = unsafe { RegSetKeyValueW(root, k.as_ptr(), n.as_ptr(), REG_SZ, v.as_ptr().cast(), v.len() as u32 * 2) };
    if r == ERROR_SUCCESS { Ok(()) } else { Err(std::io::Error::from_raw_os_error(r as i32)) }
}

/// Папка System32. Программы запускаются из неё по полному пути: папка самой ZapretGUI в поиске не участвует.
pub fn system_dir() -> PathBuf {
    let mut buf = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    PathBuf::from(String::from_utf16_lossy(&buf[..n.min(buf.len())]))
}

fn system_command(exe: &str, args: &str) -> Command {
    let mut c = Command::new(system_dir().join(exe));
    c.raw_arg(args).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).stderr(Stdio::null());
    c
}

/// Код выхода системной программы; None — не запустилась или не закончила за 15 секунд.
pub fn run(exe: &str, args: &str) -> Option<i32> {
    let mut p = system_command(exe, args).stdout(Stdio::null()).spawn().ok()?;
    wait(&mut p, Duration::from_secs(15))
}

/// Что напечатала системная программа.
pub fn run_output(exe: &str, args: &str) -> Option<String> {
    system_command(exe, args).output().ok().map(|o| oem(&o.stdout))
}

pub(crate) fn wait(p: &mut std::process::Child, limit: Duration) -> Option<i32> {
    let start = Instant::now();
    loop {
        match p.try_wait() {
            Ok(Some(s)) => return s.code(),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
            _ => return None,
        }
    }
}

/// Консольные программы пишут в кодировке OEM (для русского — cp866).
pub fn oem(b: &[u8]) -> String {
    let len = b.len() as i32;
    if len == 0 {
        return String::new();
    }
    unsafe {
        let n = MultiByteToWideChar(CP_OEMCP, 0, b.as_ptr(), len, std::ptr::null_mut(), 0);
        let mut w = vec![0u16; n as usize];
        MultiByteToWideChar(CP_OEMCP, 0, b.as_ptr(), len, w.as_mut_ptr(), n);
        String::from_utf16_lossy(&w)
    }
}

/// Строка Windows по указателю; пустой указатель — пустая строка.
///
/// # Safety
/// Указатель должен быть пустым или вести на строку с нулём в конце.
pub(crate) unsafe fn from_ptr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let len = (0..).take_while(|i| *p.add(*i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
    }
}

/// Номера работающих процессов с такими именами файлов.
pub fn processes(names: &[&str]) -> Vec<u32> {
    all_processes().into_iter().filter(|(_, name)| names.iter().any(|p| name.eq_ignore_ascii_case(p))).map(|(pid, _)| pid).collect()
}

/// Номер и имя файла каждого процесса.
fn all_processes() -> Vec<(u32, String)> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let mut res = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return res;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut e);
        while more != 0 {
            res.push((e.th32ProcessID, from_wide(&e.szExeFile)));
            more = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    res
}

/// Запущенные программы с окном: имя файла и заголовок окна, по алфавиту. Части самой Windows и ZapretGUI не нужны.
pub fn window_programs() -> Vec<(String, String)> {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    const SKIP: [&str; 8] = [
        "explorer.exe", "ApplicationFrameHost.exe", "TextInputHost.exe", "SystemSettings.exe",
        "ShellExperienceHost.exe", "SearchHost.exe", "StartMenuExperienceHost.exe", "LockApp.exe",
    ];
    unsafe extern "system" fn each(w: HWND, out: LPARAM) -> i32 {
        unsafe {
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(w, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4);
            let tool = GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0;
            if IsWindowVisible(w) != 0 && cloaked == 0 && !tool && GetWindow(w, GW_OWNER).is_null() {
                let mut title = [0u16; 200];
                let n = GetWindowTextW(w, title.as_mut_ptr(), title.len() as i32);
                let mut pid = 0;
                GetWindowThreadProcessId(w, &mut pid);
                if n > 0 && pid != std::process::id() {
                    (*(out as *mut Vec<(u32, String)>)).push((pid, from_wide(&title)));
                }
            }
        }
        1
    }
    let mut windows: Vec<(u32, String)> = Vec::new();
    unsafe { EnumWindows(Some(each), &raw mut windows as LPARAM) };
    let names: std::collections::HashMap<u32, String> = all_processes().into_iter().collect();
    let mut all: Vec<(String, String)> = windows.into_iter().filter_map(|(pid, title)| Some((names.get(&pid)?.clone(), title))).collect();
    all.retain(|(name, _)| !name.eq_ignore_ascii_case("ZapretGUI.exe") && !SKIP.iter().any(|s| s.eq_ignore_ascii_case(name)));
    all.sort_by_key(|(name, _)| name.to_lowercase());
    all.dedup_by(|a, b| a.0.eq_ignore_ascii_case(&b.0));
    all
}

pub(crate) fn kill(pid: u32) {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            TerminateProcess(h, 1);
            WaitForSingleObject(h, 3000);
            CloseHandle(h);
        }
    }
}

/// Число из реестра (DWORD или QWORD).
pub(crate) fn reg_number(root: HKEY, key: &str, name: &str) -> Option<u64> {
    let (k, n) = (wide(key), wide(name));
    let (mut value, mut size) = (0u64, 8u32);
    let kinds = RRF_RT_REG_DWORD | RRF_RT_REG_QWORD;
    let r = unsafe { RegGetValueW(root, k.as_ptr(), n.as_ptr(), kinds, std::ptr::null_mut(), (&raw mut value).cast(), &mut size) };
    (r == ERROR_SUCCESS).then_some(value)
}

pub(crate) fn reg_set_dword(root: HKEY, key: &str, name: &str, value: u32) -> std::io::Result<()> {
    let r = unsafe { RegSetKeyValueW(root, wide(key).as_ptr(), wide(name).as_ptr(), REG_DWORD, (&raw const value).cast(), 4) };
    if r == ERROR_SUCCESS { Ok(()) } else { Err(std::io::Error::from_raw_os_error(r as i32)) }
}

/// Имена вложенных разделов реестра.
pub(crate) fn reg_keys(root: HKEY, key: &str) -> Vec<String> {
    let mut res = Vec::new();
    let mut h: HKEY = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(root, wide(key).as_ptr(), 0, KEY_READ, &mut h) != ERROR_SUCCESS {
            return res;
        }
        let mut buf = [0u16; 256];
        while RegEnumKeyW(h, res.len() as u32, buf.as_mut_ptr(), buf.len() as u32) == ERROR_SUCCESS {
            res.push(from_wide(&buf));
        }
        RegCloseKey(h);
    }
    res
}

/// Случайное имя для временного файла: предсказуемое могла бы занять чужая программа.
pub(crate) fn random_name() -> String {
    use std::hash::{BuildHasher, RandomState};
    format!("{:016x}", RandomState::new().hash_one(std::process::id()))
}

/// Ждёт, пока закроется программа с этим номером, но не дольше ms.
pub fn wait_pid(pid: u32, ms: u32) {
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, ms);
            CloseHandle(h);
        }
    }
}

/// Работа в нескольких потоках; ответы — в порядке задач.
pub(crate) fn parallel<T: Sync, R: Send>(items: &[T], threads: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads.min(items.len()) {
            s.spawn(|| {
                while let Some((i, item)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, items.get(i)?))) {
                    let r = f(item);
                    out.lock().unwrap().push((i, r));
                }
            });
        }
    });
    let mut out = out.into_inner().unwrap();
    out.sort_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, r)| r).collect()
}

/// Открывает адрес или окно параметров Windows, как двойной щелчок.
pub fn open(target: &str) {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let none = std::ptr::null();
    unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide(target).as_ptr(), none, none, SW_SHOWNORMAL) };
}

/// Светлая ли тема у программ в Windows.
pub fn windows_light() -> bool {
    reg_number(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme") == Some(1)
}

/// Занимает имя до конца работы программы; false — его уже держит другая копия.
pub fn only_instance(name: &str) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 1, wide(name).as_ptr());
        !h.is_null() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

/// Показывает файл в проводнике.
pub fn show_in_folder(file: &std::path::Path) {
    let explorer = system_dir().parent().map(|w| w.join("explorer.exe")).unwrap_or_default();
    let _ = Command::new(explorer).raw_arg(format!("/select,\"{}\"", file.display())).spawn();
}

/// Открывает файл или сайт обычной программой человека. Через проводник — чтобы она не получила права администратора.
pub fn open_unelevated(target: &str) {
    let explorer = system_dir().parent().map(|w| w.join("explorer.exe")).unwrap_or_default();
    let _ = Command::new(explorer).raw_arg(format!("\"{}\"", target.replace('"', ""))).spawn();
}

/// Кладёт текст в буфер обмена. owner — окно программы.
pub fn copy_text(owner: isize, text: &str) -> bool {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::*;
    const CF_UNICODETEXT: u32 = 13;
    let w = wide(text);
    unsafe {
        // буфер может на мгновение держать другая программа
        if !(0..10).any(|i| {
            std::thread::sleep(Duration::from_millis(if i == 0 { 0 } else { 20 }));
            OpenClipboard(owner as _) != 0
        }) {
            return false;
        }
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2);
        let p = if h.is_null() { std::ptr::null_mut() } else { GlobalLock(h) };
        let mut ok = false;
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(w.as_ptr(), p.cast(), w.len());
            GlobalUnlock(h);
            ok = !SetClipboardData(CF_UNICODETEXT, h).is_null();
        }
        if !ok && !h.is_null() {
            GlobalFree(h); // после удачи память принадлежит Windows
        }
        CloseClipboard();
        ok
    }
}

/// Текст из буфера обмена; None — текста там нет.
pub fn clipboard_text(owner: isize) -> Option<String> {
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::*;
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(owner as _) == 0 {
            return None;
        }
        let h = GetClipboardData(CF_UNICODETEXT);
        let p = if h.is_null() { std::ptr::null_mut() } else { GlobalLock(h) };
        let text = (!p.is_null()).then(|| {
            // размер блока известен: строка без нуля в конце не уведёт за его край
            let s = from_wide(std::slice::from_raw_parts(p.cast::<u16>(), GlobalSize(h) / 2));
            GlobalUnlock(h);
            s
        });
        CloseClipboard();
        text
    }
}

/// Окно «Сохранить как»; None — отменили. Ждёт ответа, поэтому вызывается из фонового потока.
pub fn ask_save_path(owner: isize, name: &str) -> Option<PathBuf> {
    ask_path(owner, name, None)
}

/// Окно «Открыть»: ext — какие файлы показывать, например «exe».
pub fn ask_open_path(owner: isize, ext: &str) -> Option<PathBuf> {
    ask_path(owner, "", Some(ext))
}

fn ask_path(owner: isize, name: &str, open: Option<&str>) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let ext = open.or(name.rsplit_once('.').map(|(_, e)| e)).unwrap_or("txt");
    let filter = wide(&format!("*.{ext}\0*.{ext}\0{}\0*.*\0", super::lang::t("Все файлы", "All files")));
    let ext = wide(ext);
    let mut file = [0u16; 1024];
    file.iter_mut().zip(name.encode_utf16().take(1000)).for_each(|(to, c)| *to = c);
    unsafe {
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        o.hwndOwner = owner as _;
        o.lpstrFilter = filter.as_ptr();
        o.lpstrFile = file.as_mut_ptr();
        o.nMaxFile = file.len() as u32;
        o.lpstrDefExt = ext.as_ptr();
        o.Flags = OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY;
        let ok = if open.is_some() {
            o.Flags |= OFN_FILEMUSTEXIST;
            GetOpenFileNameW(&mut o)
        } else {
            o.Flags |= OFN_OVERWRITEPROMPT;
            GetSaveFileNameW(&mut o)
        };
        (ok != 0).then(|| PathBuf::from(from_wide(&file)))
    }
}

/// Цвет акцента Windows. Серый не годится: включённое не отличить от выключенного.
pub fn windows_accent() -> Option<super::theme::Rgb> {
    let v = reg_number(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\DWM", "AccentColor")? as u32;
    let c = [v & 255, v >> 8 & 255, v >> 16 & 255];
    (c.iter().max()? - c.iter().min()? >= 40).then(|| super::theme::Rgb(c[0] << 16 | c[1] << 8 | c[2]))
}

/// Открывает окно консоли с этим .bat (права у него будут те же, что у программы).
pub fn open_console(bat: &std::path::Path, arg: &str) {
    let mut c = Command::new(system_dir().join("cmd.exe"));
    c.raw_arg(format!("/c \"\"{}\" {arg}\"", bat.display())).creation_flags(CREATE_NEW_CONSOLE);
    let _ = c.current_dir(bat.parent().unwrap_or(bat)).spawn();
}

/// Включена ли в Windows высокая контрастность.
pub fn high_contrast() -> bool {
    use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW};
    unsafe {
        let mut h: HIGHCONTRASTW = std::mem::zeroed();
        h.cbSize = size_of::<HIGHCONTRASTW>() as u32;
        SystemParametersInfoW(SPI_GETHIGHCONTRAST, h.cbSize, (&raw mut h).cast(), 0) != 0 && h.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}

/// «Размер текста» из специальных возможностей Windows, в процентах: от 100 до 225.
pub fn text_scale() -> u32 {
    reg_number(HKEY_CURRENT_USER, r"Software\Microsoft\Accessibility", "TextScaleFactor").map_or(100, |n| n.clamp(100, 225) as u32)
}

/// Включены ли в Windows «Эффекты анимации».
pub fn animations() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut on = 1i32;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) == 0 || on != 0 }
}

/// SHA-256 файла большими буквами, как его показывает certutil.
pub fn file_sha256(path: &std::path::Path) -> Option<String> {
    sha256(&std::fs::read(path).ok()?)
}

pub fn sha256(data: &[u8]) -> Option<String> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut out = [0u8; 32];
    let r = unsafe {
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, data.as_ptr(), u32::try_from(data.len()).ok()?, out.as_mut_ptr(), 32)
    };
    (r == 0).then(|| out.iter().map(|b| format!("{b:02X}")).collect())
}

/// Как в Windows настроено сглаживание букв: 0 — оттенками серого, 1 — ClearType, 2 — ClearType с обратным порядком полосок.
pub fn lcd_text() -> u8 {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let get = |what| {
        let mut v = 0u32;
        unsafe { SystemParametersInfoW(what, 0, (&raw mut v).cast(), 0) };
        v
    };
    if get(SPI_GETFONTSMOOTHING) == 0 || get(SPI_GETFONTSMOOTHINGTYPE) != FE_FONTSMOOTHINGCLEARTYPE {
        return 0;
    }
    if get(SPI_GETFONTSMOOTHINGORIENTATION) == FE_FONTSMOOTHINGORIENTATIONBGR { 2 } else { 1 }
}
