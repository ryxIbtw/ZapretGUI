//! Значок в трее на чистом Windows API: пока окно закрыто, библиотека окон не загружена и память не занята.
use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::w;
use zcore::control::{Notice, TrayState};
use zcore::theme::Rgb;

pub const CMD_OPEN: usize = 1;
pub const CMD_EXIT: usize = 2;
/// Щелчок по значку.
pub const CMD_PANEL: usize = 6;
/// Команды другой копии программы: подбор по расписанию и --on, --off, --toggle (1–3).
pub const CMD_PICK: usize = 9;
pub const CMD_LINE: usize = 10;
pub const CMD_LINE_END: usize = 14;
/// Открыть окно и сразу подбор или страницу: CMD_GO + её номер.
pub const CMD_FIND: usize = 20;
pub const CMD_GO: usize = 21;
pub const CMD_GO_END: usize = 30;
const WM_TRAY: u32 = WM_APP + 1;
const WM_WAKE: u32 = WM_APP + 2;
/// Щелчок по уведомлению (NIN_BALLOONUSERCLICK).
const BALLOON_CLICK: u32 = WM_USER + 5;

/// Строка меню; без названия — черта.
#[derive(Default)]
pub struct Item {
    pub id: usize,
    pub text: String,
    pub off: bool,
    pub checked: bool,
    pub sub: Vec<Item>,
}

/// Кому отдавать события значка.
#[derive(Clone, Copy)]
pub struct Handler {
    /// Раз в две секунды.
    pub tick: fn(),
    /// Фоновая работа прислала ответ.
    pub wake: fn(),
    pub menu: fn() -> Vec<Item>,
    /// Windows завершает работу: успеть всё сохранить.
    pub ending: fn(),
    /// Команда меню, кроме «Открыть» и «Выход».
    pub command: fn(usize),
}

thread_local! {
    static COMMAND: Cell<usize> = const { Cell::new(0) };
    static ON_COMMAND: Cell<fn(usize)> = const { Cell::new(|_| {}) };
    static TASKBAR: Cell<u32> = const { Cell::new(0) };
    static SHOW_ME: Cell<u32> = const { Cell::new(0) };
    static PICK_NOW: Cell<u32> = const { Cell::new(0) };
    static LINE: Cell<u32> = const { Cell::new(0) };
    static ICONS: Cell<[HICON; 4]> = const { Cell::new([null_mut(); 4]) };
    static SHOWN: RefCell<(TrayState, String)> = const { RefCell::new((TrayState::Off, String::new())) };
    static HANDLER: Cell<Option<Handler>> = const { Cell::new(None) };
}

pub struct Tray {
    hwnd: HWND,
}

impl Tray {
    pub fn new(accent: Rgb) -> Tray {
        unsafe {
            let inst = GetModuleHandleW(null());
            let class = w!("ZapretGUI_Rust_Tray");
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst, lpszClassName: class, ..std::mem::zeroed() };
            RegisterClassW(&wc);
            // обычное скрытое окно, а не message-only: иначе не придёт сообщение о перезапуске панели задач
            let hwnd = CreateWindowExW(0, class, w!(""), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), inst, null());
            TASKBAR.set(RegisterWindowMessageW(w!("TaskbarCreated")));
            SHOW_ME.set(RegisterWindowMessageW(SHOW_ME_NAME));
            PICK_NOW.set(RegisterWindowMessageW(PICK_NOW_NAME));
            LINE.set(RegisterWindowMessageW(LINE_NAME));
            ICONS.set(make_icons(accent));
            notify(hwnd, NIM_ADD, None);
            Tray { hwnd }
        }
    }

    /// С этого места значок присылает события; часы идут раз в две секунды.
    pub fn listen(&self, h: Handler) {
        HANDLER.set(Some(h));
        unsafe { SetTimer(self.hwnd, 1, 2000, None) };
    }

    /// Чем разбудить программу из фонового потока.
    pub fn waker(&self) -> Waker {
        Waker(self.hwnd as isize)
    }

    /// Ждёт команду значка, пока окно закрыто.
    pub fn wait(&self) -> usize {
        loop {
            let cmd = COMMAND.take();
            if cmd != 0 {
                return cmd;
            }
            unsafe {
                let mut m: MSG = std::mem::zeroed();
                if GetMessageW(&mut m, null_mut(), 0, 0) <= 0 {
                    return CMD_EXIT;
                }
                DispatchMessageW(&m);
            }
        }
    }

    /// Куда отдавать команды, пока открыто окно.
    pub fn on_command(&self, f: fn(usize)) {
        ON_COMMAND.set(f);
    }

    /// Поднимает открытое окно программы поверх остальных.
    pub fn bring_window_to_front() {
        each_window(|h| unsafe {
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
            SetForegroundWindow(h);
        });
    }

    /// Просит Windows перерисовать открытое окно целиком.
    pub fn repaint_window() {
        each_window(|h| unsafe {
            InvalidateRect(h, null(), 0);
        });
    }
}

