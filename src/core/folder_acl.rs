//! Права на папку zapret. Из неё служба запускается от имени SYSTEM, а задачи планировщика — с наивысшими правами,
//! поэтому менять файлы в ней должны только администраторы (как в Program Files).
use super::lang::t;
use super::sys::{from_wide, wide};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

/// Администраторы, SYSTEM, TrustedInstaller, «создатель-владелец».
const TRUSTED: [&str; 4] =
    ["S-1-5-32-544", "S-1-5-18", "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464", "S-1-3-0"];

/// Запись, дозапись, удаление вложенных, удаление, смена прав и владельца, GENERIC_ALL, GENERIC_WRITE.
const WRITE_MASK: u32 = 0x2 | 0x4 | 0x40 | 0x1_0000 | 0x4_0000 | 0x8_0000 | 0x1000_0000 | 0x4000_0000;

/// Права папки zapret: владелец — «Администраторы», без наследования от диска,
/// администраторы и SYSTEM — полный доступ, пользователи — чтение и запуск.
pub const HARD: &str = "O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;0x1200a9;;;BU)";
/// Вложенный файл без своих прав: всё наследуется от папки.
const INHERIT: &str = "O:BAD:";

/// Описание прав объекта; память освобождается сама.
struct Sd {
    ptr: PSECURITY_DESCRIPTOR,
    owner: PSID,
    dacl: *mut ACL,
}

impl Drop for Sd {
    fn drop(&mut self) {
        unsafe { LocalFree(self.ptr) };
    }
}

impl Sd {
    fn of(path: &Path) -> Option<Sd> {
        let mut s = Sd { ptr: null_mut(), owner: null_mut(), dacl: null_mut() };
        let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
        let p = wide(&path.to_string_lossy());
        let r = unsafe {
            GetNamedSecurityInfoW(p.as_ptr(), SE_FILE_OBJECT, what, &mut s.owner, null_mut(), &mut s.dacl, null_mut(), &mut s.ptr)
        };
        (r == ERROR_SUCCESS).then_some(s)
    }

    fn from_text(sddl: &str) -> Option<Sd> {
        let mut s = Sd { ptr: null_mut(), owner: null_mut(), dacl: null_mut() };
        let (mut present, mut default) = (0, 0);
        unsafe {
            let text = wide(sddl);
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(text.as_ptr(), SDDL_REVISION_1, &mut s.ptr, null_mut()) == 0 {
                return None;
            }
            GetSecurityDescriptorOwner(s.ptr, &mut s.owner, &mut default);
            GetSecurityDescriptorDacl(s.ptr, &mut present, &mut s.dacl, &mut default);
        }
        Some(s)
    }

    /// Права не наследуются от папки выше.
    fn protected(&self) -> bool {
        let (mut control, mut rev) = (0, 0);
        unsafe { GetSecurityDescriptorControl(self.ptr, &mut control, &mut rev) };
        control & SE_DACL_PROTECTED != 0
    }

    /// Кто, кроме администраторов и SYSTEM, может менять объект; None — никто.
    fn others(&self) -> Option<String> {
        if !self.owner.is_null() && !trusted(self.owner) {
            return Some(name(self.owner) + t(" (владелец)", " (owner)"));
        }
        if self.dacl.is_null() {
            return Some(t("все", "everyone").into()); // прав нет совсем — доступ открыт всем
        }
        let count = unsafe { (*self.dacl).AceCount };
        for i in 0..u32::from(count) {
            let mut ace = null_mut();
            if unsafe { GetAce(self.dacl, i, &mut ace) } == 0 {
                continue;
            }
            let a = ace as *const ACCESS_ALLOWED_ACE;
            // 0 — разрешающая запись; записи «только для вложенных» тоже считаются: внутри они дают запись
            let (kind, mask, sid) = unsafe { ((*a).Header.AceType, (*a).Mask, (&raw const (*a).SidStart) as PSID) };
            if kind == 0 && mask & WRITE_MASK != 0 && !trusted(sid) {
                return Some(name(sid));
            }
        }
        None
    }

    fn apply(&self, path: &Path, protect: u32) -> bool {
        let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | protect;
        let p = wide(&path.to_string_lossy());
        unsafe { SetNamedSecurityInfoW(p.as_ptr(), SE_FILE_OBJECT, what, self.owner, null_mut(), self.dacl, null()) == ERROR_SUCCESS }
    }
}

fn sid_text(sid: PSID) -> String {
    let mut p = null_mut();
    unsafe {
        if ConvertSidToStringSidW(sid, &mut p) == 0 {
            return String::new();
        }
        let len = (0..).take_while(|i| *p.add(*i) != 0).count();
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
        LocalFree(p.cast());
        s
    }
}

