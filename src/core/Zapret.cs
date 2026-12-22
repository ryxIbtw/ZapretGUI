// Логика работы с папкой zapret-discord-youtube: стратегии, служба, настройки, обновление.
// Файлы настроек совместимы с service.bat (utils\game_filter.enabled, utils\check_updates.enabled, lists\ipset-all.txt).
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Runtime.InteropServices;
using System.ServiceProcess;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using Microsoft.Win32;

namespace ZapretGui
{
    class Zapret
    {
        public const string ServiceName = "zapret";
        const string ServiceKey = @"SYSTEM\CurrentControlSet\Services\zapret";
        public const string IpsetPlaceholder = "203.0.113.113/32";
        public const string DomainPlaceholder = "domain.example.abc";
        const string VersionUrl = "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/main/.service/version.txt";
        const string IpsetUrl = "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/refs/heads/main/.service/ipset-service.txt";
        const string ReleaseApi = "https://api.github.com/repos/Flowseal/zapret-discord-youtube/releases/latest";
        public const string ReleasesUrl = "https://github.com/Flowseal/zapret-discord-youtube/releases/latest";
        public const string FakeDiscord = "ACTIVE_DISCORD_UDP.bin", FakeGame = "ACTIVE_GAME_UDP.bin";

        static readonly UTF8Encoding Utf8NoBom = new UTF8Encoding(false);

        public readonly string Root, Bin, Lists, Utils, Lua;

        // Имена процесса обхода: winws — zapret 1.x, winws2 — zapret 2.x (ядро zapret2).
        public static readonly string[] ProcessNames = { "winws", "winws2" };

        public Zapret(string root)
        {
            Root = Path.GetFullPath(root).TrimEnd('\\');
            Bin = Path.Combine(Root, "bin");
            Lists = Path.Combine(Root, "lists");
            Utils = Path.Combine(Root, "utils");
            Lua = Path.Combine(Root, "lua");
        }

        public static bool IsValidRoot(string dir)
        {
            if (string.IsNullOrEmpty(dir)) return false;
            try { return File.Exists(Path.Combine(dir, "service.bat")) && Directory.Exists(Path.Combine(dir, "bin")); }
            catch { return false; }
        }

        // zapret 2.x: в bin лежит winws2.exe (с ним — папка lua). Иначе — старый zapret 1.x с winws.exe.
        public bool IsV2 { get { return File.Exists(Path.Combine(Bin, "winws2.exe")); } }
        public string Winws { get { return Path.Combine(Bin, IsV2 ? "winws2.exe" : "winws.exe"); } }

        // Все процессы обхода (winws и winws2).
        public static Process[] WinwsProcesses()
        {
            return ProcessNames.SelectMany(n => Process.GetProcessesByName(n)).ToArray();
        }

        // Версия из service.bat. Файл перечитывается только если он изменился (окно спрашивает версию каждые 2 секунды).
        DateTime versionStamp; string versionCache;
        public string LocalVersion
        {
            get
            {
                try
                {
                    string f = Path.Combine(Root, "service.bat");
                    DateTime t = File.GetLastWriteTimeUtc(f);
                    if (versionCache != null && t == versionStamp) return versionCache;
                    var m = Regex.Match(File.ReadAllText(f), "set \"LOCAL_VERSION=([^\"]+)\"");
                    versionCache = m.Success ? m.Groups[1].Value.Trim() : "";
                    versionStamp = t;
                    return versionCache;
                }
                catch { return ""; }
            }
        }

        // ---------- Стратегии ----------

        public List<string> Strategies()
        {
            return Directory.GetFiles(Root, "*.bat")
                .Select(f => Path.GetFileNameWithoutExtension(f))
                .Where(n => !n.StartsWith("service", StringComparison.OrdinalIgnoreCase))
                .OrderBy(n => Regex.Replace(n, @"\d+", m => m.Value.PadLeft(8, '0')), StringComparer.OrdinalIgnoreCase)
                .ToList();
        }

        static readonly Regex ExeRx = new Regex(@"winws2?\.exe", RegexOptions.IgnoreCase);

        // Достаёт аргументы winws.exe / winws2.exe из .bat-файла стратегии и подставляет переменные.
        public string BuildArgs(string strategy) { string exe; return BuildArgs(strategy, out exe); }

        // exe — имя программы, которую запускает стратегия: winws.exe (zapret 1.x) или winws2.exe (zapret 2.x).
        public string BuildArgs(string strategy, out string exe)
        {
            return ParseArgs(File.ReadAllLines(Path.Combine(Root, strategy + ".bat"), Encoding.UTF8), out exe);
        }

        // Разбор так же, как в service.bat: команда начинается со строки с winws(2).exe и продолжается, пока строка
        // кончается на ^. Пустые строки внутри команды пропускаются (в zapret 2.x они стоят между частями команды).
        public string ParseArgs(IEnumerable<string> lines, out string exe)
        {
            var sb = new StringBuilder();
            bool capture = false;
            exe = null;
            foreach (string raw in lines)
            {
                string line = raw.Trim();
                if (!capture)
                {
                    if (line.StartsWith("::") || line.StartsWith("rem ", StringComparison.OrdinalIgnoreCase)) continue;
                    var m = ExeRx.Match(line);
                    if (!m.Success) continue;
                    exe = m.Value.ToLowerInvariant();
                    line = line.Substring(m.Index + m.Length);
                    if (line.StartsWith("\"")) line = line.Substring(1);
                    capture = true;
                }
                else if (line.Length == 0) continue;
                bool cont = line.EndsWith("^");
                if (cont) line = line.Substring(0, line.Length - 1);
                sb.Append(line).Append(' ');
                if (!cont) break;
            }
            if (!capture) throw new Exception(L.T("В файле стратегии не найден запуск winws.exe или winws2.exe", "No winws.exe or winws2.exe launch found in the strategy file"));
            string s = sb.ToString();

            var vars = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
            vars["BIN"] = Bin + "\\";
            vars["LISTS"] = Lists + "\\";
            vars["LUA"] = Lua + "\\";
            vars["GameFilter"] = GameMode == "udp" ? GameUdp : (GameMode == "disabled" ? "12" : GameTcp);
            vars["GameFilterTCP"] = (GameMode == "all" || GameMode == "tcp") ? GameTcp : "12";
            vars["GameFilterUDP"] = (GameMode == "all" || GameMode == "udp") ? GameUdp : "12";
            string wsOptions, wsProfile;
            YoutubeWsArgs(out wsOptions, out wsProfile);
            vars["YoutubeWSOptions"] = wsOptions;
            vars["YoutubeWSProfile"] = wsProfile;

            s = s.Replace("%%", "\u0001");
            s = s.Replace("%~dp0", Root + "\\");
            s = Regex.Replace(s, @"%([A-Za-z_][A-Za-z0-9_]*)%", m =>
            {
                string v;
                return vars.TryGetValue(m.Groups[1].Value, out v) ? v : m.Value;
            });
            s = s.Replace("\u0001", "%").Replace("^!", "!");
            return Regex.Replace(s, @"\s+", " ").Trim();
        }