fn each_window(mut f: fn(HWND)) {
    unsafe extern "system" fn each(h: HWND, f: LPARAM) -> i32 {
        unsafe {
            // у библиотеки окон есть своё служебное окно без заголовка — его пропускаем
            if IsWindowVisible(h) != 0 && GetWindowTextLengthW(h) != 0 {
                (*(f as *const fn(HWND)))(h);
            }
        }
        1
    }
    unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(each), &raw mut f as LPARAM) };
}

/// Открытое окно программы; 0 — его нет.
pub fn window_handle() -> isize {
    thread_local!(static FOUND: Cell<isize> = const { Cell::new(0) });
    FOUND.set(0);
    each_window(|h| FOUND.set(h as isize));
    FOUND.get()
}

impl Drop for Tray {
    fn drop(&mut self) {
        notify(self.hwnd, NIM_DELETE, None);
        unsafe {
            DestroyWindow(self.hwnd);
            for i in ICONS.get() {
                DestroyIcon(i);
            }
        }
    }
}

/// Окно значка: принимает сигнал «есть ответ» из любого потока.
#[derive(Clone, Copy)]
pub struct Waker(isize);

impl Waker {
    pub fn wake(self) {
        unsafe { PostMessageW(self.0 as HWND, WM_WAKE, 0, 0) };
    }

    /// Меняет значок и подсказку, если они стали другими.
    pub fn show(self, state: TrayState, tip: String) {
        let new = (state, tip);
        if SHOWN.with_borrow(|s| *s != new) {
            SHOWN.set(new);
            notify(self.0 as HWND, NIM_MODIFY, None);
        }
    }

    /// Значок цвета акцента.
    pub fn recolor(self, accent: Rgb) {
        let old = ICONS.replace(make_icons(accent));
        notify(self.0 as HWND, NIM_MODIFY, None);
        old.into_iter().for_each(|i| unsafe {
            DestroyIcon(i);
        });
    }

    /// Занимает сочетание клавиш вместо прежнего; false — оно уже занято другой программой.
    pub fn hotkey(self, keys: Option<(u32, u32)>) -> bool {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey};
        unsafe {
            UnregisterHotKey(self.0 as HWND, 1);
            keys.is_none_or(|(mods, key)| RegisterHotKey(self.0 as HWND, 1, mods | MOD_NOREPEAT, key) != 0)
        }
    }

    /// Показывает окно, как «Открыть» в меню.
    pub fn open(self) {
        unsafe { PostMessageW(self.0 as HWND, WM_COMMAND, CMD_OPEN, 0) };
    }

    /// Закрывает программу, как «Выход» в меню.
    pub fn exit(self) {
        unsafe { PostMessageW(self.0 as HWND, WM_COMMAND, CMD_EXIT, 0) };
    }

    pub fn balloon(self, kind: Notice, title: &str, text: &str) {
        notify(self.0 as HWND, NIM_MODIFY, Some((kind, title, text)));
    }
}

/// Просит уже запущенную программу показать окно (это понимает и версия на C#).
pub fn show_other_instance() {
    unsafe { PostMessageW(HWND_BROADCAST, RegisterWindowMessageW(SHOW_ME_NAME), 0, 0) };
}

