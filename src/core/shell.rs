//! Окна и ярлыки проводника Windows: выбор папки, ярлык, Корзина, версия файла, значок окна.
use super::sys::{from_wide, wide};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::S_OK;
use windows_sys::Win32::System::Com::*;
use windows_sys::core::{GUID, HRESULT, PCWSTR};

/// Объект COM: вызывается по номеру метода в его таблице.
struct Com(*mut c_void);

impl Com {
    fn new(class: &GUID, iface: &GUID) -> Option<Com> {
        let mut p = null_mut();
        let r = unsafe { CoCreateInstance(class, null_mut(), CLSCTX_INPROC_SERVER, iface, &mut p) };
        (r == S_OK && !p.is_null()).then_some(Com(p))
    }

    /// Адрес метода с этим номером. Номера — из заголовков Windows (shobjidl_core.h, objidl.h).
    unsafe fn method(&self, n: usize) -> *const c_void {
        unsafe { *(*self.0.cast::<*const *const c_void>()).add(n) }
    }

    /// Метод с одним аргументом размером с указатель или меньше.
    fn call<A>(&self, n: usize, a: A) -> bool {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, A) -> HRESULT = std::mem::transmute(self.method(n));
            f(self.0, a) == S_OK
        }
    }

    fn call2<A, B>(&self, n: usize, a: A, b: B) -> bool {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, A, B) -> HRESULT = std::mem::transmute(self.method(n));
            f(self.0, a, b) == S_OK
        }
    }
}

impl Com {
    fn call4<A, B, C, D>(&self, n: usize, a: A, b: B, c: C, d: D) -> bool {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, A, B, C, D) -> HRESULT = std::mem::transmute(self.method(n));
            f(self.0, a, b, c, d) == S_OK
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(self.method(2));
            f(self.0);
        }
    }
}

/// Работа с COM в отдельном потоке: у главного он может быть настроен иначе.
fn in_com<T: Send + 'static>(f: impl FnOnce() -> Option<T> + Send + 'static) -> Option<T> {
    let run = move || unsafe {
        let ok = CoInitializeEx(null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32) >= 0;
        let r = f();
        if ok {
            CoUninitialize();
        }
        r
    };
    std::thread::spawn(run).join().ok()?
}

const FILE_OPEN: GUID = GUID::from_u128(0xdc1c5a9c_e88a_4dde_a5a1_60f82a20aef7);
const IFILE_OPEN: GUID = GUID::from_u128(0xd57c7288_d4ad_4768_be02_9d969532d960);
const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
const ISHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const IPERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

/// Окно выбора папки; None — отменили.
pub fn pick_folder(owner: isize, title: &str) -> Option<PathBuf> {
    const PICK_FOLDERS: u32 = 0x20;
    const FILE_SYSTEM: u32 = 0x40;
    let title = wide(title);
    in_com(move || {
        let d = Com::new(&FILE_OPEN, &IFILE_OPEN)?;
        d.call(9, PICK_FOLDERS | FILE_SYSTEM); // SetOptions
        d.call(17, title.as_ptr()); // SetTitle
        if !d.call(3, owner as *mut c_void) {
            return None; // Show
        }
        let mut item: *mut c_void = null_mut();
        if !d.call(20, &raw mut item) || item.is_null() {
            return None; // GetResult
        }
        let (item, mut text) = (Com(item), null_mut::<u16>());
        const PATH: u32 = 0x8005_8000; // SIGDN_FILESYSPATH
        if !item.call2(5, PATH, &raw mut text) || text.is_null() {
            return None; // GetDisplayName
        }
        unsafe {
            let len = (0..).take_while(|i| *text.add(*i) != 0).count();
            let path = String::from_utf16_lossy(std::slice::from_raw_parts(text, len));
            CoTaskMemFree(text.cast());
            Some(path.into())
        }
    })
}

/// Записывает ярлык на программу.
pub fn shortcut(lnk: &Path, exe: &Path) -> bool {
    let w = |p: &Path| wide(&p.to_string_lossy());
    let (lnk, dir, exe) = (w(lnk), w(exe.parent().unwrap_or(exe)), w(exe));
    in_com(move || {
        let l = Com::new(&SHELL_LINK, &ISHELL_LINK)?;
        let ok = l.call(20, exe.as_ptr()) // SetPath
            && l.call(9, dir.as_ptr()) // SetWorkingDirectory
            && l.call(7, wide("Zapret GUI").as_ptr()) // SetDescription
            && l.call2(17, exe.as_ptr(), 0i32); // SetIconLocation
        let (mut file, id): (*mut c_void, GUID) = (null_mut(), IPERSIST_FILE);
        if !ok || !l.call2(0, &raw const id, &raw mut file) || file.is_null() {
            return None;
        }
        Com(file).call2(6, lnk.as_ptr(), 1i32).then_some(()) // Save
    })
    .is_some()
}

