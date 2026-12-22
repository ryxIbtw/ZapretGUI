// Сторож: когда перезапускать обход, а когда остановиться. Только решение — сам перезапуск делает окно (WMainLogic.cs).
using System;
using System.Collections.Generic;

namespace ZapretGui
{
    enum WatchStep { None, Restart, GiveUp }

    class RestartGuard
    {
        public const int MaxTries = 3;       // не больше 3 перезапусков…
        public const int WindowMin = 5;      // …за 5 минут
        public const int PauseSec = 10;      // после неудачного запуска подождать, а не пробовать сразу

        public bool Expected;                // обход должен работать: если его нет — это сбой
        readonly List<DateTime> tries = new List<DateTime>();
        DateTime failedAt = DateTime.MinValue;

        public int Count { get { return tries.Count; } }

        // Обход не работает — что делать сейчас.
        public WatchStep Next(DateTime now)
        {
            if (!Expected || (now - failedAt).TotalSeconds < PauseSec) return WatchStep.None;
            tries.RemoveAll(t => (now - t).TotalMinutes > WindowMin);
            if (tries.Count >= MaxTries) { Expected = false; return WatchStep.GiveUp; }
            tries.Add(now);
            return WatchStep.Restart;
        }

        // Перезапуск не удался: обход всё ещё должен работать, поэтому попытки продолжаются.
        public void RestartFailed(DateTime now)
        {
            Expected = true;
            failedAt = now;
        }
    }
}
