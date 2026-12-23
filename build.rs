use std::path::Path;

fn main() {
    slint_build::compile("ui/main.slint").expect("ui/main.slint");
    // обход включается только с правами администратора — программа просит их при запуске, как и версия на C#
    let manifest = std::path::absolute("app.manifest").expect("app.manifest");
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=app.ico");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", manifest.display());
    let res = Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("app.res");
    std::fs::write(&res, resources(&std::fs::read("app.ico").expect("app.ico"))).expect("app.res");
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

/// Значок и номер версии в формате .res, который понимает компоновщик. По номеру версии работает «Вернуть прошлую версию».
fn resources(ico: &[u8]) -> Vec<u8> {
    const ICON: u16 = 3;
    const GROUP_ICON: u16 = 14;
    const VERSION: u16 = 16;
    let mut out = Vec::new();
    add(&mut out, 0, 0, &[]); // с пустой записи начинается любой .res
    let n16 = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let n32 = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap()) as usize;
    // в группе вместо места картинки в файле — её номер
    let mut group = ico[..6].to_vec();
    for i in 0..usize::from(n16(4)) {
        let at = 6 + i * 16;
        let id = i as u16 + 1;
        add(&mut out, ICON, id, &ico[n32(at + 12)..][..n32(at + 8)]);
        group.extend(&ico[at..at + 12]);
        group.extend(id.to_le_bytes());
    }
    add(&mut out, GROUP_ICON, 1, &group);
    add(&mut out, VERSION, 1, &version());
    out
}

fn add(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for v in [0xFFFF, kind, 0xFFFF, id] {
        out.extend(v.to_le_bytes());
    }
    out.extend(0u32.to_le_bytes());
    let real = kind != 0;
    out.extend(if real { 0x1030u16 } else { 0 }.to_le_bytes());
    out.extend(if real { 0x0409u16 } else { 0 }.to_le_bytes());
    out.extend([0; 8]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn version() -> Vec<u8> {
    let v = env!("CARGO_PKG_VERSION");
    let mut n = v.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let mut next = || n.next().unwrap_or(0);
    let (high, low) = (next() << 16 | next(), next() << 16);
    let fixed: Vec<u8> = [0xFEEF_04BD, 0x1_0000, high, low, high, low, 0x3F, 0, 0x4_0004, 1, 0, 0, 0].into_iter().flat_map(u32::to_le_bytes).collect();
    let text = [
        ("CompanyName", "ryxIbtw"),
        ("FileDescription", "Zapret GUI"),
        ("FileVersion", v),
        ("InternalName", "ZapretGUI"),
        ("OriginalFilename", "ZapretGUI.exe"),
        ("ProductName", "Zapret GUI"),
        ("ProductVersion", v),
    ];
    let strings = text.map(|(k, s)| block(k, &utf16(s), s.len() as u16 + 1, 1, &[]));
    let table = block("040904B0", &[], 0, 1, &strings);
    let info = block("StringFileInfo", &[], 0, 1, &[table]);
    let translation = block("Translation", &[0x09, 0x04, 0xB0, 0x04], 4, 0, &[]);
    let vars = block("VarFileInfo", &[], 0, 1, &[translation]);
    block("VS_VERSION_INFO", &fixed, fixed.len() as u16, 0, &[info, vars])
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// Часть сведений о версии: длина, длина значения, вид, имя, значение, вложенные части. Всё выровнено на 4 байта.
fn block(name: &str, value: &[u8], value_len: u16, kind: u16, inner: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    b.extend(value_len.to_le_bytes());
    b.extend(kind.to_le_bytes());
    b.extend(utf16(name));
    for part in std::iter::once(value).chain(inner.iter().map(Vec::as_slice)).filter(|p| !p.is_empty()) {
        b.resize(b.len().next_multiple_of(4), 0);
        b.extend(part);
    }
    let len = b.len() as u16;
    b[..2].copy_from_slice(&len.to_le_bytes());
    b
}