        // ---------- Состояние ----------

        public bool IsRunning() { return WinwsProcesses().Length > 0; }

        public bool IsPidRunning(int pid)
        {
            return WinwsProcesses().Any(p => p.Id == pid);
        }

        public bool ServiceInstalled()
        {
            using (var k = Registry.LocalMachine.OpenSubKey(ServiceKey)) return k != null;
        }

        public string ServiceStrategy()
        {
            using (var k = Registry.LocalMachine.OpenSubKey(ServiceKey))
                return k == null ? null : k.GetValue("zapret-discord-youtube") as string;
        }

        // ---------- Запуск / остановка ----------

        // Возвращает PID процесса (или 0 при запуске службой).
        public int Start(string strategy, bool asService)
        {
            string exeName;
            string args = BuildArgs(strategy, out exeName);
            string exe = Path.Combine(Bin, exeName);
            if (!File.Exists(exe)) throw new Exception(L.T("Не найден bin\\", "Not found: bin\\") + exeName +
                (exeName == "winws.exe" && IsV2 ? L.T(". Эта стратегия от старого zapret 1.x — выберите другую.", ". This strategy is from the old zapret 1.x — pick another one.") : ""));
            StopAll(false);
            EnsureUserLists();
            if (HasYoutubeWs && !File.Exists(YoutubeWsFile)) YoutubeWsMode = "ws-disorder";   // как service.bat: файла нет — создаётся с режимом по умолчанию
            if (Diag.TcpTimestamps() != true)   // как service.bat: включать, только если выключены
            {
                Run("netsh.exe", "interface tcp set global timestamps=enabled");
                Journal.Add(L.T("Включены метки времени TCP (нужны стратегиям zapret)", "TCP timestamps enabled (zapret strategies need them)"));
            }
            if (asService) { InstallService(strategy, exe, args); return 0; }

            var psi = new ProcessStartInfo(exe, args)
            {
                WorkingDirectory = Bin,
                UseShellExecute = false,
                CreateNoWindow = true,
                WindowStyle = ProcessWindowStyle.Hidden
            };
            var p = Process.Start(psi);
            Thread.Sleep(1200);
            if (p.HasExited)
            {
                int code = p.ExitCode;
                // запустить ещё раз, уже с чтением вывода, — чтобы узнать причину (обычный запуск вывод не читает:
                // winws работает долго, и читать его вывод всё время незачем)
                string output = ProbeWinwsError(exe, args);
                throw new Exception(ExplainWinws(code, output));
            }
            return p.Id;
        }

        string ProbeWinwsError(string exe, string args)
        {
            try
            {
                var psi = new ProcessStartInfo(exe, args)
                {
                    WorkingDirectory = Bin, UseShellExecute = false, CreateNoWindow = true,
                    RedirectStandardOutput = true, RedirectStandardError = true,
                };
                using (var p = Process.Start(psi))
                {
                    var err = p.StandardError.ReadToEndAsync();
                    var outp = p.StandardOutput.ReadToEndAsync();
                    if (!p.WaitForExit(3000)) { try { p.Kill(); } catch { } return ""; }   // в этот раз запустился — значит, сбой был случайный
                    return (outp.Result + "\n" + err.Result).Trim();
                }
            }
            catch { return ""; }
        }

