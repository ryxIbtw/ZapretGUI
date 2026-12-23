//! Местное время без часового пояса (как DateTime в версии на C#): миллисекунды от 01.01.1970.
use windows_sys::Win32::Foundation::SYSTEMTIME;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

pub const DAY: i64 = 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dt(pub i64);

impl Dt {
    pub const MIN: Dt = Dt(i64::MIN / 4);

    pub fn now() -> Dt {
        let mut s: SYSTEMTIME = unsafe { std::mem::zeroed() };
        unsafe { GetLocalTime(&mut s) };
        let d = Dt::ymd(s.wYear as i64, s.wMonth as i64, s.wDay as i64);
        Dt(d.0 + (s.wHour as i64 * 3600 + s.wMinute as i64 * 60 + s.wSecond as i64) * 1000 + s.wMilliseconds as i64)
    }

    pub fn ymd(y: i64, m: i64, d: i64) -> Dt {
        // дни от 01.01.1970 по григорианскому календарю
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        Dt((era * 146_097 + doe - 719_468) * DAY)
    }

    /// Год, месяц, день.
    pub fn parts(self) -> (i64, i64, i64) {
        let z = self.0.div_euclid(DAY) + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        (yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
    }

    pub fn date(self) -> Dt {
        Dt(self.0.div_euclid(DAY) * DAY)
    }
    fn secs(self) -> i64 {
        self.0.rem_euclid(DAY) / 1000
    }
    pub fn hour(self) -> usize {
        (self.secs() / 3600) as usize
    }
    pub fn minute(self) -> i64 {
        self.secs() / 60 % 60
    }
    /// 0 — понедельник … 6 — воскресенье.
    pub fn weekday(self) -> usize {
        (self.0.div_euclid(DAY) + 3).rem_euclid(7) as usize
    }
    pub fn add_days(self, n: i64) -> Dt {
        Dt(self.0 + n * DAY)
    }
    pub fn add_secs(self, n: i64) -> Dt {
        Dt(self.0 + n * 1000)
    }
    /// Сколько секунд прошло с `earlier`.
    pub fn since(self, earlier: Dt) -> f64 {
        (self.0 - earlier.0) as f64 / 1000.0
    }

    /// «2026-12-22 23:50:58» — так время записано в статистике.
    pub fn iso(self) -> String {
        let ((y, m, d), s) = (self.parts(), self.secs());
        format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }
    /// «22.12.2026 23:50:58» — так время записано в журнале.
    pub fn ru(self) -> String {
        let ((y, m, d), s) = (self.parts(), self.secs());
        format!("{d:02}.{m:02}.{y:04} {:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }

    /// Разбирает только точный вид «гггг-мм-дд чч:мм:сс» с существующей датой.
    pub fn parse_iso(s: &str) -> Option<Dt> {
        let b = s.as_bytes();
        if b.len() != 19 || b[4] != b'-' || b[7] != b'-' || b[10] != b' ' || b[13] != b':' || b[16] != b':' {
            return None;
        }
        let num = |a: usize, z: usize| -> Option<i64> {
            b[a..z].iter().try_fold(0, |n, c| c.is_ascii_digit().then(|| n * 10 + i64::from(c - b'0')))
        };
        let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
        let (h, mi, sec) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
        let day = Dt::ymd(y, m, d);
        if !(1..=12).contains(&m) || day.parts() != (y, m, d) || h > 23 || mi > 59 || sec > 59 {
            return None;
        }
        Some(day.add_secs(h * 3600 + mi * 60 + sec))
    }
}

/// Часовой пояс компьютера: «+03:00».
pub fn zone() -> String {
    use windows_sys::Win32::System::SystemInformation::GetSystemTime;
    let mut s: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetSystemTime(&mut s) };
    let utc = Dt::ymd(s.wYear as i64, s.wMonth as i64, s.wDay as i64).0 + (s.wHour as i64 * 60 + s.wMinute as i64) * 60_000 + s.wSecond as i64 * 1000;
    let min = ((Dt::now().0 - utc) as f64 / 60_000.0).round() as i64;
    format!("{}{:02}:{:02}", if min < 0 { '-' } else { '+' }, min.abs() / 60, min.abs() % 60)
}
