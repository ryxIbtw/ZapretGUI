//! Цвета тем, акцента и своей схемы. Мелкий текст заметно контрастнее, чем был в 3.2.5.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u32);

impl Rgb {
    fn ch(self) -> [u8; 3] {
        [(self.0 >> 16) as u8, (self.0 >> 8) as u8, self.0 as u8]
    }

    pub fn hex(self) -> String {
        format!("{:06X}", self.0)
    }

    /// «#34D399» или «34D399».
    pub fn from_hex(s: &str) -> Option<Rgb> {
        let s = s.trim().trim_start_matches('#');
        (s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit())).then(|| Rgb(u32::from_str_radix(s, 16).unwrap_or(0)))
    }

    pub fn mix(self, to: Rgb, t: f32) -> Rgb {
        let (a, b, t) = (self.ch(), to.ch(), t.clamp(0.0, 1.0));
        let m = |i: usize| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t) as u32;
        Rgb(m(0) << 16 | m(1) << 8 | m(2))
    }

    /// Контраст двух цветов по WCAG: от 1 (не различить) до 21 (чёрный на белом).
    pub fn contrast(self, other: Rgb) -> f64 {
        let luma = |c: Rgb| {
            let [r, g, b] = c.ch().map(|v| {
                let x = f64::from(v) / 255.0;
                if x <= 0.03928 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b
        };
        let (x, y) = (luma(self), luma(other));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }
}

pub const SCALES: [u32; 6] = [75, 90, 100, 110, 125, 150];

pub const WHITE: Rgb = Rgb(0xFFFFFF);
pub const BLACK: Rgb = Rgb(0x000000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
    Amoled,
    Warm,
    Contrast,
}

impl Mode {
    pub const ALL: [Mode; 5] = [Mode::Dark, Mode::Light, Mode::Amoled, Mode::Warm, Mode::Contrast];

    /// Имя из настроек; «system» и незнакомое — как в Windows.
    pub fn from_pref(name: &str, system_light: bool) -> Mode {
        match name {
            "dark" => Mode::Dark,
            "light" => Mode::Light,
            "amoled" => Mode::Amoled,
            "warm" => Mode::Warm,
            "contrast" => Mode::Contrast,
            _ if system_light => Mode::Light,
            _ => Mode::Dark,
        }
    }

    pub fn is_light(self) -> bool {
        matches!(self, Mode::Light | Mode::Warm)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accent {
    /// Зелёный в тёмной теме, синий в светлой.
    Auto,
    Green,
    Blue,
    Purple,
    Orange,
    Pink,
    /// Свой цвет или цвет Windows: яркость подгоняется под тему.
    Free(Rgb),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    pub bg: Rgb,
    pub surface: Rgb,
    pub surface_hover: Rgb,
    pub line: Rgb,
    pub knob: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub dim: Rgb,
    pub accent: Rgb,
    pub accent_deep: Rgb,
    pub on_accent: Rgb,
    pub good: Rgb,
    pub warn: Rgb,
    pub danger: Rgb,
    pub knob_off: Rgb,
    pub knob_on: Rgb,
}

pub fn colors(mode: Mode, accent: Accent) -> Colors {
    let mut c = base(mode);
    if mode != Mode::Contrast {
        apply_accent(&mut c, accent, mode.is_light());
        c.on_accent = if mode.is_light() { WHITE } else { c.bg };
    }
    // кружок включённого переключателя: белый, а на очень светлом акценте — чёрный, иначе он сливается с фоном
    c.knob_on = if WHITE.contrast(c.accent) >= 1.8 { WHITE } else { BLACK };
    c
}

fn base(mode: Mode) -> Colors {
    let dark = Colors {
        bg: Rgb(0x14171C), surface: Rgb(0x1D2127), surface_hover: Rgb(0x272C34), line: Rgb(0x2F353E), knob: Rgb(0x3A414C),
        text: Rgb(0xF1F3F5), muted: Rgb(0xB4BBC5), dim: Rgb(0x98A0AC), accent: Rgb(0x34D399), accent_deep: Rgb(0x17362D),
        on_accent: Rgb(0x14171C), good: Rgb(0x34D399), warn: Rgb(0xFBBF24), danger: Rgb(0xF87171), knob_off: Rgb(0xB9BABF),
        knob_on: WHITE,
    };
    let light = Colors {
        bg: Rgb(0xF3F4F6), surface: WHITE, surface_hover: Rgb(0xEEF1F5), line: Rgb(0xE4E6EA), knob: Rgb(0xDCDFE4),
        text: Rgb(0x17181C), muted: Rgb(0x50555F), dim: Rgb(0x626771), accent: Rgb(0x2563EB), accent_deep: Rgb(0xE6EEFE),
        on_accent: WHITE, good: Rgb(0x16A34A), warn: Rgb(0xD97706), danger: Rgb(0xDC2626), knob_off: WHITE, knob_on: WHITE,
    };
    match mode {
        Mode::Dark => dark,
        Mode::Light => light,
        // полностью чёрный фон, карточки чуть светлее
        Mode::Amoled => Colors {
            bg: BLACK, surface: Rgb(0x101012), surface_hover: Rgb(0x1A1A1D), line: Rgb(0x222226), knob: Rgb(0x2C2C31),
            text: Rgb(0xF4F4F6), muted: Rgb(0xB6B7BE), dim: Rgb(0x95969E), ..dark
        },
        // кремовый фон и тёплые серые вместо холодных
        Mode::Warm => Colors {
            bg: Rgb(0xF4EFE6), surface: Rgb(0xFFFBF4), surface_hover: Rgb(0xF1EADD), line: Rgb(0xE5DCCB), knob: Rgb(0xDDD3C1),
            text: Rgb(0x2A2520), muted: Rgb(0x5A5147), dim: Rgb(0x6A6053), ..light
        },
        // чёрный фон, белый текст, жёлтый акцент; состояния различаются и цветом, и яркостью
        Mode::Contrast => Colors {
            bg: BLACK, surface: BLACK, surface_hover: Rgb(0x1A1A1A), line: WHITE, knob: Rgb(0x5A5A5A), text: WHITE, muted: WHITE,
            dim: Rgb(0xC8C8C8), accent: Rgb(0xFFFF00), accent_deep: BLACK, on_accent: BLACK, good: Rgb(0x5CFF5C),
            warn: Rgb(0xFFB000), danger: Rgb(0xFF5A5A), knob_off: WHITE, knob_on: BLACK,
        },
    }
}

fn apply_accent(c: &mut Colors, accent: Accent, light: bool) {
    let [dark_accent, dark_deep, light_accent, light_deep] = match accent {
        Accent::Auto => return,
        Accent::Green => [0x34D399, 0x17362D, 0x059669, 0xD9F7EA],
        Accent::Blue => [0x60A5FA, 0x0F1E36, 0x2563EB, 0xE6EEFE],
        Accent::Purple => [0xA78BFA, 0x1C1736, 0x7C3AED, 0xEFEAFE],
        Accent::Orange => [0xFB923C, 0x2D1A0B, 0xEA580C, 0xFFEEDD],
        Accent::Pink => [0xF472B6, 0x2F1426, 0xDB2777, 0xFDE8F3],
        Accent::Free(rgb) => {
            c.accent = fit(rgb, light);
            c.accent_deep = if light { c.accent.mix(WHITE, 0.88) } else { c.accent.mix(c.bg, 0.82) };
            return;
        }
    };
    (c.accent, c.accent_deep) = if light { (Rgb(light_accent), Rgb(light_deep)) } else { (Rgb(dark_accent), Rgb(dark_deep)) };
}

/// Свой цвет: в тёмной теме слишком тёмный — осветлить, в светлой — затемнять, пока белый текст на нём не станет виден.
fn fit(rgb: Rgb, light: bool) -> Rgb {
    let mut c = rgb;
    if light {
        for _ in 0..20 {
            if c.contrast(WHITE) >= 3.0 {
                break;
            }
            c = c.mix(BLACK, 0.06);
        }
        return c;
    }
    let [r, g, b] = c.ch().map(f32::from);
    let lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
    if lum < 0.45 { c.mix(WHITE, 0.45 - lum) } else { c }
}

/// Своя схема: четыре цвета, которые выбирает человек. Остальные выводятся из них.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scheme {
    pub bg: Rgb,
    pub surface: Rgb,
    pub text: Rgb,
    pub accent: Rgb,
}

impl Scheme {
    /// «14171C,1D2127,F1F3F5,34D399»
    pub fn parse(s: &str) -> Option<Scheme> {
        let all: Vec<Rgb> = s.split(',').map(Rgb::from_hex).collect::<Option<_>>()?;
        let [bg, surface, text, accent] = all[..] else { return None };
        Some(Scheme { bg, surface, text, accent })
    }

    pub fn list(self) -> [Rgb; 4] {
        [self.bg, self.surface, self.text, self.accent]
    }

    pub fn from_list([bg, surface, text, accent]: [Rgb; 4]) -> Scheme {
        Scheme { bg, surface, text, accent }
    }

    pub fn to_text(self) -> String {
        self.list().map(Rgb::hex).join(",")
    }

    /// Все цвета окна. Если выбранное нечитаемо, фон и текст раздвигаются, пока текст не станет виден.
    pub fn colors(self) -> Colors {
        let light = self.bg.contrast(BLACK) > self.bg.contrast(WHITE);
        let (ink, paper) = if light { (BLACK, WHITE) } else { (WHITE, BLACK) };
        let push = |mut c: Rgb, to: Rgb, ok: &dyn Fn(Rgb) -> bool| {
            for _ in 0..60 {
                if ok(c) {
                    break;
                }
                c = c.mix(to, 0.08);
            }
            if ok(c) { c } else { to }
        };
        let bg = push(self.bg, paper, &|c| ink.contrast(c) >= 9.0);
        let surface = push(self.surface, paper, &|c| ink.contrast(c) >= 9.0);
        let on_both = |min: f64| move |c: Rgb| c.contrast(surface) >= min && c.contrast(bg) >= min;
        let text = push(self.text, ink, &on_both(7.0));
        let accent = push(self.accent, ink, &on_both(3.0));
        let deep = accent.mix(surface, 0.84);
        Colors {
            bg,
            surface,
            text,
            accent,
            surface_hover: surface.mix(ink, 0.06),
            line: surface.mix(ink, 0.11),
            knob: surface.mix(ink, 0.18),
            muted: push(text.mix(surface, 0.28), ink, &on_both(5.5)),
            dim: push(text.mix(surface, 0.42), ink, &on_both(4.5)),
            accent_deep: deep,
            on_accent: if WHITE.contrast(accent) >= 4.5 { WHITE } else { BLACK },
            knob_on: if WHITE.contrast(accent) >= 1.8 { WHITE } else { BLACK },
            ..base(if light { Mode::Light } else { Mode::Dark })
        }
    }
}
