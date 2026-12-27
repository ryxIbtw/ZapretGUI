//! Папка zapret-discord-youtube: стратегии и настройки. Процессами и службой занимается winws.rs.
//! Файлы настроек совместимы с service.bat (utils\game_filter.enabled, utils\youtube_ws.enabled, lists\ipset-all.txt).
use crate::tf;
use super::lang::t;
use super::list_file::{DOMAIN_PLACEHOLDER, IPSET_PLACEHOLDER};
use super::read_text;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

pub const FAKE_DISCORD: &str = "ACTIVE_DISCORD_UDP.bin";
pub const FAKE_GAME: &str = "ACTIVE_GAME_UDP.bin";
const ALL_PORTS: &str = "1024-65535";

const WS_OPTIONS: &str = r#"--wf-tcp-empty=1 --ipcache-hostname=1 --lua-init=@"..\lua\wssize-compensate.lua" --lua-init=@"..\lua\wssize-retry.lua""#;
const WS_PROFILE: &str = "--name=GooglevideoWS --filter-tcp=443 --hostlist-domains=googlevideo.com --payload=all --in-range=-s1 --lua-desync=wssize_first_retry \
    --lua-desync=wssize_compensate --in-range=x --lua-desync=wssize:wsize=1:scale=1 --payload=tls_client_hello %YoutubeWSActions% --new";
const WS_MODES: [[&str; 3]; 4] = [
    ["disabled", "", ""],
    ["ws-fake", "--lua-desync=fake:blob=gz:tcp_seq=-10000:tcp_ack=-66000:ip_id=zero:repeats=5 --lua-desync=multidisorder:pos=1,midsld:ip_id=zero", "--blob=gz:0x00000000"],
    ["ws-disorder", "--lua-desync=multidisorder:pos=1,midsld-1:ip_id=zero", ""],
    ["ws-disorder2", "--lua-desync=multidisorder:pos=1,sld+2,midsld+2,endhost-3:ip_id=zero", ""],
];
/// Режим, который service.bat ставит сам, если файла настройки нет.
pub const WS_DEFAULT: &str = "ws-disorder";

pub struct Zapret {
    pub root: PathBuf,
    pub bin: PathBuf,
    pub lists: PathBuf,
    pub utils: PathBuf,
    pub lua: PathBuf,
    // окно спрашивает состояние каждые 2 секунды, поэтому файлы перечитываются, только если изменились
    service: Cached<ServiceBat>,
    ipset: Cached<Ipset>,
}

/// Команда запуска из файла стратегии.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    /// winws.exe (zapret 1.x) или winws2.exe (zapret 2.x).
    pub exe: String,
    pub args: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GameMode {
    #[default]
    Disabled,
    All,
    Tcp,
    Udp,
}

impl GameMode {
    pub const ALL: [GameMode; 4] = [GameMode::Disabled, GameMode::All, GameMode::Tcp, GameMode::Udp];

    pub fn name(self) -> &'static str {
        match self {
            GameMode::Disabled => "disabled",
            GameMode::All => "all",
            GameMode::Tcp => "tcp",
            GameMode::Udp => "udp",
        }
    }
    pub fn from_name(s: &str) -> Option<GameMode> {
        Self::ALL.into_iter().find(|m| s.eq_ignore_ascii_case(m.name()))
    }
}

/// Игровой фильтр: режим и порты.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub mode: GameMode,
    pub tcp: String,
    pub udp: String,
}