        // Понятная причина по коду выхода и сообщениям winws.exe.
        public static string ExplainWinws(int code, string output)
        {
            string o = (output ?? "").ToLowerInvariant();
            string why;
            if (o.Contains("access is denied") || o.Contains("отказано в доступе") || code == 5)
                why = L.T("Нет прав: программу нужно запускать от имени администратора.", "Access denied: the app must run as administrator.");
            else if (o.Contains("signature") || o.Contains("подпис") || code == 577 || code == 1275)
                why = L.T("Windows или антивирус не дал загрузить драйвер WinDivert. Добавьте папку zapret в исключения антивируса.",
                          "Windows or an antivirus blocked the WinDivert driver. Add the zapret folder to the antivirus exclusions.");
            else if (o.Contains("windivert") && (o.Contains("not found") || o.Contains("cannot find") || o.Contains("не найден") || code == 2))
                why = L.T("Не найден драйвер WinDivert в папке bin. Обновите zapret или проверьте, не удалил ли его антивирус.",
                          "The WinDivert driver is missing from the bin folder. Update zapret or check whether an antivirus removed it.");
            else if (o.Contains("already") || o.Contains("in use") || code == 32)
                why = L.T("Похоже, уже работает другая программа обхода или копия winws. Закройте её и попробуйте снова.",
                          "Another bypass program or winws copy seems to be running. Close it and try again.");
            else if (o.Contains("file") && (o.Contains("not found") || o.Contains("cannot open") || o.Contains("can't open")))
                why = L.T("Стратегия ссылается на файл, которого нет (список или fake-файл). Попробуйте другую стратегию или обновите zapret.",
                          "The strategy refers to a missing file (list or fake file). Try another strategy or update zapret.");
            else if (o.Contains("lua"))
                why = L.T("Ошибка в lua-скрипте стратегии. Проверьте папку lua в zapret (не удалил ли её антивирус) или обновите zapret.",
                          "A Lua script of the strategy failed. Check the lua folder in zapret (an antivirus may have removed it) or update zapret.");
            else if (o.Contains("invalid") || o.Contains("unknown option") || o.Contains("unrecognized"))
                why = L.T("В стратегии есть параметр, который эта версия winws не понимает. Обновите zapret или выберите другую стратегию.",
                          "The strategy has an option this winws version doesn't understand. Update zapret or pick another strategy.");
            else
                why = L.T("Попробуйте другую стратегию или диагностику.", "Try another strategy or run diagnostics.");
            string last = "";
            if (!string.IsNullOrEmpty(output))
            {
                var lines = output.Replace("\r", "").Split('\n').Where(l => l.Trim() != "").ToList();
                if (lines.Count > 0) last = "\n" + L.T("Сообщение winws: ", "winws says: ") + lines[lines.Count - 1].Trim();
            }
            return L.T("winws сразу завершился (код " + code + "). ", "winws exited immediately (code " + code + "). ") + why + last;
        }

        public void StopAll(bool full)
        {
            RemoveService();
            foreach (var p in WinwsProcesses())
            {
                try { p.Kill(); p.WaitForExit(3000); } catch { }
            }
            if (full) RemoveDriver();
        }

        public static void RemoveDriver()
        {
            Run("sc.exe", "stop WinDivert"); Run("sc.exe", "delete WinDivert");
            Run("sc.exe", "stop WinDivert14"); Run("sc.exe", "delete WinDivert14");
        }

        // Пути в аргументах — полные (C:\zapret\lua\…), поэтому службе не важна рабочая папка (у служб это System32).
        void InstallService(string strategy, string exe, string args)
        {
            string binPath = "\"" + exe + "\" " + args;
            IntPtr scm = OpenSCManager(null, null, 0xF003F);
            if (scm == IntPtr.Zero) throw new Exception(L.T("Нет доступа к диспетчеру служб (нужны права администратора)", "No access to the service manager (administrator rights required)"));
            try
            {
                IntPtr svc = IntPtr.Zero;
                for (int attempt = 0; attempt < 20; attempt++)
                {
                    svc = CreateService(scm, ServiceName, "zapret", 0xF01FF, 0x10, 2, 1, binPath, null, IntPtr.Zero, null, null, null);
                    if (svc != IntPtr.Zero) break;
                    int err = Marshal.GetLastWin32Error();
                    if (err != 1072) throw new Exception(L.T("Не удалось создать службу (ошибка ", "Could not create the service (error ") + err + ")");
                    Thread.Sleep(300); // служба ещё помечена на удаление
                }
                if (svc == IntPtr.Zero) throw new Exception(L.T("Старая служба ещё удаляется, попробуйте снова", "The old service is still being removed, try again"));
                CloseServiceHandle(svc);
            }
            finally { CloseServiceHandle(scm); }

            Run("sc.exe", "description zapret \"Zapret DPI bypass software\"");
            using (var k = Registry.LocalMachine.OpenSubKey(ServiceKey, true))
                if (k != null) k.SetValue("zapret-discord-youtube", strategy, RegistryValueKind.String);

            using (var sc = new ServiceController(ServiceName))
            {
                sc.Start();
                try { sc.WaitForStatus(ServiceControllerStatus.Running, TimeSpan.FromSeconds(10)); } catch { }
                Thread.Sleep(800);
                sc.Refresh();
                if (sc.Status != ServiceControllerStatus.Running)
                    throw new Exception(L.T("Служба zapret не запустилась. Попробуйте другую стратегию или диагностику.",
                        "The zapret service did not start. Try another strategy or run diagnostics."));
            }
        }

        void RemoveService()
        {
            if (!ServiceInstalled()) return;
            try
            {
                using (var sc = new ServiceController(ServiceName))
                {
                    if (sc.Status != ServiceControllerStatus.Stopped)
                    {
                        sc.Stop();
                        sc.WaitForStatus(ServiceControllerStatus.Stopped, TimeSpan.FromSeconds(10));
                    }
                }
            }
            catch { }
            Run("sc.exe", "delete zapret");
        }

        public void EnsureUserLists()
        {
            Directory.CreateDirectory(Lists);
            WriteIfMissing(Path.Combine(Lists, "ipset-exclude-user.txt"), IpsetPlaceholder + "\r\n");
            WriteIfMissing(Path.Combine(Lists, "list-general-user.txt"), "# Never leave this file empty\r\ndomain.example.abc\r\n");
            WriteIfMissing(Path.Combine(Lists, "list-exclude-user.txt"), "domain.example.abc\r\n");
        }

        static void WriteIfMissing(string f, string content)
        {
            if (!File.Exists(f)) File.WriteAllText(f, content, Utf8NoBom);
        }

        // Запускает программу и возвращает её вывод (или null). Консольные утилиты пишут в кодировке OEM (cp866 для русского).
        public static string RunOutput(string exe, string args)
        {
            try
            {
                var psi = new ProcessStartInfo(exe, args)
                {
                    UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true,
                    StandardOutputEncoding = Encoding.GetEncoding(System.Globalization.CultureInfo.CurrentCulture.TextInfo.OEMCodePage),
                };
                using (var p = Process.Start(psi))
                {
                    string s = p.StandardOutput.ReadToEnd();
                    p.WaitForExit(15000);
                    return s;
                }
            }
            catch { return null; }
        }

