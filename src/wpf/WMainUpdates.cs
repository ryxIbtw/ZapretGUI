// Обновления: проверка, обновление zapret и самой программы, перезапуск.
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
        // ---------- Обновления ----------

        void CheckUpdates()
        {
            string local = z.LocalVersion;
            ThreadPool.QueueUserWorkItem(delegate
            {
                string remote = null;
                try { remote = z.RemoteVersion(); } catch { }
                if (!string.IsNullOrEmpty(remote) && remote != local) Post(() => { newVersion = remote; UpdateUi(); OnUpdatesFound(); });

                Version gui = null;
                try { string url, sha; gui = SelfUpdate.Latest(out url, out sha); } catch { }
                if (gui != null && gui > SelfUpdate.Current)
                    Post(() =>
                    {
                        newGui = gui.ToString(3);
                        UpdateUi();
                        OnUpdatesFound();   // баннер на панели или тихое автообновление
                    });
            });
        }

        void ShowUpdatesMenu()
        {
            if (busy) return;
            var m = WMenu.Create();
            WMenu.Add(m, L.T("Обновить zapret", "Update zapret") + (newVersion != null ? "  →  v" + newVersion : "  (v" + z.LocalVersion + ")"), false, UpdateZapret);
            WMenu.Add(m, L.T("Обновить ZapretGUI", "Update ZapretGUI") + (newGui != null ? "  →  v" + newGui : "  (v" + SelfUpdate.Current.ToString(3) + ")"), false, UpdateGui);
            WMenu.Sep(m);
            WMenu.Add(m, L.T("Проверять обновления при запуске", "Check for updates on start"), z.UpdatesEnabled, () =>
            {
                try { z.UpdatesEnabled = !z.UpdatesEnabled; } catch (Exception ex) { Toast(ex.Message, true); return; }
                Toast(z.UpdatesEnabled ? L.T("Обновления будут проверяться при запуске", "Updates will be checked on start")
                                       : L.T("Проверка обновлений при запуске выключена", "Update check on start is off"));
            });
            WMenu.ShowBelowRight(m, rowUpdate);
        }

        void UpdateGui()
        {
            if (busy) return;
            hint.Foreground = W.Muted;
            hint.Text = L.T("Проверяю обновления ZapretGUI…", "Checking for ZapretGUI updates…");
            ThreadPool.QueueUserWorkItem(delegate
            {
                Version latest = null; string url = null, sha = null; Exception err = null;
                try { latest = SelfUpdate.Latest(out url, out sha); } catch (Exception ex) { err = ex; }
                Post(() =>
                {
                    hint.Text = "";
                    if (err != null)
                    {
                        var we = err as System.Net.WebException;
                        var resp = we == null ? null : we.Response as System.Net.HttpWebResponse;
                        Toast(resp != null && resp.StatusCode == System.Net.HttpStatusCode.NotFound
                            ? L.T("Релизы ZapretGUI на GitHub сейчас недоступны", "ZapretGUI releases on GitHub are not available right now")
                            : L.T("Не удалось проверить обновления ZapretGUI: ", "ZapretGUI update check failed: ") + err.Message, true);
                        return;
                    }
                    string cur = SelfUpdate.Current.ToString(3);
                    if (latest <= SelfUpdate.Current) { newGui = null; UpdateUi(); Toast(L.T("Установлена последняя версия ZapretGUI v", "Latest ZapretGUI installed: v") + cur); return; }
                    newGui = latest.ToString(3);
                    UpdateUi();
                    if (AskW.Show(this,
                        L.T("Обновить ZapretGUI с v" + cur + " до v" + newGui + "?\n\nПрограмма перезапустится. Обход продолжит работать, настройки сохранятся.",
                            "Update ZapretGUI from v" + cur + " to v" + newGui + "?\n\nThe app will restart. The bypass keeps running and settings are kept.") + (sha == null ? NoChecksumWarning : ""),
                        L.T("Обновление программы", "App update"), MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes) return;
                    string exe = WF.Application.ExecutablePath;
                    RunOp(L.T("Скачиваю ZapretGUI v", "Downloading ZapretGUI v") + newGui + "…", false,
                        () => SelfUpdate.DownloadAndInstall(exe, url, sha, sha == null),
                        () =>
                        {
                            Journal.Add(L.T("ZapretGUI обновлён: v", "ZapretGUI updated: v") + cur + " → v" + newGui +
                                (sha != null ? L.T(" (контрольная сумма совпала)", " (checksum verified)") : L.T(" (в релизе нет контрольной суммы)", " (no checksum in the release)")));
                            RestartSelf();
                        });
                });
            });
        }

        // Запускает новую копию программы и закрывает текущую.
        void RestartSelf()
        {
            try
            {
                Process.Start(new ProcessStartInfo(WF.Application.ExecutablePath,
                    "--wait-pid " + Process.GetCurrentProcess().Id + (IsVisible ? "" : " --tray")) { UseShellExecute = false });
            }
            catch (Exception ex) { Toast(L.T("Обновление установлено, но перезапуск не удался: ", "Update installed, but restart failed: ") + ex.Message, true); return; }
            RequestExit();
        }

        void UpdateZapret() { UpdateZapret(false); }

        // silent — автообновление: без вопроса (включается в настройках).
        void UpdateZapret(bool silent)
        {
            if (busy) return;
            string local = z.LocalVersion;
            hint.Foreground = W.Muted;
            hint.Text = L.T("Проверяю обновления…", "Checking for updates…");
            ThreadPool.QueueUserWorkItem(delegate
            {
                string tag = null, url = null, sha = null; Exception err = null;
                try { tag = z.LatestRelease(out url, out sha); } catch (Exception ex) { err = ex; }
                Post(() =>
                {
                    hint.Text = "";
                    if (err != null) { Toast(L.T("Не удалось проверить обновления: ", "Update check failed: ") + err.Message, true); return; }
                    if (tag == local) { newVersion = null; UpdateUi(); Toast(L.T("Установлена последняя версия ", "Latest version installed: ") + local); return; }
                    newVersion = tag;
                    UpdateUi();
                    if (silent && sha == null)   // без контрольной суммы — только если человек согласится
                    {
                        Journal.Add(L.T("Автообновление zapret отложено: GitHub не дал контрольную сумму", "zapret auto-update postponed: GitHub gave no checksum"));
                        ShowBanner(L.T("Вышла zapret v", "zapret v") + tag + L.T("", " is out"), L.T("Обновить", "Update"), UpdateZapret, W.Accent, 0);
                        return;
                    }
                    if (!silent && AskW.Show(this,
                        L.T("Обновить zapret с v" + local + " до v" + tag + "?\n\nОбход ненадолго выключится. Ваши списки, настройки и fake-файлы сохранятся.\n" +
                            "Стратегии, которых нет в новой версии, будут перенесены в папку old-strategies.",
                            "Update zapret from v" + local + " to v" + tag + "?\n\nThe bypass will stop briefly. Your lists, settings and fake files are kept.\n" +
                            "Strategies missing from the new version will be moved to the old-strategies folder.") + (sha == null ? NoChecksumWarning : ""),
                        L.T("Обновление", "Update"), MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes) return;
                    bool wasActive = Active;
                    string name = selected;
                    bool asSvc = autostart;
                    bool stopped = false;
                    List<string> moved = null;
                    RunOp(L.T("Обновление…", "Updating…"), true, () =>
                    {
                        var pkg = z.PrepareUpdate(url, sha, sha == null);   // скачать и проверить — обход пока работает
                        Exception fail = null;
                        try
                        {
                            stopped = true;
                            z.StopAll(true);
                            moved = z.ApplyUpdate(pkg);
                        }
                        catch (Exception ex) { fail = ex; }
                        finally { pkg.Delete(); }
                        if (wasActive)
                        {
                            // и после неудачного обновления обход включается обратно (прежние файлы zapret возвращены)
                            if (!File.Exists(Path.Combine(z.Root, name + ".bat"))) name = "general";
                            try
                            {
                                int pid = z.Start(name, asSvc);
                                Prefs.Set("RunPid", pid.ToString());
                                Prefs.Set("RunStrategy", name);
                            }
                            catch { if (fail == null) throw; }   // важнее показать, почему не обновилось
                        }
                        if (fail != null) throw fail;
                    }, () =>
                    {
                        if (moved != null && moved.Count > 0)
                        {
                            Journal.Add(L.T("Свои стратегии для старого zapret перенесены в old-strategies: ", "Own strategies for the old zapret moved to old-strategies: ") + string.Join(", ", moved));
                            AskW.Show(this, L.T("Свои стратегии были написаны для старого zapret 1.x и в zapret 2 не запустятся:\n\n", "Your own strategies were made for the old zapret 1.x and won't run in zapret 2:\n\n") +
                                string.Join("\n", moved.Select(s => "•  " + s)) +
                                L.T("\n\nОни перенесены в папку old-strategies. Сделайте новые на основе стратегий zapret 2.", "\n\nThey were moved to the old-strategies folder. Make new ones based on zapret 2 strategies."),
                                L.T("Обновление zapret", "zapret update"), MessageBoxButton.OK, MessageBoxImage.Information);
                        }
                        newVersion = null;
                        RereadStrategies();
                        expectRunning = wasActive;
                        Journal.Add(L.T("zapret обновлён: v", "zapret updated: v") + local + " → v" + z.LocalVersion);
                        Toast(L.T("zapret обновлён до v", "zapret updated to v") + z.LocalVersion);
                        CheckNetSoon();
                        CheckStrategyChanges();
                    }, ex =>
                    {
                        if (stopped) { RereadStrategies(); expectRunning = wasActive; }
                        return false;   // показать ошибку
                    });
                });
            });
        }

        void RereadStrategies()
        {
            strategies = z.Strategies();
            if (!strategies.Contains(selected)) selected = strategies.Contains("general") ? "general" : (strategies.Count > 0 ? strategies[0] : "");
        }

        static string NoChecksumWarning
        {
            get
            {
                return L.T("\n\nВнимание: на GitHub нет контрольной суммы этого файла, поэтому проверить, что он скачался без подмены, не получится.",
                           "\n\nWarning: GitHub has no checksum for this file, so there is no way to check that the download was not tampered with.");
            }
        }

        void Toast(string msg, bool error = false)
        {
            hint.Foreground = error ? W.Danger : W.Muted;
            hint.Text = msg;
            hintTimer.Stop();
            hintTimer.Interval = TimeSpan.FromMilliseconds(error ? 8000 : 4000);
            hintTimer.Start();
        }
    }
}