fn trusted(sid: PSID) -> bool {
    TRUSTED.contains(&sid_text(sid).as_str())
}

/// «КОМПЬЮТЕР\имя» или сам SID, если имени нет.
fn name(sid: PSID) -> String {
    let (mut n, mut d) = ([0u16; 256], [0u16; 256]);
    let (mut nl, mut dl, mut kind) = (256, 256, 0);
    let ok = unsafe { LookupAccountSidW(null(), sid, n.as_mut_ptr(), &mut nl, d.as_mut_ptr(), &mut dl, &mut kind) };
    match (ok, from_wide(&d)) {
        (0, _) => sid_text(sid),
        (_, d) if d.is_empty() => from_wide(&n),
        (_, d) => format!("{d}\\{}", from_wide(&n)),
    }
}

/// То же для прав, записанных текстом (SDDL).
pub fn others_in(sddl: &str) -> Option<String> {
    Sd::from_text(sddl)?.others()
}

/// Кто, кроме администраторов, может менять папку zapret и то, что запускается из неё с повышенными правами:
/// winws, lua-скрипты (их выполняет winws2 от имени SYSTEM), service.bat, сама программа.
pub fn writable_by(root: &Path, app: Option<&Path>) -> Option<String> {
    let mut paths: Vec<PathBuf> = vec![root.into()];
    paths.extend(["bin", r"bin\winws.exe", r"bin\winws2.exe", "lua", "service.bat"].map(|p| root.join(p)));
    if let Ok(rd) = std::fs::read_dir(root.join("lua")) {
        paths.extend(rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lua"))));
    }
    paths.extend(app.filter(|a| a.parent() == Some(root)).map(PathBuf::from));
    paths.iter().find_map(|p| Sd::of(p)?.others())
}

/// Может ли кто-то без прав администратора подменить саму программу (файл или папку).
pub fn app_writable_by(exe: &Path) -> Option<String> {
    [exe.parent()?, exe].iter().find_map(|p| Sd::of(p)?.others())
}

/// Оставляет запись в папке только администраторам и SYSTEM. Нужны права администратора.
pub fn harden(root: &Path, app: Option<&Path>) -> Result<(), String> {
    let bad = || t("Не удалось изменить права папки", "Could not change the folder permissions").to_string();
    let hard = Sd::from_text(HARD).ok_or_else(bad)?;
    let inherit = Sd::from_text(INHERIT).ok_or_else(bad)?;
    if !hard.apply(root, PROTECTED_DACL_SECURITY_INFORMATION) {
        return Err(bad());
    }
    reset_children(root, &inherit);
    match writable_by(root, app) {
        None => Ok(()),
        Some(who) => Err(t(
            "Права изменены не до конца, запись ещё есть у: ",
            "Permissions were only partly changed; write access remains for: ",
        )
        .to_string()
            + &who),
    }
}

/// Вложенные файлы и папки со своими правами или чужим владельцем — к правам папки.
/// По ссылкам не ходим: через подложенную ссылку можно было бы сменить права чужой папки.
fn reset_children(dir: &Path, inherit: &Sd) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            continue;
        }
        let p = e.path();
        if Sd::of(&p).is_none_or(|s| s.protected() || s.others().is_some()) {
            inherit.apply(&p, UNPROTECTED_DACL_SECURITY_INFORMATION);
        }
        if m.is_dir() {
            reset_children(&p, inherit);
        }
    }
}

/// Временная папка внутри папки zapret, сразу с правами «только администраторы и SYSTEM». Нужны права администратора.
/// Не в %TEMP%: туда может писать любая программа, и она успела бы подменить файлы.
pub fn new_work_dir(parent: &Path) -> Result<PathBuf, String> {
    let sd = Sd::from_text(HARD).ok_or("SDDL")?;
    let attr = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: sd.ptr, bInheritHandle: 0 };
    let dir = parent.join(format!(".zapretgui-tmp-{}", &super::sys::random_name()[..12]));
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::CreateDirectoryW(wide(&dir.to_string_lossy()).as_ptr(), &attr) };
    if ok == 0 { Err(format!("{}: {}", dir.display(), std::io::Error::last_os_error())) } else { Ok(dir) }
}

/// Под кем работает программа: «КОМПЬЮТЕР\имя».
pub fn current_user() -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token = null_mut();
    let mut buf = [0u64; 32]; // TOKEN_USER и SID за ним
    let mut len = 0;
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), size_of_val(&buf) as u32, &mut len);
        CloseHandle(token);
        (ok != 0).then(|| name((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid))
    }
}
