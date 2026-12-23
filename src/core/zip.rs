//! Архивы .zip: распаковать релиз zapret, прочитать и записать файл с настройками.
use super::dt::Dt;
use super::lang::t;
use super::sys::oem;
use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;

/// Файл внутри архива; папки не хранятся.
pub struct Entry {
    /// Через «/», как записано в архиве.
    pub name: String,
    pub size: usize,
    packed: usize,
    method: u16,
    crc: u32,
    offset: usize,
}

pub struct Archive<'a> {
    bytes: &'a [u8],
    pub files: Vec<Entry>,
}

const END: u32 = 0x0605_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const LOCAL: u32 = 0x0403_4b50;

fn n16(b: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?).into())
}
fn n32(b: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
}

fn broken() -> String {
    t("Архив повреждён", "The archive is damaged").into()
}

impl<'a> Archive<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Archive<'a>, String> {
        Ok(Archive { bytes, files: list(bytes).ok_or_else(broken)? })
    }

    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.files.iter().find(|f| f.name == name)
    }

    /// Содержимое файла; контрольная сумма сверяется.
    pub fn read(&self, f: &Entry) -> Result<Vec<u8>, String> {
        let packed = || {
            let head = self.bytes.get(f.offset..)?;
            if n32(head, 0)? != LOCAL as usize {
                return None;
            }
            head.get(30 + n16(head, 26)? + n16(head, 28)?..)?.get(..f.packed)
        };
        let packed = packed().ok_or_else(broken)?;
        let data = match f.method {
            0 => packed.to_vec(),
            8 => decompress_to_vec_with_limit(packed, f.size).map_err(|_| broken())?,
            _ => return Err(broken()),
        };
        if data.len() == f.size && crc32fast::hash(&data) == f.crc { Ok(data) } else { Err(broken()) }
    }
}

fn list(b: &[u8]) -> Option<Vec<Entry>> {
    // запись о конце архива — в последних 64 КБ: после неё бывает только комментарий
    let last = b.len().checked_sub(22)?;
    let end = (last.saturating_sub(65535)..=last).rev().find(|i| n32(b, *i) == Some(END as usize))?;
    let (count, mut at) = (n16(b, end + 10)?, n32(b, end + 16)?);
    let mut files = Vec::new();
    for _ in 0..count {
        let h = b.get(at..)?;
        if n32(h, 0)? != CENTRAL as usize {
            return None;
        }
        let (name, extra, comment) = (n16(h, 28)?, n16(h, 30)?, n16(h, 32)?);
        let raw = h.get(46..46 + name)?;
        // без отметки UTF-8 имя записано в кодировке консоли
        let name_text = std::str::from_utf8(raw).map_or_else(|_| oem(raw), str::to_string).replace('\\', "/");
        if !name_text.ends_with('/') {
            files.push(Entry {
                name: name_text, size: n32(h, 24)?, packed: n32(h, 20)?, method: n16(h, 10)? as u16, crc: n32(h, 16)? as u32, offset: n32(h, 42)?,
            });
        }
        at += 46 + name + extra + comment;
    }
    Some(files)
}

/// Собирает архив из файлов: имя через «/» и содержимое.
pub fn pack(files: &[(String, Vec<u8>)], now: Dt) -> Vec<u8> {
    let iso = now.iso();
    let n = |r: std::ops::Range<usize>| iso.get(r).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
    let date = n(0..4).saturating_sub(1980) << 9 | n(5..7) << 5 | n(8..10);
    let time = n(11..13) << 11 | n(14..16) << 5 | (n(17..19) / 2);
    let (mut out, mut central) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let packed = compress_to_vec(data, 6);
        let mut head = Vec::new(); // общая часть обеих записей о файле
        for v in [20, 0x0800, 8, time, date] {
            head.extend((v as u16).to_le_bytes());
        }
        for v in [crc32fast::hash(data), packed.len() as u32, data.len() as u32] {
            head.extend(v.to_le_bytes());
        }
        head.extend((name.len() as u16).to_le_bytes());
        head.extend([0, 0]);
        let offset = out.len() as u32;
        out.extend(LOCAL.to_le_bytes());
        out.extend(&head);
        out.extend(name.as_bytes());
        out.extend(packed);
        central.extend(CENTRAL.to_le_bytes());
        central.extend(20u16.to_le_bytes());
        central.extend(&head);
        central.extend([0; 10]);
        central.extend(offset.to_le_bytes());
        central.extend(name.as_bytes());
    }
    let (start, size, count) = (out.len() as u32, central.len() as u32, files.len() as u16);
    out.extend(central);
    out.extend(END.to_le_bytes());
    out.extend([0; 4]);
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    out
}