        public static int Run(string exe, string args)
        {
            try
            {
                var psi = new ProcessStartInfo(exe, args) { UseShellExecute = false, CreateNoWindow = true };
                using (var p = Process.Start(psi)) { p.WaitForExit(15000); return p.ExitCode; }
            }
            catch { return -1; }
        }

        // ---------- Игровой фильтр ----------

        public string GameMode = "disabled";
        public string GameTcp = "1024-65535", GameUdp = "1024-65535";
        string GameFile { get { return Path.Combine(Utils, "game_filter.enabled"); } }

        public void LoadGame()
        {
            GameMode = "disabled"; GameTcp = "1024-65535"; GameUdp = "1024-65535";
            if (!File.Exists(GameFile)) return;
            string mode = "disabled";
            foreach (string raw in File.ReadAllLines(GameFile))
            {
                string line = raw.Trim();
                int eq = line.IndexOf('=');
                string key = (eq < 0 ? line : line.Substring(0, eq)).Trim().ToLowerInvariant();
                string val = eq < 0 ? "" : line.Substring(eq + 1).Trim();
                if (key == "mode") mode = val.ToLowerInvariant();
                else if (key == "all") mode = "all";
                else if (key == "tcp") { if (val == "") mode = "tcp"; else if (ValidRange(val)) GameTcp = val; }
                else if (key == "udp") { if (val == "") mode = "udp"; else if (ValidRange(val)) GameUdp = val; }
            }
            GameMode = (mode == "all" || mode == "tcp" || mode == "udp") ? mode : "disabled";
        }

        public void SaveGame()
        {
            Directory.CreateDirectory(Utils);
            File.WriteAllText(GameFile, "mode=" + GameMode + "\r\ntcp=" + GameTcp + "\r\nudp=" + GameUdp + "\r\n", Utf8NoBom);
        }

        public static bool ValidRange(string s)
        {
            s = (s ?? "").Replace(" ", "");
            if (!Regex.IsMatch(s, @"^\d{1,5}(-\d{1,5})?(,\d{1,5}(-\d{1,5})?)*$")) return false;
            foreach (string item in s.Split(','))
            {
                string[] p = item.Split('-');
                int a = int.Parse(p[0]), b = p.Length > 1 ? int.Parse(p[1]) : a;
                if (a < 1 || b > 65535 || a > b) return false;
            }
            return true;
        }

        // ---------- YouTube WS (zapret 2.x) ----------
        // Отдельный профиль для серверов видео googlevideo.com: чинит загрузку видео ценой скорости.
        // Режимы и шаблоны берутся из service.bat (как их там описал Flowseal), если разобрать не вышло — встроенная копия из 2.0.0.

        public class WsMode { public string Name, Actions = "", Extra = ""; }

        const string WsOptionsBuiltIn = "--wf-tcp-empty=1 --ipcache-hostname=1 --lua-init=@\"..\\lua\\wssize-compensate.lua\" --lua-init=@\"..\\lua\\wssize-retry.lua\"";
        const string WsProfileBuiltIn = "--name=GooglevideoWS --filter-tcp=443 --hostlist-domains=googlevideo.com --payload=all --in-range=-s1 --lua-desync=wssize_first_retry " +
            "--lua-desync=wssize_compensate --in-range=x --lua-desync=wssize:wsize=1:scale=1 --payload=tls_client_hello %YoutubeWSActions% --new";
        static readonly WsMode[] WsModesBuiltIn = {
            new WsMode { Name = "disabled" },
            new WsMode { Name = "ws-fake", Actions = "--lua-desync=fake:blob=gz:tcp_seq=-10000:tcp_ack=-66000:ip_id=zero:repeats=5 --lua-desync=multidisorder:pos=1,midsld:ip_id=zero", Extra = "--blob=gz:0x00000000" },
            new WsMode { Name = "ws-disorder", Actions = "--lua-desync=multidisorder:pos=1,midsld-1:ip_id=zero" },
            new WsMode { Name = "ws-disorder2", Actions = "--lua-desync=multidisorder:pos=1,sld+2,midsld+2,endhost-3:ip_id=zero" },
        };
        static readonly Regex WsModeRx = new Regex("^call\\s+:youtube_ws_mode\\s+([A-Za-z][A-Za-z0-9-]*)(?:\\s+\"([^\"]*)\")?(?:\\s+\"([^\"]*)\")?\\s*$", RegexOptions.IgnoreCase);

        public string YoutubeWsFile { get { return Path.Combine(Utils, "youtube_ws.enabled"); } }

        // service.bat перечитывается, только если он изменился (окно спрашивает состояние каждые 2 секунды).
        DateTime wsStamp; bool wsHas; List<WsMode> wsModes; string wsOpt, wsProf;

        void LoadWs()
        {
            string f = Path.Combine(Root, "service.bat");
            DateTime t = DateTime.MinValue;
            try { t = File.GetLastWriteTimeUtc(f); } catch { }
            if (wsModes != null && t == wsStamp) return;
            try { wsHas = File.ReadAllText(f).IndexOf(":youtube_ws_mode", StringComparison.OrdinalIgnoreCase) >= 0; } catch { wsHas = false; }
            wsModes = ParseWsModes(f, out wsOpt, out wsProf);
            wsStamp = t;
        }

        // В этой версии zapret есть режим YouTube WS (он описан в service.bat).
        public bool HasYoutubeWs { get { LoadWs(); return wsHas; } }

        // Режимы и шаблоны из service.bat (или встроенные).
        public List<WsMode> YoutubeWsModes() { LoadWs(); return wsModes; }

        public List<WsMode> YoutubeWsModes(out string optionsTemplate, out string profileTemplate)
        {
            LoadWs();
            optionsTemplate = wsOpt; profileTemplate = wsProf;
            return wsModes;
        }

