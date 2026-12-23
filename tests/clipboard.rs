//! Буфер обмена проверяется на отдельном рабочем столе Windows со своим буфером: настоящий буфер человека не меняется.
use std::ptr::{null, null_mut};
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::StationsAndDesktops::*;

#[test]
fn copies_russian_text() {
    const ALL: u32 = 0x10000000; // GENERIC_ALL
    unsafe {
        let mine = CreateWindowStationW(null(), 0, ALL, null());
        // без своей станции проверять нельзя: испортился бы настоящий буфер
        assert!(!mine.is_null() && SetProcessWindowStation(mine) != 0, "{}", std::io::Error::last_os_error());
        let desk = CreateDesktopW(zcore::sys::wide("t").as_ptr(), null(), null_mut(), 0, ALL, null());
        assert!(!desk.is_null() && SetThreadDesktop(desk) != 0, "{}", std::io::Error::last_os_error());
        for text in ["Подбор: «general (ALT)»\r\n1. 36/36", ""] {
            assert!(zcore::sys::copy_text(0, text));
            assert!(OpenClipboard(null_mut()) != 0);
            let h = GetClipboardData(13);
            let p = GlobalLock(h) as *const u16;
            let len = (0..).take_while(|i| *p.add(*i) != 0).count();
            assert_eq!(String::from_utf16(std::slice::from_raw_parts(p, len)).unwrap(), text);
            GlobalUnlock(h);
            CloseClipboard();
        }
    }
}
