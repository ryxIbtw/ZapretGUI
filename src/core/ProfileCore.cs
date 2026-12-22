// Профили настроек: стратегия, игровой фильтр, IPSet и режим YouTube WS под одним именем.
using System;
using System.Collections.Generic;
using System.Linq;

namespace ZapretGui
{
    class Profile
    {
        public string Name, Strategy, Game, Ipset;
        public string Ws = "";   // режим YouTube WS; пусто — профиль сохранён старой версией, режим не трогать

        public static string Clean(string s) { return (s ?? "").Replace("|", " ").Replace(";", " "); }

        // В настройках режим WS лежит отдельно (ProfilesWs): прошлые версии программы понимают только четыре поля в Profiles.
        public static List<Profile> Load(string main, string ws)
        {
            var modes = new Dictionary<string, string>();
            foreach (string part in ws.Split(new[] { ';' }, StringSplitOptions.RemoveEmptyEntries))
            {
                var p = part.Split('|');
                if (p.Length == 2) modes[p[0]] = p[1];
            }
            var res = new List<Profile>();
            foreach (string part in main.Split(new[] { ';' }, StringSplitOptions.RemoveEmptyEntries))
            {
                var p = part.Split('|');
                if (p.Length != 4) continue;
                string mode;
                res.Add(new Profile { Name = p[0], Strategy = p[1], Game = p[2], Ipset = p[3], Ws = modes.TryGetValue(p[0], out mode) ? mode : "" });
            }
            return res;
        }

        public static string SaveMain(IEnumerable<Profile> list)
        {
            return string.Join(";", list.Select(p => Clean(p.Name) + "|" + Clean(p.Strategy) + "|" + p.Game + "|" + p.Ipset));
        }

        public static string SaveWs(IEnumerable<Profile> list)
        {
            return string.Join(";", list.Where(p => p.Ws != "").Select(p => Clean(p.Name) + "|" + Clean(p.Ws)));
        }

        // Строка файла профилей: имя|стратегия|игровой фильтр|ipset и, если известен, |режим WS.
        public string ToLine()
        {
            return Clean(Name) + "|" + Clean(Strategy) + "|" + Game + "|" + Ipset + (Ws != "" ? "|" + Clean(Ws) : "");
        }

        // null — строка не похожа на профиль.
        public static Profile FromLine(string line)
        {
            var p = line.Split('|');
            if (line.StartsWith("#") || p.Length != 4 && p.Length != 5 || p[0].Trim() == "" || p[0].Length > 60) return null;
            if (Array.IndexOf(new[] { "disabled", "all", "tcp", "udp" }, p[2]) < 0 || Array.IndexOf(new[] { "any", "none", "loaded" }, p[3].Trim()) < 0) return null;
            return new Profile { Name = Clean(p[0].Trim()), Strategy = p[1].Trim(), Game = p[2], Ipset = p[3].Trim(), Ws = p.Length == 5 ? Clean(p[4].Trim()) : "" };
        }
    }
}