        static List<WsMode> ParseWsModes(string serviceBat, out string optionsTemplate, out string profileTemplate)
        {
            var modes = new List<WsMode>();
            optionsTemplate = null; profileTemplate = null;
            try
            {
                foreach (string raw in File.ReadAllLines(serviceBat, Encoding.UTF8))
                {
                    string line = raw.Trim();
                    var m = WsModeRx.Match(line);
                    if (m.Success) { modes.Add(new WsMode { Name = m.Groups[1].Value.ToLowerInvariant(), Actions = m.Groups[2].Value, Extra = m.Groups[3].Value }); continue; }
                    string v = SetValue(line, "YoutubeWSOptions");
                    if (v != null && optionsTemplate == null) optionsTemplate = v;
                    v = SetValue(line, "YoutubeWSProfile");
                    if (v != null && profileTemplate == null) profileTemplate = v;
                }
            }
            catch { }
            if (modes.Count == 0 || optionsTemplate == null || profileTemplate == null || optionsTemplate == "" || profileTemplate == "")
            {
                optionsTemplate = WsOptionsBuiltIn; profileTemplate = WsProfileBuiltIn;
                return WsModesBuiltIn.ToList();
            }
            return modes;
        }

        // Значение из строки вида  set "NAME=value"  (строки «if defined … set …» не подходят — у них другое начало).
        static string SetValue(string line, string name)
        {
            string head = "set \"" + name + "=";
            if (!line.StartsWith(head, StringComparison.OrdinalIgnoreCase)) return null;
            int end = line.LastIndexOf('"');
            return end <= head.Length - 1 ? null : line.Substring(head.Length, end - head.Length);
        }

        // Выбранный режим. Файла нет — ws-disorder (как у Flowseal); неизвестный режим — disabled.
        public string YoutubeWsMode
        {
            get
            {
                string req = "ws-disorder";
                try
                {
                    if (File.Exists(YoutubeWsFile))
                    {
                        req = null;
                        foreach (string l in File.ReadAllLines(YoutubeWsFile))
                        {
                            var m = Regex.Match(l.Trim(), "^mode=([a-z][a-z0-9-]*)$", RegexOptions.IgnoreCase);
                            if (m.Success) req = m.Groups[1].Value.ToLowerInvariant();
                        }
                    }
                }
                catch { }
                return YoutubeWsModes().Any(x => x.Name == req) ? req : "disabled";
            }
            set
            {
                Directory.CreateDirectory(Utils);
                File.WriteAllText(YoutubeWsFile, "mode=" + value + "\r\n", Utf8NoBom);
            }
        }

        // Что подставить вместо %YoutubeWSOptions% и %YoutubeWSProfile%. Пути к lua — полные.
        public void YoutubeWsArgs(out string options, out string profile)
        {
            options = ""; profile = "";
            if (!HasYoutubeWs) return;
            string optT, profT;
            var modes = YoutubeWsModes(out optT, out profT);
            string name = YoutubeWsMode;
            var mode = modes.FirstOrDefault(x => x.Name == name);
            if (mode == null || mode.Name == "disabled") return;
            string luaRel = "..\\lua\\";
            options = optT.Replace(luaRel, Lua + "\\");
            if (mode.Extra != "") options += " " + mode.Extra;
            profile = profT.Replace("%YoutubeWSActions%", mode.Actions).Replace(luaRel, Lua + "\\");
        }

        // ---------- IPSet ----------

        string IpsetFile { get { return Path.Combine(Lists, "ipset-all.txt"); } }
        DateTime ipsetStamp; long ipsetLen = -1; string ipsetCache;

        // loaded — по списку, none — выключен, any — все IP
        public string IpsetMode()
        {
            var fi = new FileInfo(IpsetFile);
            if (!fi.Exists) return "any";
            if (ipsetCache != null && fi.LastWriteTimeUtc == ipsetStamp && fi.Length == ipsetLen) return ipsetCache;
            string mode;
            if (fi.Length == 0) mode = "any";
            else mode = File.ReadAllText(IpsetFile).Contains(IpsetPlaceholder) ? "none" : "loaded";
            ipsetStamp = fi.LastWriteTimeUtc; ipsetLen = fi.Length; ipsetCache = mode;
            return mode;
        }

        public void SetIpset(string target)
        {
            string cur = IpsetMode();
            if (cur == target) return;
            string bak = IpsetFile + ".backup";
            if (target == "loaded")
            {
                if (!File.Exists(bak)) throw new Exception(L.T("Нет сохранённого списка — нажмите «Обновить IPSet»", "No saved list — click “Update IPSet” first"));
                File.Copy(bak, IpsetFile, true);
                File.Delete(bak);
            }
            else
            {
                if (cur == "loaded" && File.Exists(IpsetFile)) File.Copy(IpsetFile, bak, true);
                File.WriteAllText(IpsetFile, target == "none" ? IpsetPlaceholder + "\r\n" : "", Utf8NoBom);
            }
            ipsetCache = null;
        }

        // Скачивает свежий список IPSet. Режим не меняется: если IPSet сейчас «Выкл» или «Все IP» (в zapret 2.0 он по умолчанию выключен),
        // список кладётся про запас в ipset-all.txt.backup и включится, когда человек выберет «По списку».
        // true — новый список уже работает, false — лежит про запас.
        public bool UpdateIpset()
        {
            string text = Download(IpsetUrl, 20000);
            if (!LooksLikeIpList(text)) throw new Exception(L.T("Скачанный список не похож на список IP-адресов — оставлен прежний", "The downloaded list doesn't look like an IP list — the old one is kept"));
            bool active = IpsetMode() == "loaded";
            File.WriteAllText(active ? IpsetFile : IpsetFile + ".backup", text, Utf8NoBom);
            ipsetCache = null;
            return active;
        }

