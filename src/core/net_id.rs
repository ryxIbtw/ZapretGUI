//! В какой сети компьютер сейчас: по имени Wi-Fi, а если его нет — по роутеру. Нужно для профилей по сетям.
//! Ключи те же, что у версии на C#, поэтому прежние привязки продолжают работать.
use super::{diag, sys};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU64, Ordering};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::NetworkManagement::IpHelper::{MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW, NotifyUnicastIpAddressChange, SendARP};
use windows_sys::Win32::Networking::WinSock::AF_UNSPEC;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;

/// Когда поменялись адреса компьютера; 0 — перемен не было.
static CHANGED: AtomicU64 = AtomicU64::new(0);
/// Смена сети — это несколько событий подряд: ждём, пока всё уляжется.
const QUIET_MS: u64 = 6000;

unsafe extern "system" fn changed(_: *const core::ffi::c_void, _: *const MIB_UNICASTIPADDRESS_ROW, _: MIB_NOTIFICATION_TYPE) {
    look_again();
}

/// Windows будет сообщать о смене сети; отдельный поток для этого не нужен.
pub fn watch() {
    let mut h: HANDLE = std::ptr::null_mut();
    unsafe { NotifyUnicastIpAddressChange(AF_UNSPEC, Some(changed), std::ptr::null(), false, &mut h) };
}

/// Проверить сеть ещё раз чуть позже.
pub fn look_again() {
    CHANGED.store(unsafe { GetTickCount64() }.max(1), Ordering::Relaxed);
}

/// Сеть менялась, и перемены закончились. Отвечает «да» один раз на каждую смену.
pub fn settled() -> bool {
    let at = CHANGED.load(Ordering::Relaxed);
    at != 0
        && unsafe { GetTickCount64() }.saturating_sub(at) >= QUIET_MS
        && CHANGED.compare_exchange(at, 0, Ordering::Relaxed, Ordering::Relaxed).is_ok()
}

/// Ключ сети и её название для человека; None — сети нет.
pub fn detect() -> Option<(String, String)> {
    if let Some(name) = sys::run_output("netsh.exe", "wlan show interfaces").as_deref().and_then(ssid) {
        return Some((format!("wifi:{}", name.replace(['|', ';'], " ")), format!("Wi-Fi «{name}»")));
    }
    let (name, ip) = diag::gateway()?;
    let id = router_mac(ip).unwrap_or_else(|| ip.to_string());
    Some((format!("gw:{id}"), format!("{name} ({ip})")))
}

/// Имя сети из ответа netsh; строка «BSSID» — это другое.
pub fn ssid(netsh: &str) -> Option<&str> {
    netsh.lines().find_map(|l| {
        let (name, value) = l.split_once(':')?;
        (name.trim() == "SSID").then(|| value.trim()).filter(|v| !v.is_empty())
    })
}

fn router_mac(ip: Ipv4Addr) -> Option<String> {
    let (mut mac, mut len) = ([0u8; 8], 6u32);
    let r = unsafe { SendARP(u32::from_ne_bytes(ip.octets()), 0, mac.as_mut_ptr().cast(), &mut len) };
    (r == 0 && len <= 8).then(|| mac[..len as usize].iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join("-"))
}
