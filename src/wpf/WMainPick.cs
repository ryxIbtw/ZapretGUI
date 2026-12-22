// Подбор стратегии: запуск проверок, окно результатов, применение выбранной.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Threading;
using System.Windows;
using System.Windows.Media;
using System.Windows.Threading;
using Microsoft.Win32;
using WF = System.Windows.Forms;

namespace ZapretGui
{
    partial class MainWindow
    {
        // ---------- Автоподбор стратегии ----------

        void AutoPick() { AutoPick(null); }

        void AutoPick(List<string> preselect)
        {
            if (busy) return;
            strategies = z.Strategies();
            if (strategies.Count == 0) { Toast(L.T("Не найдено ни одной стратегии (.bat)", "No strategies (.bat) found"), true); return; }
            if (!FlowTest.CurlAvailable &&
                AskW.Show(this, L.T("В Windows нет curl.exe (бывает на старых Windows 10). Подбор пройдёт упрощённо: по одной проверке HTTPS на сайт вместо трёх (HTTP, TLS 1.2, TLS 1.3). Режим DPI будет недоступен.\n\nПродолжить?",
                        "Windows has no curl.exe (happens on older Windows 10). The test will be simplified: one HTTPS check per site instead of three (HTTP, TLS 1.2, TLS 1.3). DPI mode won't be available.\n\nContinue?"),
                    L.T("Подбор стратегии", "Find a strategy"), MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes) return;
            // VPN в режиме TUN пропускает сайты в обход zapret — тогда «работают» все стратегии, и подбор бесполезен
            string tun = Diag.TunnelVpn();
            string fakeIp = Diag.FakeIp();
            if (fakeIp != null)
            {
                // подставные адреса: исключения по программам не помогают — предупреждать всегда
                if (AskW.Show(this, L.T("VPN подменяет адреса сайтов (fake-ip): ", "The VPN fakes site addresses (fake-ip): ") + fakeIp +
                        L.T(".\n\nВ этом режиме проверки идут через VPN даже у программ из исключений, поэтому подбор покажет, что работают все стратегии.\n\n",
                            ".\n\nIn this mode checks go through the VPN even for excluded apps, so the test will show that every strategy works.\n\n") +
                        L.T(Diag.FakeIpHelp, Diag.FakeIpHelpEn) + L.T("\n\nПродолжить всё равно?", "\n\nContinue anyway?"),
                        L.T("Подбор стратегии", "Find a strategy"), MessageBoxButton.YesNo, MessageBoxImage.Warning) != MessageBoxResult.Yes) return;
            }
            else if (tun != null && !Diag.TunnelAccepted(tun))
            {
                int c = AskW.Choose(this, L.T("Сейчас работает VPN или прокси в режиме TUN: ", "A VPN or proxy in TUN mode is running: ") + tun +
                    L.T(".\n\nПодбор проверяет сайты из ZapretGUI.exe и curl.exe. Если VPN пропускает их через себя, «работают» все стратегии и результат неверный.\n\n" +
                        "Добавьте ZapretGUI.exe и curl.exe в исключения VPN (как браузер) или выключите VPN на время подбора.",
                        ".\n\nThe test checks sites from ZapretGUI.exe and curl.exe. If the VPN routes them, every strategy “works” and the result is wrong.\n\n" +
                        "Exclude ZapretGUI.exe and curl.exe in the VPN (like your browser) or turn the VPN off while testing."),
                    L.T("Подбор стратегии", "Find a strategy"), MessageBoxImage.Warning,
                    L.T("Отмена", "Cancel"), L.T("Исключения настроены, не спрашивать", "Exclusions are set, don't ask"), L.T("Продолжить", "Continue"));
                if (c <= 0) return;
                if (c == 1) { Diag.AcceptTunnel(tun); Journal.Add(L.T("VPN «", "VPN “") + tun + L.T("»: исключения настроены, предупреждение отключено", "”: exclusions set, warning off")); }
            }
            FlowTest.RestoreLeftoverIpset(z);   // прошлый тест DPI прервался — вернуть IPSet
            var targets = FlowTest.LoadTargets(z);
            var setup = new PickSetupW(this, strategies, targets.Count, FlowTest.TargetsFromFile(z), preselect, QuickList(), () => EditTargets());
            setup.ShowDialog();
            if (setup.Mode == null) return;
            // Подбор идёт в окне теста самого Flowseal (как «Run Tests» в service.bat), результат берётся из его отчёта.
            // Встроенный подбор — если теста нет (старый zapret) или нет curl.exe (тест Flowseal без него не работает).
            if (File.Exists(FlowTest.FlowsealScript(z)) && FlowTest.CurlAvailable) { RunFlowsealPick(setup.Selected, setup.Mode); return; }
            // без curl.exe режим DPI невозможен — тогда обычный (упрощённый)
            RunPick(setup.Selected, setup.Mode == "dpi" && !FlowTest.CurlAvailable ? "std" : setup.Mode, FlowTest.LoadTargets(z), false);
        }

        // ---------- подбор тестом Flowseal ----------

        string flowReport;   // отчёт теста Flowseal — показывается вместо своего

        // каким способом шёл подбор — для журнала
        string PickKind { get { return flowReport != null ? L.T(" (тест Flowseal)", " (Flowseal's test)") : L.T(" (встроенный подбор)", " (built-in test)"); } }

        void RunFlowsealPick(List<string> list, string testMode)
        {
            bool wasActive = Active;
            string prev = selected;
            busy = true; picking = true; cancelPick = false; expectRunning = false; pickProgress = 0;
            pickWasActive = wasActive; pickPrev = prev;
            pickDone.Reset();
            busyText = L.T("Подбор в окне Flowseal…", "Testing in the Flowseal window…");
            pickName = L.T("тест zapret от Flowseal, " + list.Count + " шт.", "Flowseal's zapret test, " + list.Count + " strategies");
            UpdateUi();
            Journal.Add(L.T("Подбор стратегии начат в тесте Flowseal: ", "Strategy test started in Flowseal's test: ") + list.Count + L.T(" шт., режим ", " strategies, mode ") +
                (testMode == "dpi" ? "DPI" : L.T("обычный", "standard")));
            var answers = FlowTest.FlowsealAnswers(z.Strategies(), list, testMode);

            ThreadPool.QueueUserWorkItem(delegate
            {
                var results = new List<PickResult>();
                Exception err = null;
                string report = null, work = null;
                Process proc = null;
                try
                {
                    // тест Flowseal не запускается, если установлена служба zapret, и сам включает стратегии — обход и службу выключаем
                    z.StopAll(false);
                    var before = FlowTest.ReportFiles(z);
                    work = Zapret.NewWorkDir(z.Root);
                    string wrapper = FlowTest.WriteFlowsealWrapper(z, work, answers);
                    proc = Process.Start(new ProcessStartInfo("powershell.exe", "-NoProfile -ExecutionPolicy Bypass -File \"" + wrapper + "\"") { UseShellExecute = true, WorkingDirectory = z.Utils });
                    // ход подбора: тест запускает каждую стратегию заново — считаем, сколько разных winws2 он уже запустил
                    var seen = new HashSet<int>();
                    while (true)
                    {
                        if (cancelPick) { try { if (!proc.HasExited) proc.Kill(); } catch { } break; }
                        report = FlowTest.NewFlowsealReport(z, before);
                        if (report != null) break;
                        if (proc.HasExited) break;
                        foreach (var w in Zapret.WinwsProcesses()) { try { seen.Add(w.Id); } catch { } }
                        int n = Math.Min(seen.Count, list.Count);
                        double p = n == 0 ? 0 : Math.Min(0.97, (n - 0.5) / list.Count);
                        Post(() =>
                        {
                            pickProgress = p;
                            if (n > 0 && !cancelPick) busyText = L.T("Подбор в окне Flowseal: ", "Flowseal test: ") + n + " / " + list.Count;
                            UpdateUi();
                        });
                        Thread.Sleep(1000);
                    }
                    if (report != null)
                    {
                        // после отчёта тест сам гасит свою стратегию и возвращает IPSet (режим DPI) —
                        // дождаться, пока он уберёт свой флаг ipset_switched.flag или закроется, и только потом
                        // включать обход и возвращать IPSet самим (как запасной вариант), чтобы не делать это одновременно
                        for (int i = 0; i < 20; i++)
                        {
                            Thread.Sleep(1000);
                            if (proc.HasExited) break;
                            if (i >= 2 && !FlowTest.IpsetSwitchedFlag(z) && Zapret.WinwsProcesses().Length == 0) break;
                        }
                        results = FlowTest.ParseFlowsealReport(File.ReadAllText(report), list, testMode);
                    }
                    else if (!cancelPick)
                        err = new Exception(L.T("Окно теста Flowseal закрылось без отчёта — подбор не завершён", "The Flowseal test window closed without a report — the test didn't finish"));
                    z.StopAll(false);                   // выбор — за пользователем, до него обход выключен
                    FlowTest.RestoreLeftoverIpset(z);   // тест прервали посреди режима DPI — вернуть IPSet
                }
                catch (Exception ex) { err = ex; }
                finally
                {
                    if (work != null) try { Directory.Delete(work, true); } catch { }
                    pickDone.Set();
                }

                Post(() =>
                {
                    busy = false; picking = false; pickName = null;
                    RefreshState();
                    if (err != null) Toast(err.Message, true);
                    flowReport = report;
                    try { ShowPickResults(results, cancelPick || report == null, wasActive, prev); }
                    finally { flowReport = null; }
                });
            });
        }

        // unattended — подбор по расписанию: без окон, лучшая применяется сама, если она лучше текущей.
        void RunPick(List<string> list, string testMode, List<TestTarget> targets, bool unattended)
        {
            bool wasActive = Active;
            string prev = selected;
            busy = true; picking = true; cancelPick = false; expectRunning = false; pickProgress = 0;
            pickWasActive = wasActive; pickPrev = prev;
            pickDone.Reset();
            busyText = L.T("Подбор…", "Testing…");
            UpdateUi();
            Journal.Add(L.T("Подбор стратегии начат: ", "Strategy test started: ") + list.Count + L.T(" шт., режим ", " strategies, mode ") +
                (testMode == "dpi" ? "DPI" : L.T("обычный", "standard")));

            ThreadPool.QueueUserWorkItem(delegate
            {
                var results = new List<PickResult>();
                Exception err = null;
                bool ipsetSwitched = false;
                string payload = null;
                List<DpiTarget> dpiTargets = null;
                try
                {
                    try
                    {
                    if (testMode == "dpi")
                    {
                        Post(() => { busyText = L.T("Загрузка списка серверов…", "Loading the server list…"); UpdateUi(); });
                        dpiTargets = FlowTest.LoadDpiSuite();
                        if (dpiTargets.Count == 0) throw new Exception(L.T("Не удалось скачать список серверов для проверки DPI", "Could not download the server list for the DPI check"));
                        payload = FlowTest.MakePayload();
                        ipsetSwitched = FlowTest.SwitchIpsetToAny(z);
                    }
                    for (int i = 0; i < list.Count && !cancelPick; i++)
                    {
                        int idx = i; string name = list[i];
                        Post(() =>
                        {
                            if (!cancelPick) busyText = L.T("Подбор ", "Testing ") + (idx + 1) + " / " + list.Count;
                            pickName = name;
                            pickProgress = idx / (double)list.Count;
                            UpdateUi();
                        });
                        var res = new PickResult { Name = name, Mode = testMode };
                        // Start сам ждёт, пока winws поднимется. Не поднялся — ещё раз через 2 с (прошлый winws мог не успеть отпустить драйвер),
                        // и если снова нет — причина в журнал, чтобы «не запустилась» было объяснимо.
                        try { z.Start(name, false); }
                        catch
                        {
                            Thread.Sleep(2000);
                            try { z.Start(name, false); }
                            catch (Exception ex2) { res.Failed = true; Journal.Add(L.T("Подбор: «", "Test: “") + name + L.T("» не запустилась — ", "” did not start — ") + ex2.Message); }
                        }
                        if (!res.Failed)
                        {
                            if (testMode == "dpi") FlowTest.RunDpi(res, dpiTargets, payload, () => cancelPick);
                            else
                            {
                                FlowTest.RunStandard(res, targets, () => cancelPick);
                                // скорость решает только среди равных по проверкам и только если разница заметная (PickResult.Rank)
                                if (res.Ok > 0 && !cancelPick) res.SpeedKBps = NetCheck.SpeedSample(() => cancelPick);
                            }
                        }
                        if (cancelPick && !res.Failed) break;   // недопроверенную не показываем
                        results.Add(res);
                    }
                    z.StopAll(false);   // выбор — за пользователем, до него обход выключен
                    }
                    catch (Exception ex) { err = ex; }
                }
                finally
                {
                    if (ipsetSwitched) FlowTest.RestoreIpset(z);
                    if (payload != null) try { File.Delete(payload); } catch { }
                    pickDone.Set();
                }

                Post(() =>
                {
                    busy = false; picking = false; pickName = null;
                    RefreshState();
                    if (err != null) Toast(err.Message, true);
                    if (unattended) FinishScheduledPick(results, cancelPick, wasActive, prev);
                    else ShowPickResults(results, cancelPick, wasActive, prev);
                });
            });
        }

        // Пинг 0 мс до YouTube и Google хотя бы в половине проверенных стратегий — отвечал VPN (подставные адреса), а не сайты.
        internal static bool PickedThroughVpn(List<PickResult> results)
        {
            var tested = results.Where(r => !r.Failed && r.Details != null && r.Details.Count > 0).ToList();
            if (tested.Count == 0) return false;
            int zero = tested.Count(r => r.Details.Count(l => (l.Contains("YouTube") || l.Contains("Google")) && l.Contains("Ping: 0 ms")) >= 2);
            return zero * 2 >= tested.Count;
        }

        // Порядок результатов. Подбор тестом Flowseal — первой его «Best strategy» из отчёта (её же он пишет в консоли),
        // иначе — по правилам программы (текущая остаётся первой среди равных).
        List<PickResult> RankResults(List<PickResult> results, string prev)
        {
            var ranked = PickResult.Rank(results, prev);
            if (flowReport == null) return ranked;
            string best = null;
            try { best = FlowTest.FlowsealBest(File.ReadAllText(flowReport)); } catch { }
            return FlowTest.PutFirst(ranked, best);
        }

        void ShowPickResults(List<PickResult> results, bool partial, bool wasActive, string prev)
        {
            // окно спрятано в трей — подбор шёл в фоне: вернуть обход как был, а результаты показать, когда откроют окно
            if (!IsVisible && results.Count > 0)
            {
                if (!partial) PickHistory.Save(results);
                var rk = RankResults(results, prev);
                var bst = rk.FirstOrDefault(r => r.Works);
                if (flowReport == null) FlowTest.SaveReport(z, results, bst);   // подбор тестом Flowseal — его отчёт уже есть
                Journal.Add(L.T("Подбор завершён в фоне", "Strategy test finished in the background") + PickKind + (bst != null ? L.T(", лучшая — ", ", best — ") + bst.Name : L.T(", рабочих нет", ", none worked")));
                RestoreAfterPick(wasActive, prev);
                pendingPickResults = true;
                Balloon(L.T("Подбор закончен", "Strategy test finished"),
                    bst != null ? L.T("Лучшая — " + bst.Name + ". Откройте программу, чтобы применить.", "Best — " + bst.Name + ". Open the app to apply it.")
                                : L.T("Рабочая стратегия не найдена.", "No working strategy found."), WF.ToolTipIcon.Info);
                return;
            }
            var past = PickHistory.Load();
            if (!partial && results.Count > 0) PickHistory.Save(results);
            var ranked = RankResults(results, prev);
            var best = ranked.FirstOrDefault(r => r.Works);
            // отчёт в utils\test results — как у Flowseal
            string report = flowReport ?? (results.Count > 0 ? FlowTest.SaveReport(z, results, best) : null);
            Journal.Add((partial ? L.T("Подбор отменён", "Strategy test cancelled") : L.T("Подбор завершён", "Strategy test finished")) + PickKind +
                L.T(": проверено ", ": tested ") + results.Count +
                (best != null ? L.T(", лучшая — ", ", best — ") + best.Name + L.T(" (успешно ", " (passed ") + best.Ok + "/" + best.Total + ")"
                              : L.T(", рабочих нет", ", none worked")) +
                (report != null ? L.T(" · отчёт: ", " · report: ") + report : ""));
            if (best == null)
            {
                Toast(partial ? L.T("Подбор отменён", "Testing cancelled")
                              : L.T("Рабочая стратегия не найдена — запустите диагностику", "No working strategy found — run diagnostics"), !partial);
                RestoreAfterPick(wasActive, prev);
                return;
            }
            ShowFromTray();
            // проверки шли через VPN? (VPN включили во время подбора или исключения не сработали) — признак: пинг 0 мс до YouTube и Google
            if (PickedThroughVpn(results))
            {
                Journal.Add(L.T("Подбор: похоже, проверки шли через VPN (пинг 0 мс до YouTube и Google) — результат может быть неверным", "Test: checks seem to have gone through a VPN (0 ms ping to YouTube and Google) — the result may be wrong"));
                AskW.Show(this, L.T("Похоже, проверки шли через VPN: пинг до YouTube и Google — 0 мс, так отвечает сам VPN, а не сайт.\n\nТогда почти все стратегии выглядят рабочими, и выбирать по этому результату не стоит. Выключите VPN (или режим TUN) и запустите подбор ещё раз.",
                        "Checks seem to have gone through a VPN: the ping to YouTube and Google is 0 ms — that's the VPN answering, not the site.\n\nThen almost every strategy looks fine, so don't pick by this result. Turn the VPN (or TUN mode) off and run the test again."),
                    L.T("Подбор стратегии", "Find a strategy"), MessageBoxButton.OK, MessageBoxImage.Warning);
            }
            var w = new PickW(this, ranked, partial, past, null, report);
            w.ShowDialog();
            string chosen = w.Chosen;
            if (chosen == null) { RestoreAfterPick(wasActive, prev); return; }

            selected = chosen;
            Prefs.Set("Strategy", chosen);
            Start();   // после запуска плашки YouTube/Discord проверятся сами
            Toast(L.T("Применена стратегия «" + chosen + "»", "Applied strategy “" + chosen + "”"));
        }

        void ShowLastPick()
        {
            if (busy) return;
            var runs = PickHistory.Load();
            if (runs.Count == 0) { Toast(L.T("Подбор ещё не запускался", "No strategy test has been run yet")); return; }
            var last = runs[runs.Count - 1];
            runs.RemoveAt(runs.Count - 1);
            var w = new PickW(this, PickResult.Rank(last.Results), false, runs, L.T("Прошлый подбор · ", "Last test · ") + last.When.ToString("dd.MM.yyyy HH:mm"), null);
            w.ShowDialog();
            string chosen = w.Chosen;
            if (chosen == null || !z.Strategies().Contains(chosen)) return;
            selected = chosen;
            Prefs.Set("Strategy", chosen);
            Start();
        }

        void RestoreAfterPick(bool wasActive, string prev, Func<Exception, bool> fail = null)
        {
            if (!wasActive) return;
            selected = prev;
            Start(fail);
        }
    }
}