        static readonly Regex IpLineRx = new Regex(@"^(\d{1,3}(\.\d{1,3}){3}(/\d{1,2})?|[0-9a-fA-F:]*:[0-9a-fA-F:.]*(/\d{1,3})?)$");

        // Почти все непустые строки — адреса или подсети (IPv4 или IPv6); комментарии # не считаются.
        public static bool LooksLikeIpList(string text)
        {
            if (string.IsNullOrWhiteSpace(text)) return false;
            int ok = 0, bad = 0;
            foreach (string raw in text.Split('\n'))
            {
                string l = raw.Trim();
                if (l == "" || l.StartsWith("#")) continue;
                if (IpLineRx.IsMatch(l)) ok++; else bad++;
            }
            return ok > 0 && bad <= ok / 50;
        }

        // ---------- Fake-файлы ----------

        public List<string> FakeFiles()
        {
            if (!Directory.Exists(Bin)) return new List<string>();
            return Directory.GetFiles(Bin, "*.bin").Select(f => Path.GetFileNameWithoutExtension(f))
                .Where(n => !n.StartsWith("ACTIVE_", StringComparison.OrdinalIgnoreCase))
                .OrderBy(n => n, StringComparer.OrdinalIgnoreCase).ToList();
        }

        // Какой из fake-файлов сейчас скопирован в ACTIVE_*.bin (по хешу).
        public string CurrentFake(string active)
        {
            string a = Path.Combine(Bin, active);
            if (!File.Exists(a)) return null;
            string h = Hash(a);
            foreach (string n in FakeFiles())
                if (Hash(Path.Combine(Bin, n + ".bin")) == h) return n;
            return null;
        }

        public void SetFake(string active, string name)
        {
            File.Copy(Path.Combine(Bin, name + ".bin"), Path.Combine(Bin, active), true);
        }

        static string Hash(string f)
        {
            using (var sha = System.Security.Cryptography.SHA256.Create())
            using (var s = File.OpenRead(f))
                return BitConverter.ToString(sha.ComputeHash(s));
        }

        // ---------- Обновления ----------

        string UpdatesFlag { get { return Path.Combine(Utils, "check_updates.enabled"); } }

        public bool UpdatesEnabled
        {
            get { return File.Exists(UpdatesFlag); }
            set
            {
                if (value) { Directory.CreateDirectory(Utils); File.WriteAllText(UpdatesFlag, "ENABLED\r\n"); }
                else if (File.Exists(UpdatesFlag)) File.Delete(UpdatesFlag);
            }
        }

        public string RemoteVersion() { return Download(VersionUrl, 7000).Trim(); }

        // Последний релиз Flowseal: номер, ссылка на zip и его SHA256 из GitHub (поле digest; null — GitHub его не дал).
        public string LatestRelease(out string zipUrl) { string sha; return LatestRelease(out zipUrl, out sha); }

        public string LatestRelease(out string zipUrl, out string sha256)
        {
            var rel = Json.Obj(Download(ReleaseApi, 10000));
            string tag = Json.Str(rel, "tag_name");
            zipUrl = null; sha256 = null;
            foreach (var a in Json.Arr(rel, "assets"))
            {
                string url = Json.Str(a, "browser_download_url");
                if (url != null && url.EndsWith(".zip", StringComparison.OrdinalIgnoreCase))
                {
                    zipUrl = url;
                    sha256 = DigestSha256(Json.Str(a, "digest"));
                    break;
                }
            }
            if (tag == null || zipUrl == null) throw new Exception(L.T("Не удалось получить данные о релизе", "Could not read release info"));
            return tag.Trim();
        }

        // «sha256:abcd…» → «abcd…» (64 знака), иначе null.
        public static string DigestSha256(string digest)
        {
            var m = Regex.Match(digest ?? "", "^sha256:([0-9a-fA-F]{64})$");
            return m.Success ? m.Groups[1].Value.ToLowerInvariant() : null;
        }

        // Временная папка для скачивания — внутри папки zapret и сразу с правами «только администраторы и SYSTEM».
        // Не в %TEMP%: туда может писать любая программа, и она успела бы подменить файлы между распаковкой и копированием.
        public static string NewWorkDir(string parent)
        {
            Directory.CreateDirectory(parent);
            for (int i = 0; ; i++)
            {
                string d = Path.Combine(parent, ".zapretgui-tmp-" + Guid.NewGuid().ToString("N").Substring(0, 12));
                if (Directory.Exists(d) || File.Exists(d)) { if (i > 5) throw new Exception("tmp"); continue; }
                var sec = new System.Security.AccessControl.DirectorySecurity();
                FolderAcl.HardenRoot(sec);
                Directory.CreateDirectory(d, sec);
                return d;
            }
        }

        // Убрать временные папки скачивания, оставшиеся от прерванного обновления (выключили ПК, закрыли программу).
        // Только свои (.zapretgui-tmp-…) и только старше часа — идущее сейчас обновление не задевается.
        public void CleanupWorkDirs()
        {
            try
            {
                foreach (string d in Directory.GetDirectories(Root, ".zapretgui-tmp-*"))
                {
                    try { if ((DateTime.Now - Directory.GetCreationTime(d)).TotalHours >= 1) { Directory.Delete(d, true); Journal.Add(L.T("Убрана временная папка прерванного обновления: ", "Removed a leftover update folder: ") + Path.GetFileName(d)); } }
                    catch { }
                }
            }
            catch { }
        }