/// Отдаёт команду уже запущенной программе: CMD_PICK или CMD_LINE + номер.
pub fn tell_other_instance(cmd: usize) {
    let (name, arg) = if cmd == CMD_PICK { (PICK_NOW_NAME, 0) } else { (LINE_NAME, cmd - CMD_LINE) };
    unsafe { PostMessageW(HWND_BROADCAST, RegisterWindowMessageW(name), arg, 0) };
}

const PICK_NOW_NAME: windows_sys::core::PCWSTR = w!("ZapretGUI_PickNow");
const LINE_NAME: windows_sys::core::PCWSTR = w!("ZapretGUI_Command");

const SHOW_ME_NAME: windows_sys::core::PCWSTR = w!("ZapretGUI_ShowMe");

/// Копирует строку в поле Windows: лишнее отрезается, в конце всегда ноль.
fn put(to: &mut [u16], s: &str) {
    let n = to.len() - 1;
    for (to, c) in to[..n].iter_mut().zip(s.encode_utf16()) {
        *to = c;
    }
}

fn notify(hwnd: HWND, action: u32, balloon: Option<(Notice, &str, &str)>) {
    let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = hwnd;
    d.uID = 1;
    d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    d.uCallbackMessage = WM_TRAY;
    SHOWN.with_borrow(|(state, tip)| {
        d.hIcon = ICONS.get()[match state {
            TrayState::Off => 0,
            TrayState::On => 1,
            TrayState::Busy => 2,
            TrayState::Bad => 3,
        }];
        put(&mut d.szTip, tip);
    });
    if let Some((kind, title, text)) = balloon {
        d.uFlags |= NIF_INFO;
        d.dwInfoFlags = match kind {
            Notice::Info => NIIF_INFO,
            Notice::Warning => NIIF_WARNING,
            Notice::Error => NIIF_ERROR,
        };
        put(&mut d.szInfoTitle, title);
        put(&mut d.szInfo, text);
    }
    unsafe { Shell_NotifyIconW(action, &d) };
}

unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let run = |cmd: usize| {
        if matches!(cmd, CMD_OPEN | CMD_EXIT | CMD_PANEL) {
            COMMAND.set(cmd);
            ON_COMMAND.get()(cmd);
        } else if let Some(h) = HANDLER.get() {
            (h.command)(cmd);
        }
    };
    unsafe {
        match msg {
            WM_TRAY if lp as u32 == WM_LBUTTONUP => run(CMD_PANEL),
            WM_TRAY if lp as u32 == BALLOON_CLICK => run(CMD_OPEN),
            WM_TRAY if lp as u32 == WM_RBUTTONUP => {
                let menu = build_menu(&HANDLER.get().map(|h| (h.menu)()).unwrap_or_default());
                let mut p = POINT { x: 0, y: 0 };
                GetCursorPos(&mut p);
                SetForegroundWindow(h); // иначе меню не закроется щелчком мимо него
                let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, h, null());
                DestroyMenu(menu);
                if cmd > 0 {
                    run(cmd as usize);
                }
            }
            WM_TIMER => {
                if let Some(h) = HANDLER.get() {
                    (h.tick)();
                }
            }
            WM_WAKE => {
                if let Some(h) = HANDLER.get() {
                    (h.wake)();
                }
            }
            WM_COMMAND => run(wp),
            WM_ENDSESSION if wp != 0 => {
                if let Some(h) = HANDLER.get() {
                    (h.ending)();
                }
                run(CMD_EXIT);
            }
            WM_HOTKEY => run(CMD_LINE + 3),
            _ if msg == PICK_NOW.get() && msg != 0 => run(CMD_PICK),
            _ if msg == LINE.get() && msg != 0 && (1..=3).contains(&wp) => run(CMD_LINE + wp),
            _ if msg == SHOW_ME.get() && msg != 0 => run(CMD_OPEN),
            _ if msg == TASKBAR.get() && msg != 0 => notify(h, NIM_ADD, None),
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
    }
    0
}