impl Default for Game {
    fn default() -> Self {
        Game { mode: GameMode::Disabled, tcp: ALL_PORTS.into(), udp: ALL_PORTS.into() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ipset {
    /// По списку.
    Loaded,
    /// Выключен.
    None,
    /// Все IP.
    Any,
}

impl Ipset {
    pub fn name(self) -> &'static str {
        match self {
            Ipset::Loaded => "loaded",
            Ipset::None => "none",
            Ipset::Any => "any",
        }
    }
    pub fn from_name(s: &str) -> Option<Ipset> {
        [Ipset::Loaded, Ipset::None, Ipset::Any].into_iter().find(|m| m.name() == s)
    }
}

/// Режим YouTube WS (zapret 2.x): отдельный профиль для googlevideo.com, чинит загрузку видео ценой скорости.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WsMode {
    pub name: String,
    actions: String,
    extra: String,
}

/// То, что программа берёт из service.bat.
#[derive(Clone, Debug)]
struct ServiceBat {
    version: String,
    has_ws: bool,
    ws_modes: Vec<WsMode>,
    ws_options: String,
    ws_profile: String,
}

struct Cached<T>(Mutex<Option<(SystemTime, u64, T)>>);

impl<T: Clone> Cached<T> {
    fn new() -> Self {
        Cached(Mutex::new(None))
    }
    fn get(&self, path: &Path, read: impl FnOnce() -> T) -> T {
        let Some((time, len)) = fs::metadata(path).and_then(|m| Ok((m.modified()?, m.len()))).ok() else { return read() };
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match &*slot {
            Some((t, l, v)) if (*t, *l) == (time, len) => v.clone(),
            _ => slot.insert((time, len, read())).2.clone(),
        }
    }
    fn forget(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

impl Zapret {
    pub fn new(root: &Path) -> Zapret {
        let full = std::path::absolute(root).unwrap_or_else(|_| root.into());
        let root = PathBuf::from(full.to_string_lossy().trim_end_matches('\\'));
        Zapret {
            bin: root.join("bin"),
            lists: root.join("lists"),
            utils: root.join("utils"),
            lua: root.join("lua"),
            root,
            service: Cached::new(),
            ipset: Cached::new(),
        }
    }

    /// Файлы папки поменяли снаружи: перечитать их.
    pub fn refresh(&self) {
        self.service.forget();
        self.ipset.forget();
    }

    pub fn is_valid_root(dir: &Path) -> bool {
        dir.join("service.bat").is_file() && dir.join("bin").is_dir()
    }

    /// zapret 2.x: в bin лежит winws2.exe. Иначе — старый zapret 1.x с winws.exe.
    pub fn is_v2(&self) -> bool {
        self.bin.join("winws2.exe").is_file()
    }

    /// Поколение zapret в папке: 1 или 2; None — zapret здесь ещё нет. Узнаётся и без winws: его мог удалить антивирус.
    pub fn generation(&self) -> Option<u32> {
        if self.is_v2() || self.has_ws() || self.lua.is_dir() {
            Some(2)
        } else {
            (self.root.join("service.bat").is_file() || self.bin.join("winws.exe").is_file()).then_some(1)
        }
    }

    fn service_bat(&self) -> ServiceBat {
        let f = self.root.join("service.bat");
        self.service.get(&f, || ServiceBat::parse(&read_text(&f).unwrap_or_default()))
    }

    /// Версия из service.bat; пусто — не удалось узнать.
    pub fn version(&self) -> String {
        self.service_bat().version
    }

    // ---------- стратегии ----------

    /// Имена стратегий в порядке «ALT2, ALT10», а не «ALT10, ALT2».
    pub fn strategies(&self) -> Vec<String> {
        let mut v: Vec<String> = files_with_ext(&self.root, "bat")
            .into_iter()
            .filter(|n| !n.to_lowercase().starts_with("service"))
            .collect();
        v.sort_by_cached_key(|n| natural_key(n));
        v
    }

    /// Достаёт команду запуска winws из файла стратегии и подставляет переменные.
    pub fn launch(&self, strategy: &str) -> Result<Launch, String> {
        let f = self.root.join(format!("{strategy}.bat"));
        let text = read_text(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        self.parse_launch(&text)
    }

    /// Разбор как в service.bat: команда начинается со строки с winws(2).exe и продолжается, пока строка кончается на ^.
    /// Пустые строки внутри команды пропускаются (в zapret 2.x они стоят между её частями).
    pub fn parse_launch(&self, text: &str) -> Result<Launch, String> {
        let mut exe = None;
        let mut cmd = String::new();
        for raw in text.lines() {
            let mut line = raw.trim();
            if exe.is_none() {
                if line.starts_with("::") || line.get(..4).is_some_and(|p| p.eq_ignore_ascii_case("rem ")) {
                    continue;
                }
                let Some((name, rest)) = split_at_winws(line) else { continue };
                exe = Some(name);
                line = rest.strip_prefix('"').unwrap_or(rest);
            } else if line.is_empty() {
                continue;
            }
            let part = line.strip_suffix('^');
            cmd.push_str(part.unwrap_or(line));
            cmd.push(' ');
            if part.is_none() {
                break;
            }
        }
        let Some(exe) = exe else {
            return Err(t(
                "В файле стратегии не найден запуск winws.exe или winws2.exe",
                "No winws.exe or winws2.exe launch found in the strategy file",
            )
            .into());
        };
        let args = self.expand(&cmd);
        Ok(Launch { exe: exe.into(), args: args.split_whitespace().collect::<Vec<_>>().join(" ") })
    }

    fn expand(&self, cmd: &str) -> String {
        let game = self.game();
        let (tcp, udp) = (game.tcp.as_str(), game.udp.as_str());
        let (ws_options, ws_profile) = self.ws_args();
        let var = |name: &str| -> Option<String> {
            Some(match name.to_ascii_lowercase().as_str() {
                "bin" => dir(&self.bin),
                "lists" => dir(&self.lists),
                "lua" => dir(&self.lua),
                "gamefilter" => match game.mode {
                    GameMode::Disabled => "12",
                    GameMode::Udp => udp,
                    _ => tcp,
                }
                .into(),
                "gamefiltertcp" => if matches!(game.mode, GameMode::All | GameMode::Tcp) { tcp } else { "12" }.into(),
                "gamefilterudp" => if matches!(game.mode, GameMode::All | GameMode::Udp) { udp } else { "12" }.into(),
                "youtubewsoptions" => ws_options.clone(),
                "youtubewsprofile" => ws_profile.clone(),
                _ => return None,
            })
        };
        let mut out = String::with_capacity(cmd.len() * 2);
        let mut rest = cmd;
        while let Some(i) = rest.find('%') {
            out.push_str(&rest[..i]);
            rest = &rest[i + 1..];
            if let Some(r) = rest.strip_prefix('%') {
                out.push('%');
                rest = r;
            } else if let Some(r) = rest.strip_prefix("~dp0") {
                out.push_str(&dir(&self.root));
                rest = r;
            } else if let Some((name, r)) = rest.split_once('%').filter(|(n, _)| is_var_name(n)) {
                match var(name) {
                    Some(v) => out.push_str(&v),
                    None => out.extend(["%", name, "%"]),
                }
                rest = r;
            } else {
                out.push('%');
            }
        }
        out.push_str(rest);
        out.replace("^!", "!")
    }

    /// Понимает ли программа эту версию zapret: хотя бы одна стратегия разбирается и её winws лежит в bin.
    pub fn is_supported(&self) -> bool {
        self.strategies().iter().any(|s| self.launch(s).is_ok_and(|l| self.bin.join(l.exe).is_file()))
    }

    // ---------- игровой фильтр ----------

    fn game_file(&self) -> PathBuf {
        self.utils.join("game_filter.enabled")
    }

    pub fn game(&self) -> Game {
        let mut g = Game::default();
        let text = read_text(&self.game_file()).unwrap_or_default();
        for line in text.lines() {
            let (key, val) = line.split_once('=').unwrap_or((line, ""));
            let (key, val) = (key.trim().to_lowercase(), val.trim());
            match key.as_str() {
                "mode" => g.mode = GameMode::from_name(val).unwrap_or_default(),
                "all" => g.mode = GameMode::All,
                "tcp" if val.is_empty() => g.mode = GameMode::Tcp,
                "udp" if val.is_empty() => g.mode = GameMode::Udp,
                "tcp" => g.tcp = port_ranges(val).unwrap_or(g.tcp),
                "udp" => g.udp = port_ranges(val).unwrap_or(g.udp),
                _ => {}
            }
        }
        g
    }

    pub fn set_game(&self, g: &Game) -> io::Result<()> {
        fs::create_dir_all(&self.utils)?;
        fs::write(self.game_file(), format!("mode={}\r\ntcp={}\r\nudp={}\r\n", g.mode.name(), g.tcp, g.udp))
    }

    // ---------- YouTube WS ----------

    fn ws_file(&self) -> PathBuf {
        self.utils.join("youtube_ws.enabled")
    }

    /// В этой версии zapret есть режим YouTube WS (он описан в service.bat).
    pub fn has_ws(&self) -> bool {
        self.service_bat().has_ws
    }

    /// Действует ли YouTube WS на эту стратегию: своя или старая может его не подключать.
    pub fn takes_ws(&self, strategy: &str) -> bool {
        let uses = |text: String| text.to_ascii_lowercase().contains("%youtubewsprofile%");
        self.has_ws() && read_text(&self.root.join(format!("{strategy}.bat"))).is_ok_and(uses)
    }

    pub fn ws_modes(&self) -> Vec<WsMode> {
        self.service_bat().ws_modes
    }

    /// Выбранный режим. Файла нет — ws-disorder (как у Flowseal); неизвестный режим — disabled.
    pub fn ws_mode(&self) -> String {
        let want = match read_text(&self.ws_file()) {
            Ok(text) => text.lines().rev().find_map(|l| {
                let l = l.trim().to_ascii_lowercase();
                l.strip_prefix("mode=").filter(|m| is_mode_name(m)).map(str::to_string)
            }),
            Err(_) => Some(WS_DEFAULT.into()),
        };
        want.filter(|w| self.ws_modes().iter().any(|m| m.name == *w)).unwrap_or_else(|| "disabled".into())
    }

    pub fn set_ws_mode(&self, mode: &str) -> io::Result<()> {
        fs::create_dir_all(&self.utils)?;
        fs::write(self.ws_file(), format!("mode={mode}\r\n"))
    }

    /// Что подставить вместо %YoutubeWSOptions% и %YoutubeWSProfile%. Пути к lua — полные.
    fn ws_args(&self) -> (String, String) {
        let bat = self.service_bat();
        let name = self.ws_mode();
        let mode = bat.ws_modes.iter().find(|m| m.name == name && name != "disabled");
        let Some(mode) = mode.filter(|_| bat.has_ws) else { return Default::default() };
        let full = |s: &str| s.replace(r"..\lua\", &dir(&self.lua));
        let mut options = full(&bat.ws_options);
        if !mode.extra.is_empty() {
            options = options + " " + &mode.extra;
        }
        (options, full(&bat.ws_profile.replace("%YoutubeWSActions%", &mode.actions)))
    }

    // ---------- IPSet ----------

    fn ipset_file(&self) -> PathBuf {
        self.lists.join("ipset-all.txt")
    }

    fn ipset_backup(&self) -> PathBuf {
        self.lists.join("ipset-all.txt.backup")
    }

    pub fn ipset_mode(&self) -> Ipset {
        let f = self.ipset_file();
        self.ipset.get(&f, || match fs::read(&f) {
            Err(_) => Ipset::Any,
            Ok(b) if b.is_empty() => Ipset::Any,
            Ok(b) if b.windows(IPSET_PLACEHOLDER.len()).any(|w| w == IPSET_PLACEHOLDER.as_bytes()) => Ipset::None,
            Ok(_) => Ipset::Loaded,
        })
    }

    pub fn set_ipset(&self, target: Ipset) -> Result<(), String> {
        let (cur, file, backup) = (self.ipset_mode(), self.ipset_file(), self.ipset_backup());
        if cur == target {
            return Ok(());
        }
        let done = if target == Ipset::Loaded {
            if !backup.is_file() {
                return Err(t(
                    "Нет сохранённого списка — нажмите «Обновить список IPSet» на странице «Сайты и списки»",
                    "No saved list — click “Update IPSet list” on the Sites and lists page",
                )
                .into());
            }
            fs::copy(&backup, &file).and_then(|_| fs::remove_file(&backup))
        } else {
            let saved = if cur == Ipset::Loaded { fs::copy(&file, &backup).map(drop) } else { Ok(()) };
            let text = if target == Ipset::None { format!("{IPSET_PLACEHOLDER}\r\n") } else { String::new() };
            saved.and_then(|()| fs::write(&file, text))
        };
        self.ipset.forget();
        done.map_err(|e| e.to_string())
    }

    /// Кладёт скачанный список. Режим не меняется: если IPSet выключен или «Все IP», список лежит про запас
    /// и включится, когда человек выберет «По списку». true — новый список уже работает.
    pub fn store_ipset(&self, text: &str) -> Result<bool, String> {
        if !looks_like_ip_list(text) {
            return Err(t(
                "Скачанный список не похож на список IP-адресов — оставлен прежний",
                "The downloaded list doesn't look like an IP list — the old one is kept",
            )
            .into());
        }
        let active = self.ipset_mode() == Ipset::Loaded;
        let to = if active { self.ipset_file() } else { self.ipset_backup() };
        fs::write(to, text).map_err(|e| e.to_string())?;
        self.ipset.forget();
        Ok(active)
    }

    // ---------- fake-файлы ----------

    pub fn fake_files(&self) -> Vec<String> {
        let mut v = files_with_ext(&self.bin, "bin");
        v.retain(|n| !n.to_lowercase().starts_with("active_"));
        v.sort_by_cached_key(|n| n.to_uppercase());
        v
    }

    /// Какой из fake-файлов сейчас скопирован в ACTIVE_*.bin.
    pub fn current_fake(&self, active: &str) -> Option<String> {
        let now = fs::read(self.bin.join(active)).ok()?;
        self.fake_files().into_iter().find(|n| {
            let f = self.bin.join(format!("{n}.bin"));
            fs::metadata(&f).is_ok_and(|m| m.len() == now.len() as u64) && fs::read(&f).is_ok_and(|b| b == now)
        })
    }

    pub fn set_fake(&self, active: &str, name: &str) -> io::Result<()> {
        fs::copy(self.bin.join(format!("{name}.bin")), self.bin.join(active)).map(drop)
    }

    // ---------- прочие файлы ----------

    /// Проверка обновлений zapret включена (тот же флаг, что у service.bat).
    pub fn updates_enabled(&self) -> bool {
        self.utils.join("check_updates.enabled").is_file()
    }

    pub fn set_updates_enabled(&self, on: bool) -> io::Result<()> {
        let f = self.utils.join("check_updates.enabled");
        if on {
            fs::create_dir_all(&self.utils)?;
            fs::write(f, "ENABLED\r\n")
        } else if f.is_file() {
            fs::remove_file(f)
        } else {
            Ok(())
        }
    }

    /// Недостающие файлы, которые service.bat создаёт перед запуском. Готовые не меняются.
    pub fn ensure_user_files(&self) -> io::Result<()> {
        fs::create_dir_all(&self.lists)?;
        let missing = |name: &str, text: String| {
            let f = self.lists.join(name);
            if f.exists() { Ok(()) } else { fs::write(f, text) }
        };
        missing("ipset-exclude-user.txt", format!("{IPSET_PLACEHOLDER}\r\n"))?;
        missing("list-general-user.txt", format!("# Never leave this file empty\r\n{DOMAIN_PLACEHOLDER}\r\n"))?;
        missing("list-exclude-user.txt", format!("{DOMAIN_PLACEHOLDER}\r\n"))?;
        if self.has_ws() && !self.ws_file().exists() {
            self.set_ws_mode(WS_DEFAULT)?;
        }
        Ok(())
    }
}

/// По этой строке программа узнаёт свои стратегии и не убирает их при обновлении zapret.
const OWN_MARK: &str = ":: ZapretGUI-custom";

/// Стратегия сделана в программе, а не взята у Flowseal.
pub fn is_own(text: &str) -> bool {
    text.contains(OWN_MARK)
}

impl Zapret {
    /// Каких файлов, нужных для запуска, нет в папке. zapret 2 узнаётся по service.bat: winws2.exe мог удалить антивирус.
    pub fn missing_files(&self) -> Vec<&'static str> {
        const V1: [&str; 1] = [r"bin\winws.exe"];
        const V2: [&str; 4] = [r"bin\winws2.exe", r"lua\blobs.lua", r"lua\zapret-lib.lua", r"lua\zapret-antidpi.lua"];
        const BOTH: [&str; 5] = [r"bin\WinDivert.dll", r"bin\WinDivert64.sys", r"bin\cygwin1.dll", "service.bat", r"lists\list-general.txt"];
        let own: &[&'static str] = if self.generation() == Some(2) { &V2 } else { &V1 };
        let bad = |f: &&&str| !fs::metadata(self.root.join(f)).is_ok_and(|m| m.is_file() && m.len() > 0);
        own.iter().chain(&BOTH).filter(bad).copied().collect()
    }

    /// Чего не хватает для запуска этой стратегии: ещё и её списков, fake-файлов и скриптов.
    pub fn missing_for(&self, strategy: &str) -> Vec<String> {
        let mut all: Vec<String> = self.missing_files().into_iter().map(String::from).collect();
        let (root, args) = (dir(&self.root), self.launch(strategy).map(|l| l.args).unwrap_or_default());
        for (i, _) in args.match_indices(&root) {
            // в кавычках имя бывает с пробелами: оно кончается на кавычке
            let (rest, quoted) = (&args[i + root.len()..], args[..i].matches('"').count() % 2 == 1);
            let file = rest.split(|c| c == '"' || !quoted && c == ' ' || c == ',').next().unwrap_or_default();
            // свои списки программа создаёт сама перед запуском
            let own = file.is_empty() || file.ends_with('\\') || file.ends_with("-user.txt");
            if !own && !self.root.join(file).is_file() && !all.iter().any(|f| f.eq_ignore_ascii_case(file)) {
                all.push(file.into());
            }
        }
        all
    }

    pub fn strategy_text(&self, name: &str) -> io::Result<String> {
        read_text(&self.root.join(format!("{name}.bat")))
    }

    /// Имя для своей копии стратегии: «general (моя)», «general (моя 2)»…
    pub fn own_name(&self, source: &str) -> String {
        let tail = [" (моя", " (my"].iter().find_map(|p| source.rfind(p)).filter(|_| source.ends_with(')'));
        let base = &source[..tail.unwrap_or(source.len())];
        let name = |i: u32| if i == 1 { tf!("{base} (моя)", "{base} (my)") } else { tf!("{base} (моя {i})", "{base} (my {i})") };
        (1..).map(name).find(|n| !self.root.join(format!("{n}.bat")).exists()).unwrap_or_default()
    }

    /// Записывает свою стратегию. Чужие (Flowseal) не перезаписывает, непонятный текст не принимает.
    pub fn save_own_strategy(&self, name: &str, body: &str) -> Result<(), String> {
        let bad = |c: char| c.is_control() || r#"<>:"/\|?*"#.contains(c) || matches!(c, '%' | '!' | '^' | '&');
        if name.is_empty() || name.chars().count() > 80 || name.contains(bad) || name.ends_with(['.', ' ']) {
            return Err(t("В названии есть недопустимые знаки", "The name has invalid characters").into());
        }
        if name.to_lowercase().starts_with("service") {
            return Err(t("Это имя занято", "This name is taken").into());
        }
        let path = self.root.join(format!("{name}.bat"));
        if path.exists() && !read_text(&path).is_ok_and(|s| s.contains(OWN_MARK)) {
            return Err(t("Так называется стратегия Flowseal — выберите другое имя", "A Flowseal strategy has this name — pick another").into());
        }
        let launch = self.parse_launch(body)?;
        if !self.bin.join(&launch.exe).is_file() {
            return Err(if launch.exe == "winws.exe" && self.is_v2() {
                t(
                    "Это стратегия для старого zapret 1.x (winws.exe). В zapret 2 нужен winws2.exe и параметры --lua-desync.",
                    "This is a zapret 1.x strategy (winws.exe). zapret 2 needs winws2.exe and --lua-desync options.",
                )
                .into()
            } else {
                format!("{}{}", t("В папке bin нет ", "The bin folder has no "), launch.exe)
            });
        }
        let mark = if body.contains(OWN_MARK) { String::new() } else { format!("{OWN_MARK}\r\n") };
        fs::write(path, mark + &body.replace("\r\n", "\n").replace('\n', "\r\n")).map_err(|e| e.to_string())
    }
}

impl ServiceBat {
    fn parse(text: &str) -> ServiceBat {
        let (mut modes, mut options, mut profile) = (Vec::new(), None, None);
        for line in text.lines().map(str::trim) {
            modes.extend(ws_mode_line(line));
            // выше в файле стоят пустые заготовки «set "YoutubeWSOptions="» — нужна первая непустая
            options = options.or_else(|| set_value(line, "YoutubeWSOptions"));
            profile = profile.or_else(|| set_value(line, "YoutubeWSProfile"));
        }
        let (ws_modes, ws_options, ws_profile) = match (options, profile) {
            (Some(o), Some(p)) if !modes.is_empty() => (modes, o, p),
            // разобрать не вышло — встроенная копия из zapret 2.0.0
            _ => {
                let mode = |[n, a, e]: [&str; 3]| WsMode { name: n.into(), actions: a.into(), extra: e.into() };
                (WS_MODES.map(mode).to_vec(), WS_OPTIONS.into(), WS_PROFILE.into())
            }
        };
        let version = text.split_once("set \"LOCAL_VERSION=").and_then(|(_, r)| r.split_once('"'));
        ServiceBat {
            version: version.map_or("", |(v, _)| v.trim()).into(),
            has_ws: text.to_ascii_lowercase().contains(":youtube_ws_mode"),
            ws_modes,
            ws_options,
            ws_profile,
        }
    }
}

/// Непустое значение из строки вида  set "NAME=value"  (строки «if defined … set …» начинаются иначе).
fn set_value(line: &str, name: &str) -> Option<String> {
    let head = format!("set \"{name}=");
    let rest = line.get(..head.len()).filter(|h| h.eq_ignore_ascii_case(&head)).map(|_| &line[head.len()..])?;
    let value = &rest[..rest.rfind('"')?];
    (!value.is_empty()).then(|| value.into())
}

/// Строка  call :youtube_ws_mode имя "действия" "добавка".
fn ws_mode_line(line: &str) -> Option<WsMode> {
    let word = |s: &str, w: &str| -> Option<usize> {
        let ok = s.get(..w.len())?.eq_ignore_ascii_case(w) && s[w.len()..].starts_with(char::is_whitespace);
        ok.then_some(w.len())
    };
    let rest = line[word(line, "call")?..].trim_start();
    let rest = rest[word(rest, ":youtube_ws_mode")?..].trim_start();
    let (name, rest) = rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len()));
    if !is_mode_name(name) {
        return None;
    }
    let mut quoted = Vec::new();
    let mut rest = rest.trim();
    while let Some((q, r)) = rest.strip_prefix('"').and_then(|r| r.split_once('"')) {
        quoted.push(q.to_string());
        rest = r.trim_start();
    }
    if !rest.is_empty() || quoted.len() > 2 {
        return None;
    }
    let mut quoted = quoted.into_iter();
    Some(WsMode {
        name: name.to_ascii_lowercase(),
        actions: quoted.next().unwrap_or_default(),
        extra: quoted.next().unwrap_or_default(),
    })
}

fn is_mode_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn is_var_name(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Первое упоминание winws.exe или winws2.exe и всё, что после него.
fn split_at_winws(line: &str) -> Option<(&'static str, &str)> {
    let low = line.to_ascii_lowercase();
    ["winws.exe", "winws2.exe"]
        .into_iter()
        .filter_map(|n| low.find(n).map(|i| (i, n)))
        .min()
        .map(|(i, n)| (n, &line[i + n.len()..]))
}

fn dir(p: &Path) -> String {
    format!("{}\\", p.display())
}

/// Имена файлов папки с таким расширением, без него.
fn files_with_ext(dir: &Path, ext: &str) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) && p.is_file())
        .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
        .collect()
}

/// Числа дополняются нулями: «ALT2» идёт раньше «ALT10».
fn natural_key(s: &str) -> String {
    let mut out = String::new();
    for part in s.to_uppercase().as_bytes().chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit()) {
        let part = String::from_utf8_lossy(part);
        if part.starts_with(|c: char| c.is_ascii_digit()) { out += &format!("{part:0>8}") } else { out += &part }
    }
    out
}

/// «1024-65535, 80» → «1024-65535,80»; None — не порты.
pub fn port_ranges(s: &str) -> Option<String> {
    let s = s.replace(' ', "");
    let port = |p: &str| -> Option<u32> {
        (p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit())).then(|| p.parse().ok())?.filter(|n| (1..=65535).contains(n))
    };
    let ok = s.split(',').all(|item| {
        let (a, b) = item.split_once('-').unwrap_or((item, item));
        matches!((port(a), port(b)), (Some(a), Some(b)) if a <= b)
    });
    ok.then_some(s)
}

/// Почти все непустые строки — адреса или подсети; комментарии # не считаются.
pub fn looks_like_ip_list(text: &str) -> bool {
    let (mut ok, mut bad) = (0, 0);
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if super::list_file::normalize(l, true).is_ok() { ok += 1 } else { bad += 1 }
    }
    ok > 0 && bad <= ok / 50
}