        // Скачать zip (сверив SHA256, если он известен), распаковать в work\x и вернуть папку внутри архива, где лежит service.bat.
        static string DownloadRelease(string zipUrl, string sha256, string work, bool allowUnverified)
        {
            if (sha256 == null && !allowUnverified) throw new NoChecksumException();
            string zip = Path.Combine(work, "release.zip");
            ServicePointManager.SecurityProtocol |= (SecurityProtocolType)3072;
            using (var wc = new WebClient()) { wc.Headers["User-Agent"] = "ZapretGUI"; wc.DownloadFile(zipUrl, zip); }
            if (sha256 != null && SelfUpdate.FileSha256(zip) != sha256)
                throw new Exception(L.T("Контрольная сумма скачанного zapret не совпала с той, что указана на GitHub, — установка отменена", "The checksum of the downloaded zapret does not match the one on GitHub — cancelled"));
            string ex = Path.Combine(work, "x");
            System.IO.Compression.ZipFile.ExtractToDirectory(zip, ex);
            string src = FindRootIn(ex, 3);
            if (src == null) throw new Exception(L.T("В архиве нет service.bat", "service.bat not found in the archive"));
            CheckSupported(src);
            return src;
        }

        // Понимает ли программа эту версию zapret: хотя бы одна стратегия разбирается и её winws лежит в bin.
        // Иначе (например, когда-нибудь выйдет zapret 3 с другим форматом) — не ставить, чтобы не сломать работающий обход.
        public static void CheckSupported(string dir)
        {
            var nz = new Zapret(dir);
            foreach (string s in nz.Strategies())
            {
                try
                {
                    string exe;
                    nz.BuildArgs(s, out exe);
                    if (File.Exists(Path.Combine(nz.Bin, exe))) return;
                }
                catch { }
            }
            throw new Exception(L.T("Эту версию zapret ZapretGUI пока не понимает. Сначала обновите ZapretGUI. Обход остался как был.",
                                    "ZapretGUI doesn't understand this zapret version yet. Update ZapretGUI first. The bypass is unchanged."));
        }

        // Первый запуск без zapret (или восстановление пропавших файлов): скачать последний релиз Flowseal в папку dir.
        // Уже лежащие в папке файлы не перезаписываются.
        // allowUnverified — человек согласился ставить без контрольной суммы (GitHub её не дал).
        public static void InstallFresh(string dir, bool allowUnverified = false)
        {
            string url, sha;
            new Zapret(dir).LatestRelease(out url, out sha);
            string work = NewWorkDir(dir);
            try
            {
                string src = DownloadRelease(url, sha, work, allowUnverified);
                foreach (string f in Directory.GetFiles(src, "*", SearchOption.AllDirectories))
                {
                    string rel = f.Substring(src.Length).TrimStart('\\');
                    string dst = Path.Combine(dir, rel);
                    Directory.CreateDirectory(Path.GetDirectoryName(dst));
                    if (!File.Exists(dst)) File.Copy(f, dst);   // ничего уже лежащего в папке не перезаписываем
                }
            }
            finally { try { Directory.Delete(work, true); } catch { } }
        }

        // Скачанный и проверенный релиз zapret, готовый к установке.
        public class UpdatePackage
        {
            public string Work, Src;   // временная папка и папка внутри неё, где лежит service.bat
            public void Delete() { try { Directory.Delete(Work, true); } catch { } }
        }

        // Скачать и проверить релиз. Сам zapret не меняется, поэтому обход в это время может работать.
        public UpdatePackage PrepareUpdate(string zipUrl, string sha256, bool allowUnverified)
        {
            var p = new UpdatePackage { Work = NewWorkDir(Root) };
            try { p.Src = DownloadRelease(zipUrl, sha256, p.Work, allowUnverified); return p; }
            catch { p.Delete(); throw; }
        }

        // Раскладывает файлы релиза поверх текущей папки. Списки, настройки и активные fake-файлы пользователя не трогает.
        // Обход перед вызовом должен быть остановлен. Если что-то не получилось — возвращает всё как было и бросает исключение.
        // Возвращает перенесённые свои стратегии (если формат zapret сменился).
        public List<string> ApplyUpdate(UpdatePackage p)
        {
            string src = p.Src, backup = Path.Combine(p.Work, "backup");
            var movedCustom = new List<string>();
            bool toV2 = !IsV2 && File.Exists(Path.Combine(src, @"bin\winws2.exe"));

            // service.bat (в нём номер версии) — последним: если выключат ПК посреди копирования, программа снова предложит обновиться
            var rels = Directory.GetFiles(src, "*", SearchOption.AllDirectories).Select(f => f.Substring(src.Length).TrimStart('\\'))
                .Where(rel => !IsUserFile(rel)).OrderBy(rel => rel.Equals("service.bat", StringComparison.OrdinalIgnoreCase) ? 1 : 0).ToList();

            // сначала копии всех файлов, которые будут заменены; пока ничего не меняется
            foreach (string rel in rels)
            {
                string cur = Path.Combine(Root, rel), b = Path.Combine(backup, rel);
                if (!File.Exists(cur)) continue;
                Directory.CreateDirectory(Path.GetDirectoryName(b));
                File.Copy(cur, b, true);
            }

            var moved = new List<KeyValuePair<string, string>>();   // стратегии: откуда → куда
            var touched = new List<string>();
            try
            {
                // стратегии, которых больше нет в релизе, не удаляем, а переносим в old-strategies\v<старая версия>
                var newBats = new HashSet<string>(Directory.GetFiles(src, "*.bat").Select(f => Path.GetFileName(f)), StringComparer.OrdinalIgnoreCase);
                string oldVer = LocalVersion;
                string archive = Path.Combine(Root, "old-strategies", "v" + (oldVer == "" ? "unknown" : oldVer));
                foreach (string f in Directory.GetFiles(Root, "*.bat"))
                {
                    string fn = Path.GetFileName(f);
                    if (fn.StartsWith("service", StringComparison.OrdinalIgnoreCase) || newBats.Contains(fn)) continue;
                    bool custom = false;
                    try { custom = File.ReadAllText(f).Contains(":: ZapretGUI-custom"); } catch { }
                    if (!custom && !fn.StartsWith("general", StringComparison.OrdinalIgnoreCase)) continue;   // чужие .bat не трогаем
                    // свои стратегии (созданные в программе) остаются на месте — кроме перехода на zapret 2:
                    // там другой формат (winws2, --lua-desync), и старые свои стратегии уже не запустятся
                    if (custom && !toV2) continue;
                    string dst = custom ? archive + "-custom" : archive;
                    Directory.CreateDirectory(dst);
                    string to = FreeName(dst, fn);
                    File.Move(f, to);
                    moved.Add(new KeyValuePair<string, string>(f, to));
                    if (custom) movedCustom.Add(Path.GetFileNameWithoutExtension(fn));
                }

                foreach (string rel in rels)
                {
                    string target = Path.Combine(Root, rel);
                    Directory.CreateDirectory(Path.GetDirectoryName(target));
                    touched.Add(rel);
                    CopyFile(Path.Combine(src, rel), target);
                }
            }
            catch (Exception ex)
            {
                var left = UndoUpdate(backup, touched, moved);
                if (left.Count == 0)
                    throw new Exception(ex.Message + L.T("\n\nПрежняя версия zapret возвращена.", "\n\nThe previous zapret version is restored."));
                // вернулось не всё — копии прежних файлов не удалять вместе с временной папкой
                string kept = Path.Combine(Root, "update-backup-" + DateTime.Now.ToString("yyyyMMdd-HHmmss"));
                try { Directory.Move(backup, kept); } catch { kept = "?"; }
                throw new Exception(ex.Message + L.T("\n\nНе удалось вернуть файлы: ", "\n\nCould not restore: ") + string.Join(", ", left) +
                    L.T("\nПрежние файлы лежат в папке ", "\nThe previous files are in ") + kept);
            }
            finally
            {
                ipsetCache = null;
                wsModes = null;
            }
            return movedCustom;
        }