/// Меню вместе с вложенными; Windows освобождает их все сразу.
fn build_menu(items: &[Item]) -> HMENU {
    unsafe {
        let menu = CreatePopupMenu();
        for i in items {
            if i.text.is_empty() {
                AppendMenuW(menu, MF_SEPARATOR, 0, null());
                continue;
            }
            let mut flags = MF_STRING;
            if i.off {
                flags |= MF_GRAYED;
            }
            if i.checked {
                flags |= MF_CHECKED;
            }
            let text = zcore::sys::wide(&i.text.replace('&', "&&"));
            if i.sub.is_empty() {
                AppendMenuW(menu, flags, i.id, text.as_ptr());
            } else {
                AppendMenuW(menu, flags | MF_POPUP, build_menu(&i.sub) as usize, text.as_ptr());
            }
        }
        menu
    }
}

/// Есть команда, которая ждёт закрытия окна.
pub fn has_command() -> bool {
    COMMAND.get() != 0
}

/// Забыть команду, которую уже обработало открытое окно.
pub fn forget_command() {
    COMMAND.set(0);
}

fn make_icons(accent: Rgb) -> [HICON; 4] {
    let size = unsafe { GetSystemMetrics(SM_CXSMICON) };
    [TrayState::Off, TrayState::On, TrayState::Busy, TrayState::Bad].map(|s| make_icon(size, accent, s))
}

/// Скруглённый квадрат цвета акцента с белым символом питания; выключено — серый, работа и сбой — точка в углу.
fn make_icon(size: i32, accent: Rgb, state: TrayState) -> HICON {
    let n = size.max(16) as usize;
    let (top, dark) = if state == TrayState::Off { (Rgb(0x6B6E76), Rgb(0x45474E)) } else { (accent, accent.mix(Rgb(0), 0.28)) };
    let dot = match state {
        TrayState::Busy => Some(Rgb(0xFBBF24)),
        TrayState::Bad => Some(Rgb(0xEF4444)),
        _ => None,
    };
    let mut px = vec![0u32; n * n];
    for (i, p) in px.iter_mut().enumerate() {
        let (mut body, mut mark) = (0, 0);
        for s in 0..16 {
            let u = ((i % n) as f32 + (s % 4) as f32 / 4.0 + 0.125) / n as f32 - 0.5;
            let v = ((i / n) as f32 + (s / 4) as f32 / 4.0 + 0.125) / n as f32 - 0.5;
            let q = |a: f32| (a.abs() - 0.33).max(0.0);
            if q(u).hypot(q(v)) > 0.14 {
                continue;
            }
            body += 1;
            let (r, y) = (u.hypot(v - 0.035), v - 0.035);
            let ring = (r - 0.22).abs() < 0.055 && !(y < 0.0 && u.abs() < -y * 0.7);
            let stem = u.abs() < 0.055 && (-0.28..0.0).contains(&v);
            mark += i32::from(ring || stem);
        }
        if body > 0 {
            let back = top.mix(dark, (i / n) as f32 / n as f32);
            *p = premultiplied(back.mix(Rgb(0xFFFFFF), mark as f32 / body as f32), body as u32 * 255 / 16);
        }
        let (u, v) = ((i % n) as f32 + 0.5 - n as f32 * 0.76, (i / n) as f32 + 0.5 - n as f32 * 0.76);
        if let Some(c) = dot && u.hypot(v) <= n as f32 * 0.24 {
            *p = premultiplied(c, 255);
        }
    }
    unsafe {
        let color = CreateBitmap(n as i32, n as i32, 1, 32, px.as_ptr().cast());
        let mask = CreateBitmap(n as i32, n as i32, 1, 1, null());
        let icon = CreateIconIndirect(&ICONINFO { fIcon: 1, xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color });
        DeleteObject(color);
        DeleteObject(mask);
        icon
    }
}

fn premultiplied(c: Rgb, a: u32) -> u32 {
    let ch = |s: u32| ((c.0 >> s & 255) * a / 255) << s;
    a << 24 | ch(16) | ch(8) | ch(0)
}