/// Куда ведёт ярлык.
pub fn shortcut_target(lnk: &Path) -> Option<PathBuf> {
    let lnk = wide(&lnk.to_string_lossy());
    in_com(move || {
        let l = Com::new(&SHELL_LINK, &ISHELL_LINK)?;
        let (mut file, id): (*mut c_void, GUID) = (null_mut(), IPERSIST_FILE);
        if !l.call2(0, &raw const id, &raw mut file) || file.is_null() {
            return None;
        }
        if !Com(file).call2(5, lnk.as_ptr(), 0u32) {
            return None; // Load
        }
        let mut path = [0u16; 1024];
        let found: *mut c_void = null_mut();
        l.call4(3, path.as_mut_ptr(), path.len() as i32, found, 0u32).then(|| from_wide(&path).into()) // GetPath
    })
}

const SHORTCUT: &str = "Zapret GUI.lnk";

/// Рабочий стол и меню «Пуск».
fn shortcut_places() -> [Option<PathBuf>; 2] {
    use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs};
    [FOLDERID_Desktop, FOLDERID_Programs].map(|id| known_folder(&id).map(|d| d.join(SHORTCUT)))
}

/// Ярлыки на рабочем столе и в меню «Пуск».
pub fn shortcuts(exe: &Path) -> Result<(), String> {
    for lnk in shortcut_places() {
        let lnk = lnk.ok_or("SHGetKnownFolderPath")?;
        if !shortcut(&lnk, exe) {
            return Err(lnk.display().to_string());
        }
    }
    Ok(())
}

/// Убирает то, что создал `shortcuts`. Ответ — что убрать не удалось.
pub fn remove_shortcuts(exe: &Path) -> Vec<String> {
    shortcut_places().into_iter().flatten().filter_map(|lnk| remove_shortcut(&lnk, exe).err()).collect()
}

/// Удаляет ярлык, только если он ведёт на эту программу: другой с тем же названием — чужой. true — удалён.
pub fn remove_shortcut(lnk: &Path, exe: &Path) -> Result<bool, String> {
    let real = |p: &Path| p.canonicalize().ok();
    if !lnk.is_file() || !shortcut_target(lnk).is_some_and(|to| real(&to).is_some_and(|to| Some(to) == real(exe))) {
        return Ok(false);
    }
    std::fs::remove_file(lnk).map(|()| true).map_err(|e| format!("{}: {e}", lnk.display()))
}
fn known_folder(id: &GUID) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;
    unsafe {
        let mut p: *mut u16 = null_mut();
        let r = SHGetKnownFolderPath(id, 0, null_mut(), &mut p);
        let path = (r == S_OK).then(|| {
            let len = (0..).take_while(|i| *p.add(*i) != 0).count();
            PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)))
        });
        CoTaskMemFree(p.cast());
        path
    }
}

/// Перемещает папку в Корзину.
pub fn recycle(path: &Path) -> bool {
    use windows_sys::Win32::UI::Shell::*;
    let mut from = wide(&path.to_string_lossy());
    from.push(0); // список путей кончается двумя нулями
    unsafe {
        let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
        op.wFunc = FO_DELETE;
        op.pFrom = from.as_ptr();
        // если в Корзину не помещается, Windows спросит, а не удалит молча
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_WANTNUKEWARNING) as _;
        SHFileOperationW(&mut op) == 0 && !path.exists()
    }
}

/// Версия программы из её файла: «3.2.5».
pub fn file_version(path: &Path) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::*;
    let p = wide(&path.to_string_lossy());
    unsafe {
        let mut buf = vec![0u8; GetFileVersionInfoSizeW(p.as_ptr(), null_mut()) as usize];
        if buf.is_empty() || GetFileVersionInfoW(p.as_ptr(), 0, buf.len() as u32, buf.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let (mut info, mut len) = (null_mut(), 0);
        let root = wide("\\");
        if VerQueryValueW(buf.as_ptr().cast(), root.as_ptr(), &mut info, &mut len) == 0 || (len as usize) < size_of::<VS_FIXEDFILEINFO>() {
            return None;
        }
        let v = std::ptr::read_unaligned(info.cast::<VS_FIXEDFILEINFO>());
        Some(format!("{}.{}.{}", v.dwFileVersionMS >> 16, v.dwFileVersionMS & 0xFFFF, v.dwFileVersionLS >> 16))
    }
}

/// Ставит окну значок программы.
pub fn window_icon(hwnd: isize) {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        for (kind, w, h) in [(ICON_SMALL, SM_CXSMICON, SM_CYSMICON), (ICON_BIG, SM_CXICON, SM_CYICON)] {
            let id = 1 as PCWSTR; // номер значка в build.rs
            let icon = LoadImageW(GetModuleHandleW(null()), id, IMAGE_ICON, GetSystemMetrics(w), GetSystemMetrics(h), LR_SHARED);
            if !icon.is_null() {
                SendMessageW(hwnd as _, WM_SETICON, kind as usize, icon as isize);
            }
        }
    }
}

/// Один и тот же путь, как бы он ни был записан.
pub fn same_path(a: &Path, b: &Path) -> bool {
    let full = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.into()).to_string_lossy().trim_end_matches('\\').to_lowercase();
    full(a) == full(b)
}