        // Файл релиза, который не должен заменить своё у пользователя: списки, IPSet, активные fake-файлы, включённые настройки (utils\*.enabled).
        bool IsUserFile(string rel)
        {
            string dir = Path.GetDirectoryName(rel).ToLowerInvariant(), name = Path.GetFileName(rel).ToLowerInvariant();
            if (dir == "utils" && name.EndsWith(".enabled")) return true;   // и новые из релиза не включаем
            bool own = dir == "lists" && (name.EndsWith("-user.txt") || name == "ipset-all.txt" || name == "ipset-all.txt.backup") ||
                       dir == "bin" && name.StartsWith("active_") && name.EndsWith(".bin");
            return own && File.Exists(Path.Combine(Root, rel));
        }

        // Вернуть папку zapret, какой она была до обновления. Возвращает файлы, которые вернуть не удалось.
        List<string> UndoUpdate(string backup, List<string> touched, List<KeyValuePair<string, string>> moved)
        {
            var left = new List<string>();
            foreach (string rel in touched)
            {
                string cur = Path.Combine(Root, rel), b = Path.Combine(backup, rel);
                try
                {
                    if (!File.Exists(b)) { if (File.Exists(cur)) File.Delete(cur); }   // файла до обновления не было
                    else
                    {
                        string was = SelfUpdate.FileSha256(b);
                        if (was == null || SelfUpdate.FileSha256(cur) != was) CopyFile(b, cur);
                    }
                }
                catch { left.Add(rel); }
            }
            foreach (var m in moved)
                try { File.Move(m.Value, m.Key); } catch { left.Add(Path.GetFileName(m.Key)); }
            return left;
        }
        // Путь в папке dir, не занятый другим файлом: «name.bat», «name (2).bat», «name (3).bat»…
        static string FreeName(string dir, string fileName)
        {
            string target = Path.Combine(dir, fileName);
            string stem = Path.GetFileNameWithoutExtension(fileName), ext = Path.GetExtension(fileName);
            for (int n = 2; File.Exists(target); n++) target = Path.Combine(dir, stem + " (" + n + ")" + ext);
            return target;
        }

        static IEnumerable<string> FilesIn(string dir, string pattern)
        {
            return Directory.Exists(dir) ? Directory.GetFiles(dir, pattern) : new string[0];
        }

        static string FindRootIn(string dir, int depth)
        {
            if (File.Exists(Path.Combine(dir, "service.bat"))) return dir;
            if (depth == 0) return null;
            foreach (string d in Directory.GetDirectories(dir))
            {
                string r = FindRootIn(d, depth - 1);
                if (r != null) return r;
            }
            return null;
        }

        // Копирование с ожиданием: только что остановленный winws или антивирус может ещё держать файл.
        static void CopyFile(string src, string dst)
        {
            for (int attempt = 0; ; attempt++)
            {
                try { File.Copy(src, dst, true); return; }
                catch (Exception ex)
                {
                    if (!(ex is IOException || ex is UnauthorizedAccessException)) throw;
                    if (attempt >= 10) throw new Exception(L.T("Файл занят: ", "File is in use: ") + dst);
                    Thread.Sleep(500);
                }
            }
        }
        internal static string Download(string url, int timeout)
        {
            ServicePointManager.SecurityProtocol |= (SecurityProtocolType)3072; // TLS 1.2
            var req = (HttpWebRequest)WebRequest.Create(url);
            req.Timeout = timeout;
            req.ReadWriteTimeout = timeout;
            req.UserAgent = "ZapretGUI";
            req.Headers["Cache-Control"] = "no-cache";
            using (var resp = req.GetResponse())
            using (var r = new StreamReader(resp.GetResponseStream(), Encoding.UTF8))
                return r.ReadToEnd();
        }

        // ---------- WinAPI ----------

        [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
        static extern IntPtr OpenSCManager(string machine, string db, uint access);

        [DllImport("advapi32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
        static extern IntPtr CreateService(IntPtr scm, string name, string display, uint access, uint type,
            uint start, uint error, string path, string group, IntPtr tag, string deps, string user, string pwd);

        [DllImport("advapi32.dll", SetLastError = true)]
        static extern bool CloseServiceHandle(IntPtr h);
    }
}
