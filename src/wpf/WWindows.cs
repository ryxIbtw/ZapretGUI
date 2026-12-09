// Дополнительные окна на WPF: мини-панель у трея, результаты подбора, диагностика, журнал, редактор списков, «О программе».
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Shapes;
using WF = System.Windows.Forms;

namespace ZapretGui
{
    // ================= Мини-панель у трея =================
    class FlyoutW : Window
    {
        readonly MainWindow owner;
        readonly PowerHero power;
        readonly TextBlock status, sub;
        readonly ServiceCardW yt, dc;
        readonly StrategyPickerW picker;
        bool menuOpen, closing;

        public FlyoutW(MainWindow o)
        {
            owner = o;
            WindowStyle = WindowStyle.None;
            ResizeMode = ResizeMode.NoResize;
            Topmost = true;
            ShowInTaskbar = false;
            SizeToContent = SizeToContent.WidthAndHeight;
            Background = W.Bg;
            UseLayoutRounding = true;
            TextOptions.SetTextFormattingMode(this, TextFormattingMode.Display);
            FontFamily = W.TextFont;
            WindowStartupLocation = WindowStartupLocation.Manual;
            Left = -10000; Top = -10000;

            var sp = new StackPanel { Width = 300, Margin = new Thickness(0, 0, 0, 14) };
            var head = new Grid { Margin = new Thickness(16, 14, 16, 0) };
            var brand = new StackPanel { Orientation = Orientation.Horizontal };
            brand.Children.Add(new Image { Source = MainWindow.LogoImage(20), Width = 20, Height = 20 });
            var t = W.T("Zapret", W.BodyStrong, W.Text, true); t.Margin = new Thickness(8, 0, 0, 0); t.VerticalAlignment = VerticalAlignment.Center;
            brand.Children.Add(t);
            head.Children.Add(brand);
            var open = new FlatLink(L.T("Открыть", "Open")) { HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
            open.Click += delegate { Close(); owner.ShowFromTray(); };
            head.Children.Add(open);
            sp.Children.Add(head);

            power = new PowerHero(104, true) { Margin = new Thickness(0, 8, 0, 0) };
            power.Click += delegate { owner.TogglePower(); };
            sp.Children.Add(power);
            status = W.T("", W.Status, W.Text, true); status.HorizontalAlignment = HorizontalAlignment.Center; status.Margin = new Thickness(0, 2, 0, 0);
            sub = W.T("", W.Small, W.Muted); sub.HorizontalAlignment = HorizontalAlignment.Center; sub.Margin = new Thickness(14, 1, 14, 0);
            sub.TextWrapping = TextWrapping.Wrap; sub.TextAlignment = TextAlignment.Center; sub.TextTrimming = TextTrimming.None;
            sp.Children.Add(status); sp.Children.Add(sub);

            var cards = new Grid { Margin = new Thickness(14, 12, 14, 0) };
            cards.ColumnDefinitions.Add(new ColumnDefinition()); cards.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(10) }); cards.ColumnDefinitions.Add(new ColumnDefinition());
            yt = new ServiceCardW("YouTube", "play"); dc = new ServiceCardW("Discord", "chat");
            Grid.SetColumn(dc, 2);
            yt.Click += delegate { owner.CheckNet(); }; dc.Click += delegate { owner.CheckNet(); };
            cards.Children.Add(yt); cards.Children.Add(dc);
            sp.Children.Add(cards);

            picker = new StrategyPickerW { Margin = new Thickness(14, 10, 14, 0) };
            picker.Prev += delegate { owner.StepStrategy(-1); };
            picker.Next += delegate { owner.StepStrategy(1); };
            picker.Open += delegate
            {
                var m = owner.ShowStrategyMenu(picker, true);
                if (m != null) { menuOpen = true; m.Closed += delegate { menuOpen = false; if (!closing) Activate(); }; }
            };
            sp.Children.Add(picker);

            Content = new Border { BorderBrush = W.Line, BorderThickness = new Thickness(1), Child = sp,
                LayoutTransform = new ScaleTransform(Theme.UiScale, Theme.UiScale) };

            Deactivated += delegate { Dispatcher.BeginInvoke((Action)delegate { if (!menuOpen && !IsActive && !closing) Close(); }); };
            PreviewKeyDown += (s, e) => { if (e.Key == Key.Escape) Close(); };
            Closing += delegate { closing = true; };
            SourceInitialized += delegate
            {
                IntPtr h = new WindowInteropHelper(this).Handle;
                try { int round = 2; DwmSetWindowAttribute(h, 33, ref round, 4); } catch { }   // скруглённые углы Windows 11
                try { SetClassLong(h, -26, GetClassLong(h, -26) | 0x20000); } catch { }        // тень (CS_DROPSHADOW)
            };
        }

        public void Sync(bool running, bool busy, double progress, string st, Brush stBrush, string subText,
                         float netYt, float netDc, bool checking, string ytMeta, string dcMeta, string strategy)
        {
            power.SetOn(running, IsVisible);
            power.SetBusy(busy);
            power.SetProgress(progress);
            status.Text = st; status.Foreground = stBrush; sub.Text = subText;
            yt.Set(netYt, checking, ytMeta); dc.Set(netDc, checking, dcMeta);
            picker.SetValue(strategy);
        }

        // Ставит панель над значком в трее (или у края экрана, если панель задач сбоку/сверху).
        public void ShowNearCursor()
        {
            Show();
            UpdateLayout();
            var src = PresentationSource.FromVisual(this);
            Matrix toDip = src != null ? src.CompositionTarget.TransformFromDevice : Matrix.Identity;
            var c = WF.Cursor.Position;
            var wa = WF.Screen.FromPoint(c).WorkingArea;
            Point cur = toDip.Transform(new Point(c.X, c.Y));
            Point tl = toDip.Transform(new Point(wa.Left, wa.Top)), br = toDip.Transform(new Point(wa.Right, wa.Bottom));
            double m = 12, w = ActualWidth, h = ActualHeight;
            double x = Math.Max(tl.X + m, Math.Min(cur.X - w / 2, br.X - w - m));
            double y = cur.Y > (tl.Y + br.Y) / 2 ? br.Y - h - m : tl.Y + m;
            if (cur.X < tl.X || cur.X > br.X) { x = cur.X < tl.X ? tl.X + m : br.X - w - m; y = Math.Max(tl.Y + m, Math.Min(cur.Y - h / 2, br.Y - h - m)); }
            Left = x; Top = y;
            Activate();
        }

        [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int value, int size);
        [DllImport("user32.dll", EntryPoint = "GetClassLong")] static extern int GetClassLong(IntPtr h, int i);
        [DllImport("user32.dll", EntryPoint = "SetClassLong")] static extern int SetClassLong(IntPtr h, int i, int v);
    }

    // ================= Запуск подбора: режим и стратегии =================
    class PickSetupW : WinBase
    {
        public string Mode { get; private set; }            // "std" / "dpi"; null — отмена
        public List<string> Selected { get; private set; }
        readonly ListBox box;
        readonly TextBlock count;
        Border optStd, optDpi;
        string mode = "std";

        public PickSetupW(Window owner, List<string> strategies, int targetCount, bool fromFile, List<string> preselect = null,
                          List<string> quick = null, Action editTargets = null) : base(L.T("Подбор стратегии", "Find a strategy"), owner)
        {
            var sp = new StackPanel { Width = 420, Margin = new Thickness(22, 18, 22, 18) };
            sp.Children.Add(W.T(Title, W.Title, W.Text, true));
            sp.Children.Add(new TextBlock
            {
                Text = L.T("После «Начать» откроется окно теста Flowseal («Run Tests» из service.bat) — подбор идёт там, ваш выбор программа введёт сама. " +
                           "Когда тест закончит, результаты появятся здесь. Лучшая — у которой больше всего успешных проверок, при равенстве больше ответов на пинг. " +
                           "Интернет может ненадолго прерываться.",
                           "After “Start”, Flowseal's test window opens (“Run Tests” from service.bat) — testing runs there, and the app types in your choices. " +
                           "When it finishes, the results appear here. The best one has the most successful checks, then the most ping replies. The connection may drop briefly."),
                TextWrapping = TextWrapping.Wrap, Foreground = W.Muted, FontSize = W.Small, Margin = new Thickness(0, 6, 0, 14),
            });

            optStd = Option(L.T("Обычный (HTTP и пинг)", "Standard (HTTP and ping)"),
                (fromFile ? L.T("сайты из utils\\targets.txt", "sites from utils\\targets.txt") : L.T("стандартные сайты Flowseal", "Flowseal's default sites")) +
                L.T(" · ", " · ") + targetCount + L.T(" шт. · HTTP, TLS 1.2, TLS 1.3", " · HTTP, TLS 1.2, TLS 1.3"), "std");
            optDpi = Option(L.T("DPI (обрыв на 16–20 КБ)", "DPI (16–20 KB freeze)"),
                L.T("серверы из списка hyperion-cs, нужен интернет; IPSet на время станет «все IP»", "servers from the hyperion-cs list, needs internet; IPSet becomes “any IP” meanwhile"), "dpi");
            optDpi.Margin = new Thickness(0, 8, 0, 0);
            sp.Children.Add(optStd); sp.Children.Add(optDpi);
            if (editTargets != null)
            {
                var et = new FlatLink(L.T("Свои сайты для проверки…", "Own test sites…"), W.Caption) { HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(2, 6, 0, 0) };
                et.Click += delegate { editTargets(); };
                sp.Children.Add(et);
            }

            var head = new Grid { Margin = new Thickness(2, 16, 2, 6) };
            head.Children.Add(W.T(L.T("Стратегии", "Strategies"), W.Caption, W.Muted, true));
            var links = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right };
            var all = new FlatLink(L.T("Все", "All")); var none = new FlatLink(L.T("Ни одной", "None")) { Margin = new Thickness(12, 0, 0, 0) };
            if (quick != null && quick.Count >= 2)
            {
                // быстрый подбор — только те, что у вас раньше были лучшими
                var q = new FlatLink(L.T("Быстро: " + quick.Count + " лучших", "Quick: best " + quick.Count)) { Margin = new Thickness(0, 0, 12, 0) };
                q.Click += delegate { box.UnselectAll(); foreach (string s in strategies) if (quick.Contains(s)) box.SelectedItems.Add(s); };
                links.Children.Add(q);
            }
            links.Children.Add(all); links.Children.Add(none);
            head.Children.Add(links);
            sp.Children.Add(head);

            box = new ListBox { SelectionMode = SelectionMode.Multiple, Background = Brushes.Transparent, BorderThickness = new Thickness(0), FontSize = W.Body };
            ScrollViewer.SetHorizontalScrollBarVisibility(box, ScrollBarVisibility.Disabled);
            foreach (string s in strategies) box.Items.Add(s);
            if (preselect == null) box.SelectAll();
            else foreach (string s in strategies) if (preselect.Contains(s)) box.SelectedItems.Add(s);
            box.SelectionChanged += delegate { UpdateCount(); };
            all.Click += delegate { box.SelectAll(); };
            none.Click += delegate { box.UnselectAll(); };
            sp.Children.Add(new Border { Background = W.Surface, CornerRadius = new CornerRadius(14), Padding = new Thickness(6), Height = 250, Child = box });

            var bar = new Grid { Margin = new Thickness(0, 16, 0, 0) };
            count = W.T("", W.Small, W.Muted); count.VerticalAlignment = VerticalAlignment.Center;
            bar.Children.Add(count);
            var btns = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right };
            var cancel = new Pill(L.T("Отмена", "Cancel"), true) { MinWidth = 96 };
            var go = new Pill(L.T("Начать", "Start")) { MinWidth = 110, Margin = new Thickness(10, 0, 0, 0) };
            cancel.Click += delegate { Close(); };
            go.Click += delegate
            {
                if (box.SelectedItems.Count == 0) return;
                Selected = strategies.Where(s => box.SelectedItems.Contains(s)).ToList();   // в исходном порядке
                Mode = mode;
                Close();
            };
            btns.Children.Add(cancel); btns.Children.Add(go);
            bar.Children.Add(btns);
            sp.Children.Add(bar);
            Root.Child = sp;
            Pick("std");
            UpdateCount();
        }

        Border Option(string title, string hint, string id)
        {
            var tx = new StackPanel();
            tx.Children.Add(W.T(title, W.Body, W.Text));
            var h = W.T(hint, W.Caption, W.Muted); h.TextWrapping = TextWrapping.Wrap; h.TextTrimming = TextTrimming.None;
            tx.Children.Add(h);
            var b = new Border { CornerRadius = new CornerRadius(12), Padding = new Thickness(14, 10, 14, 10), BorderThickness = new Thickness(1), Child = tx, Cursor = Cursors.Hand };
            b.MouseLeftButtonUp += delegate { Pick(id); };
            return b;
        }

        void Pick(string id)
        {
            mode = id;
            foreach (var x in new[] { Tuple.Create(optStd, "std"), Tuple.Create(optDpi, "dpi") })
            {
                bool sel = x.Item2 == id;
                x.Item1.Background = sel ? W.AccentDeep : W.Surface;
                x.Item1.BorderBrush = sel ? (Brush)W.AccentLine : Brushes.Transparent;
            }
            UpdateCount();
        }

        void UpdateCount()
        {
            if (count == null || box == null) return;
            int n = box.SelectedItems.Count;
            // время на стратегию: запуск ~1.5 с + три проверки по 4 с (обычный) или по 5 с (DPI), сайты проверяются параллельно
            int sec = mode == "dpi" ? 17 : 14;
            int min = Math.Max(1, (int)Math.Ceiling(n * sec / 60.0));
            count.Text = (n == 2 ? L.T("Сравнение двух", "Comparing two") : L.T("Выбрано: " + n, "Selected: " + n)) +
                         L.T("  ·  примерно до " + min + " мин.", "  ·  up to about " + min + " min");
        }
    }

    // ================= Результаты подбора =================
    class PickW : WinBase
    {
        public string Chosen { get; private set; }
        const int HistoryDots = 5;
        readonly List<Tuple<Border, PickResult>> rows = new List<Tuple<Border, PickResult>>();
        readonly Pill apply;

        string mode = "";   // "std", "dpi" или "" — подбор старой версии (YouTube/Discord)

        Grid Cols()
        {
            var g = new Grid();
            double[] widths = mode == "" ? new[] { 28.0, 212, 66, 66, 66, 92 } : new[] { 28.0, 196, 72, 60, 64, 62, 74 };
            foreach (double w in widths) g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(w) });
            g.ColumnDefinitions.Add(new ColumnDefinition());
            return g;
        }

        static TextBlock Cell(Grid g, int col, string text, double size, Brush b, bool strong = false)
        {
            var t = W.T(text, size, b, strong); t.VerticalAlignment = VerticalAlignment.Center;
            Grid.SetColumn(t, col); g.Children.Add(t); return t;
        }

        public PickW(Window owner, List<PickResult> ranked, bool partial, List<PickHistory.Run> history, string title, string report)
            : base(title ?? L.T("Результаты подбора", "Strategy test results"), owner)
        {
            history = history ?? new List<PickHistory.Run>();
            var first0 = ranked.FirstOrDefault(r => r.IsNew);
            mode = first0 != null ? first0.Mode : "";
            var sp = new StackPanel { Width = 640, Margin = new Thickness(20, 16, 20, 18) };
            sp.Children.Add(W.T(Title, W.Title, W.Text, true));
            string hist = history.Count == 0
                ? L.T(" История появится после следующего подбора.", " History will appear after the next test.")
                : L.T(" «История» — прошлые подборы (до " + HistoryDots + "): зелёный — всё работало, жёлтый — частично, красный — нет.",
                      " “History” shows past tests (up to " + HistoryDots + "): green — all worked, yellow — partly, red — not.");
            string how = mode == "dpi"
                ? L.T("Режим DPI, как у Flowseal: «Обрыв» — сервер принял данные и замолчал (признак блокировки на 16–20 КБ). ",
                      "DPI mode, as in Flowseal's test: “Freeze” — the server took the data and went silent (16–20 KB block). ")
                : mode == "std"
                ? L.T("Проверки как у Flowseal: каждый сайт по HTTP, TLS 1.2 и TLS 1.3, плюс пинг. Лучшая — больше всего успешных, при равенстве больше пингов. ",
                      "Same checks as Flowseal: every site over HTTP, TLS 1.2 and TLS 1.3, plus ping. Best = most passed, then most pings. ")
                : "";
            sp.Children.Add(new TextBlock
            {
                Text = (partial ? L.T("Подбор прерван, показаны проверенные стратегии. ", "Testing was stopped; showing tested strategies. ") : "") + how +
                       L.T("Лучшая выделена, можно выбрать другую и нажать «Применить».", "The best is selected; pick another and click Apply.") + hist,
                TextWrapping = TextWrapping.Wrap, Foreground = W.Muted, FontSize = W.Small, Margin = new Thickness(0, 4, 0, 10),
            });
            var head = Cols(); head.Margin = new Thickness(12, 0, 12, 4);
            string[] names = mode == ""
                ? new[] { "#", L.T("Стратегия", "Strategy"), "YouTube", "Discord", L.T("Отклик", "Ping"), L.T("Скорость", "Speed"), L.T("История", "History") }
                : mode == "dpi"
                ? new[] { "#", L.T("Стратегия", "Strategy"), L.T("Успешно", "Passed"), L.T("Ошибки", "Errors"), L.T("Нет TLS", "No TLS"), L.T("Обрыв", "Freeze"), "", L.T("История", "History") }
                : new[] { "#", L.T("Стратегия", "Strategy"), L.T("Успешно", "Passed"), L.T("Ошибки", "Errors"), L.T("Нет TLS", "No TLS"), L.T("Пинг", "Ping"), L.T("Скорость", "Speed"), L.T("История", "History") };
            for (int i = 0; i < names.Length; i++) Cell(head, i, names[i], W.Caption, W.Dim);
            sp.Children.Add(head);

            var list = new StackPanel();
            var best = ranked.FirstOrDefault(r => r.Works);
            int ties = ranked.Count(r => r != best && r.SameScore(best));
            for (int i = 0; i < ranked.Count; i++)
                list.Children.Add(Row(ranked[i], i + 1, PickHistory.LevelsFor(ranked[i].Name, history, HistoryDots), ranked[i] != best && ranked[i].SameScore(best)));
            if (ties > 0)
                sp.Children.Insert(2, new TextBlock
                {
                    Text = L.T("«=1» — результат такой же, как у лучшей (" + ties + " шт.). Из них первой стоит заметно (в 1,5 раза и больше) более быстрая, а близкие по скорости — по порядку списка zapret.",
                               "“=1” — same result as the best (" + ties + "). A clearly faster one (1.5× or more) goes first; similar speeds keep zapret's list order."),
                    TextWrapping = TextWrapping.Wrap, Foreground = W.Accent, FontSize = W.Small, Margin = new Thickness(0, -4, 0, 10),
                });
            sp.Children.Add(new ScrollViewer { Content = list, Height = 430, VerticalScrollBarVisibility = ScrollBarVisibility.Auto });

            var bar = new Grid { Margin = new Thickness(0, 14, 0, 0) };
            var notes = new StackPanel { VerticalAlignment = VerticalAlignment.Center, MaxWidth = 380, HorizontalAlignment = HorizontalAlignment.Left };
            notes.Children.Add(new TextBlock { Text = title == null ? L.T("«Отмена» вернёт то, что работало до подбора", "Cancel restores what was running before") : "",
                Foreground = W.Dim, FontSize = W.Caption });
            var linksRow = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0, 2, 0, 0) };
            if (report != null)
            {
                var rl = new FlatLink(L.T("Открыть отчёт (как у Flowseal)", "Open the report (Flowseal format)"), W.Caption) { Margin = new Thickness(0, 0, 14, 0) };
                rl.Click += delegate { Unelevated.Open(report); };
                linksRow.Children.Add(rl);
            }
            var share = new FlatLink(L.T("Скопировать результаты", "Copy results"), W.Caption);
            share.Click += delegate { try { Clipboard.SetText(MainWindow.ShareText(ranked)); share.Text = L.T("Скопировано", "Copied"); } catch { } };
            linksRow.Children.Add(share);
            notes.Children.Add(linksRow);
            bar.Children.Add(notes);
            var btns = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right };
            var cancel = new Pill(L.T("Отмена", "Cancel"), true) { MinWidth = 110 };
            apply = new Pill(L.T("Применить", "Apply")) { MinWidth = 120, Margin = new Thickness(10, 0, 0, 0) };
            cancel.Click += delegate { Chosen = null; Close(); };
            apply.Click += delegate { if (Chosen != null) { applied = true; Close(); } };
            btns.Children.Add(cancel); btns.Children.Add(apply);
            bar.Children.Add(btns);
            sp.Children.Add(bar);
            Root.Child = sp;

            var first = rows.FirstOrDefault(r => r.Item2.Works);
            if (first != null) Choose(first.Item1, first.Item2); else apply.IsEnabled = false;
            KeyDown += (s, e) => { if (e.Key == Key.Enter && Chosen != null) { applied = true; Close(); } };
            Closing += delegate { if (!applied) Chosen = null; };
        }
        bool applied;

        Border Row(PickResult r, int rank, List<int> past, bool tie)
        {
            var g = Cols();
            Func<int, int, Brush> ratio = (ok, max) => ok >= max ? W.Good : ok > 0 ? W.Warn : W.Danger;
            Cell(g, 0, tie ? "=1" : rank.ToString(), W.Small, tie ? W.Accent : W.Dim);
            Cell(g, 1, r.Name, r.Works && rank == 1 ? W.BodyStrong : W.Body, r.Works ? W.Text : W.Dim, r.Works && rank == 1);
            int histCol = mode == "" ? 6 : 7;
            if (r.Failed) { var f = Cell(g, 2, L.T("не запустилась", "failed to start"), W.Small, W.Dim); Grid.SetColumnSpan(f, histCol - 2); }
            else if (mode == "")
            {
                Cell(g, 2, r.YtOk + "/" + r.YtMax, W.Body, ratio(r.YtOk, r.YtMax));
                Cell(g, 3, r.DcOk + "/" + r.DcMax, W.Body, ratio(r.DcOk, r.DcMax));
                Cell(g, 4, r.Samples > 0 ? ((int)r.AvgMs) + L.T(" мс", " ms") : "—", W.Small, W.Muted);
                Cell(g, 5, PickResult.FormatSpeed(r.SpeedKBps), W.Small, W.Muted);
            }
            else
            {
                Cell(g, 2, r.Ok + "/" + r.Total, W.Body, ratio(r.Ok, r.Total));
                Cell(g, 3, r.Err.ToString(), W.Small, r.Err > 0 ? W.Danger : W.Muted);
                Cell(g, 4, r.Unsup.ToString(), W.Small, r.Unsup > 0 ? W.Warn : W.Muted);
                if (mode == "dpi") Cell(g, 5, r.Blocked.ToString(), W.Small, r.Blocked > 0 ? W.Warn : W.Muted);
                else
                {
                    int pt = r.PingOk + r.PingFail;
                    Cell(g, 5, r.PingOk + "/" + pt, W.Small, pt > 0 && r.PingOk >= pt ? W.Good : r.PingOk > 0 ? W.Warn : W.Danger);
                    Cell(g, 6, PickResult.FormatSpeed(r.SpeedKBps), W.Small, W.Muted);
                }
            }
            var dots = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
            if (past.Count == 0) dots.Children.Add(W.T("—", W.Small, W.Dim));
            foreach (int lv in past)
                dots.Children.Add(new Ellipse { Width = 8, Height = 8, Margin = new Thickness(0, 0, 5, 0),
                    Fill = lv == 2 ? W.Good : lv == 1 ? W.Warn : lv == 0 ? W.Danger : W.Line });
            Grid.SetColumn(dots, histCol); g.Children.Add(dots);

            var b = new Border { Background = W.Surface, CornerRadius = new CornerRadius(10), Padding = new Thickness(12, 0, 12, 0), Height = 38,
                Margin = new Thickness(0, 0, 0, 4), Child = g, BorderThickness = new Thickness(1), BorderBrush = Brushes.Transparent };
            if (r.Works)
            {
                b.Cursor = Cursors.Hand;
                b.MouseEnter += delegate { if (Chosen != r.Name) b.Background = W.SurfaceHover; };
                b.MouseLeave += delegate { if (Chosen != r.Name) b.Background = W.Surface; };
                b.MouseLeftButtonUp += delegate { Choose(b, r); };
                b.MouseLeftButtonDown += (s, e) => { if (e.ClickCount == 2) { Choose(b, r); applied = true; Close(); } };
            }
            rows.Add(Tuple.Create(b, r));
            return b;
        }

        void Choose(Border row, PickResult r)
        {
            foreach (var x in rows)
            {
                bool sel = x.Item1 == row;
                x.Item1.Background = sel ? W.AccentDeep : W.Surface;
                x.Item1.BorderBrush = sel ? (Brush)W.AccentLine : Brushes.Transparent;
            }
            Chosen = r.Name;
            apply.IsEnabled = true;
        }
    }

    // ================= Диагностика =================
    class DiagW : WinBase
    {
        readonly Zapret z;
        readonly StackPanel list = new StackPanel();
        readonly TextBlock summary;
        bool running;

        public DiagW(Window owner, Zapret zapret) : base(L.T("Диагностика", "Diagnostics"), owner)
        {
            z = zapret;
            var sp = new StackPanel { Width = 400, Margin = new Thickness(20, 16, 20, 16) };
            sp.Children.Add(W.T(Title, W.Title, W.Text, true));
            summary = W.T("", W.Small, W.Muted); summary.Margin = new Thickness(0, 4, 0, 10);
            sp.Children.Add(summary);
            sp.Children.Add(new ScrollViewer { Content = list, Height = 470, VerticalScrollBarVisibility = ScrollBarVisibility.Auto });
            var bar = new Grid { Margin = new Thickness(0, 12, 0, 0) };
            var rerun = new FlatLink(L.T("Проверить снова", "Run again")) { HorizontalAlignment = HorizontalAlignment.Left };
            rerun.Click += delegate { Start(); };
            var discord = new FlatLink(L.T("Очистить кэш Discord", "Clear Discord cache")) { HorizontalAlignment = HorizontalAlignment.Right };
            discord.Click += delegate { ClearDiscord(); };
            bar.Children.Add(rerun); bar.Children.Add(discord);
            sp.Children.Add(bar);
            var bar2 = new Grid { Margin = new Thickness(0, 8, 0, 0) };
            var save = new FlatLink(L.T("Сохранить отчёт в файл", "Save report to a file")) { HorizontalAlignment = HorizontalAlignment.Left };
            save.Click += delegate { SaveReport(); };
            speed = new FlatLink(L.T("Замер скорости YouTube", "YouTube speed test")) { HorizontalAlignment = HorizontalAlignment.Right };
            speed.Click += delegate { SpeedTest(); };
            bar2.Children.Add(save); bar2.Children.Add(speed);
            sp.Children.Add(bar2);
            Root.Child = sp;
            ContentRendered += delegate { Start(); };
        }

        public override void PageShown() { Start(); }

        public void Start()
        {
            if (running) return;
            running = true;
            summary.Foreground = W.Muted;
            summary.Text = L.T("Проверяю…", "Checking…");
            ThreadPool.QueueUserWorkItem(delegate
            {
                List<DiagItem> items;
                try { items = Diag.Run(z); }
                catch (Exception ex) { items = new List<DiagItem> { new DiagItem { Level = 2, Title = ex.Message } }; }
                Dispatcher.BeginInvoke((Action)delegate { Fill(items); running = false; });
            });
        }

        List<DiagItem> lastItems = new List<DiagItem>();
        FlatLink speed;

        // Отчёт для поддержки: все проверки и сведения о системе.
        void SaveReport()
        {
            var d = new Microsoft.Win32.SaveFileDialog { Filter = L.T("Текстовые файлы|*.txt", "Text files|*.txt"), FileName = "zapretgui-diagnostics-" + DateTime.Now.ToString("yyyy-MM-dd") + ".txt" };
            if (d.ShowDialog(this) != true) return;
            var sb = new System.Text.StringBuilder();
            sb.Append(L.T("Диагностика ZapretGUI v", "ZapretGUI diagnostics v")).Append(SelfUpdate.Current.ToString(3)).Append(" · zapret v").Append(z.LocalVersion).Append(" · ")
              .Append(DateTime.Now.ToString("dd.MM.yyyy HH:mm")).Append("\r\n\r\n");
            foreach (var it in lastItems)
                sb.Append(it.Level == 0 ? "[ok]   " : it.Level == 1 ? "[!]    " : "[ПРОБЛЕМА] ").Append(it.Title).Append(string.IsNullOrEmpty(it.Detail) ? "" : " — " + it.Detail).Append("\r\n");
            sb.Append("\r\n").Append(L.T("Журнал (последние записи):", "Log (latest entries):")).Append("\r\n");
            var j = Journal.Read();
            foreach (string l in j.Skip(Math.Max(0, j.Count - 40))) sb.Append(l).Append("\r\n");
            try
            {
                string text = sb.ToString(), prof = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
                if (!string.IsNullOrEmpty(prof)) text = text.Replace(prof, "%USERPROFILE%");
                File.WriteAllText(d.FileName, text, new System.Text.UTF8Encoding(true));
                summary.Foreground = W.Accent; summary.Text = L.T("Отчёт сохранён", "Report saved");
            }
            catch (Exception ex) { summary.Foreground = W.Danger; summary.Text = ex.Message; }
        }

        // Замер скорости: несколько картинок с серверов YouTube подряд.
        void SpeedTest()
        {
            speed.Text = L.T("Замеряю…", "Measuring…");
            ThreadPool.QueueUserWorkItem(delegate
            {
                string[] ids = { "dQw4w9WgXcQ", "jNQXAC9IVRw", "9bZkp7q19f0", "kJQP7kiw5Fk", "OPf0YbXqDm0", "RgKAFK5djSk" };
                double kb = 0, sec = 0;
                var sw = System.Diagnostics.Stopwatch.StartNew();
                foreach (string id in ids)
                {
                    double r = NetCheck.SpeedKBps("https://i.ytimg.com/vi/" + id + "/maxresdefault.jpg", 8000);
                    if (r > 0) { kb += 1; sec += 1 / r; }   // средняя скорость по картинкам
                }
                double kbps = kb > 0 ? kb / sec : 0;
                Dispatcher.BeginInvoke((Action)delegate
                {
                    speed.Text = L.T("Замер скорости YouTube", "YouTube speed test");
                    summary.Foreground = kbps > 0 ? W.Accent : W.Danger;
                    summary.Text = kbps > 0 ? L.T("Скорость с серверов YouTube: ~", "Speed from YouTube servers: ~") + PickResult.FormatSpeed(kbps) + " (" + Math.Round(kbps * 8 / 1024, 1) + L.T(" Мбит/с)", " Mbit/s)")
                                            : L.T("Серверы YouTube не ответили", "YouTube servers did not respond");
                });
            });
        }

        void Fill(List<DiagItem> items)
        {
            lastItems = items;
            list.Children.Clear();
            foreach (var it in items)
            {
                var item = it;
                Brush c = it.Level == 0 ? W.Good : it.Level == 1 ? W.Warn : W.Danger;
                var g = new Grid();
                g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                g.ColumnDefinitions.Add(new ColumnDefinition());
                g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                var mark = new Grid { Width = 22, Height = 22, Margin = new Thickness(0, 0, 12, 0), VerticalAlignment = VerticalAlignment.Center };
                mark.Children.Add(new Ellipse { Fill = c, Opacity = Theme.IsLight ? 0.16 : 0.2 });
                mark.Children.Add(new Ico(it.Level == 0 ? "check" : it.Level == 1 ? "alert" : "x", 13, c) { HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center });
                g.Children.Add(mark);
                var tx = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
                tx.Children.Add(W.T(it.Title, W.Body, W.Text));
                if (!string.IsNullOrEmpty(it.Detail)) tx.Children.Add(W.T(it.Detail, W.Caption, W.Muted));
                Grid.SetColumn(tx, 1); g.Children.Add(tx);
                if (it.Fix != null)
                {
                    var fix = new Pill(it.FixText, false, 28) { Margin = new Thickness(8, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center };
                    fix.Click += delegate
                    {
                        // исправление (sc, netsh, реестр) может идти несколько секунд — в фоне, чтобы окно не замирало
                        if (running) return;
                        running = true;
                        fix.IsEnabled = false; fix.Opacity = 0.6;
                        summary.Foreground = W.Muted;
                        summary.Text = L.T("Исправляю…", "Fixing…");
                        ThreadPool.QueueUserWorkItem(delegate
                        {
                            Exception err = null;
                            try { item.Fix(); } catch (Exception ex) { err = ex; }
                            Dispatcher.BeginInvoke((Action)delegate
                            {
                                running = false;
                                if (err != null) { summary.Foreground = W.Danger; summary.Text = err.Message; fix.IsEnabled = true; fix.Opacity = 1; return; }
                                Start();
                            });
                        });
                    };
                    Grid.SetColumn(fix, 2); g.Children.Add(fix);
                }
                list.Children.Add(new Border { Background = W.Surface, CornerRadius = new CornerRadius(10), Padding = new Thickness(12, 9, 10, 9), Margin = new Thickness(0, 0, 4, 4), Child = g });
            }
            int bad = items.Count(i => i.Level == 2), warn = items.Count(i => i.Level == 1);
            if (bad + warn == 0) { summary.Foreground = W.Good; summary.Text = L.T("Всё в порядке", "Everything looks good"); }
            else
            {
                summary.Foreground = bad > 0 ? W.Danger : W.Warn;
                summary.Text = L.T("Проблем: " + bad + ", предупреждений: " + warn, "Problems: " + bad + ", warnings: " + warn);
            }
        }

        void ClearDiscord()
        {
            if (AskW.Show(this, L.T("Discord будет закрыт, его кэш удалён. Продолжить?", "Discord will be closed and its cache removed. Continue?"),
                Title, MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes) return;
            int n = Diag.ClearDiscordCache();
            summary.Foreground = n > 0 ? W.Accent : W.Warn;
            summary.Text = n > 0 ? L.T("Кэш Discord очищен", "Discord cache cleared") : L.T("Discord не найден", "Discord not found");
        }
    }

    // ================= Журнал событий =================
    class JournalW : WinBase
    {
        readonly ScrollViewer box;
        readonly TextBlock summary;
        readonly Action<string> onAdded;

        public JournalW(Window owner, Func<string> header) : base(L.T("Журнал событий", "Event log"), owner)
        {
            var sp = new StackPanel { Width = 520, Margin = new Thickness(20, 16, 20, 16) };
            sp.Children.Add(W.T(Title, W.Title, W.Text, true));
            summary = W.T("", W.Small, W.Muted); summary.Margin = new Thickness(0, 4, 0, 10);
            sp.Children.Add(summary);
            // поиск и фильтр «только проблемы»
            var filterRow = new Grid { Margin = new Thickness(0, 0, 0, 8) };
            filterRow.ColumnDefinitions.Add(new ColumnDefinition()); filterRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            search = new TextBox { Tag = L.T("Поиск по журналу…", "Search the log…") };
            search.TextChanged += delegate { Fill(); };
            filterRow.Children.Add(search);
            onlyErrors = new RangeTab(L.T("Только проблемы", "Problems only")) { Margin = new Thickness(8, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center };
            onlyErrors.Click += delegate { onlyErrors.On = !onlyErrors.On; Fill(); };
            Grid.SetColumn(onlyErrors, 1); filterRow.Children.Add(onlyErrors);
            sp.Children.Add(filterRow);
            // строки журнала — с цветом: проблемы красным и жёлтым, включение обхода — цветом акцента
            box = new ScrollViewer { Height = 400, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled, Content = rows };
            sp.Children.Add(new Border { Background = W.Surface, CornerRadius = new CornerRadius(12), Padding = new Thickness(10, 8, 6, 8), Child = box });
            var bar = new Grid { Margin = new Thickness(0, 14, 0, 0) };
            var open = new FlatLink(L.T("Открыть файл", "Open file")) { HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Center };
            open.Click += delegate
            {
                try
                {
                    if (!File.Exists(Journal.FilePath)) Journal.Add(L.T("Журнал создан", "Log created"));
                    Unelevated.Open(Journal.FilePath);
                }
                catch { }
            };
            var copy = new Pill(L.T("Копировать", "Copy")) { MinWidth = 130, HorizontalAlignment = HorizontalAlignment.Right };
            copy.Click += delegate
            {
                try { Clipboard.SetText(header() + "\r\n\r\n" + string.Join("\r\n", Journal.Read())); } catch { }
                summary.Foreground = W.Accent;
                summary.Text = L.T("Скопировано вместе со сведениями о системе — можно вставить в сообщение", "Copied with system info — paste it into a message");
            };
            var exp = new FlatLink(L.T("Сохранить в файл…", "Save to a file…")) { HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(110, 0, 0, 0) };
            exp.Click += delegate { ExportLog(); };
            bar.Children.Add(open); bar.Children.Add(exp); bar.Children.Add(copy);
            sp.Children.Add(bar);
            Root.Child = sp;
            onAdded = line => Dispatcher.BeginInvoke((Action)Fill);
            Journal.Added += onAdded;
            Closed += delegate { Journal.Added -= onAdded; };
            Fill();
        }

        protected override void OnEmbed(FrameworkElement content) { Fill(); }   // встроили в страницу — перерисовать: новые сверху

        readonly TextBox search;
        readonly RangeTab onlyErrors;
        readonly StackPanel rows = new StackPanel();
        List<string> shown = new List<string>();
        static readonly string[] ErrorWords = { "ошибк", "error", "не удалось", "failed", "could not", "не помог", "didn't help" };
        static readonly string[] GoodWords = { "обход включён", "bypass on", "снова работает", "works again", "заработало", "обновлён", "updated" };

        // Выгрузить показанные записи в текстовый файл.
        void ExportLog()
        {
            var d = new Microsoft.Win32.SaveFileDialog { Filter = L.T("Текстовые файлы|*.txt", "Text files|*.txt"), FileName = "zapretgui-log-" + DateTime.Now.ToString("yyyy-MM-dd") + ".txt" };
            if (d.ShowDialog(this) != true) return;
            try
            {
                string text = string.Join("\r\n", shown), prof = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile);
                if (!string.IsNullOrEmpty(prof)) text = text.Replace(prof, "%USERPROFILE%");
                File.WriteAllText(d.FileName, text, new System.Text.UTF8Encoding(true));
                summary.Foreground = W.Accent; summary.Text = L.T("Сохранено: ", "Saved: ") + d.FileName;
            }
            catch (Exception ex) { summary.Foreground = W.Danger; summary.Text = ex.Message; }
        }
        // слова, по которым запись считается проблемой
        static readonly string[] ProblemWords = { "ошибк", "error", "не удалось", "failed", "could not", "завершился", "exited", "сбой", "problem", "не помог", "didn't help", "не открыва", "doesn't open", "2/3", "1/3", "0/3", "проблем" };

        void Fill()
        {
            var all = Journal.Read();
            string q = search == null ? "" : search.Text.Trim();
            bool errs = onlyErrors != null && onlyErrors.On;
            var lines = all.Where(l => (q == "" || l.IndexOf(q, StringComparison.OrdinalIgnoreCase) >= 0) &&
                                       (!errs || ProblemWords.Any(w => l.IndexOf(w, StringComparison.OrdinalIgnoreCase) >= 0))).ToList();
            rows.Children.Clear();
            if (lines.Count == 0) rows.Children.Add(W.T(all.Count == 0 ? L.T("Пока записей нет.", "No entries yet.") : L.T("Ничего не найдено.", "Nothing found."), W.Small, W.Muted));
            // на странице большого окна прокрутка — у всей страницы, к концу её не промотать: новые записи — сверху
            foreach (string l in Embedded ? Enumerable.Reverse(lines) : lines)
            {
                Brush c = ErrorWords.Any(w => l.IndexOf(w, StringComparison.OrdinalIgnoreCase) >= 0) ? W.Danger
                        : ProblemWords.Any(w => l.IndexOf(w, StringComparison.OrdinalIgnoreCase) >= 0) ? W.Warn
                        : GoodWords.Any(w => l.IndexOf(w, StringComparison.OrdinalIgnoreCase) >= 0) ? (Brush)W.Good : W.Text;
                var tb = new TextBlock { Text = l, Foreground = c, FontFamily = W.MonoFont, FontSize = 12, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 1, 0, 1) };
                rows.Children.Add(tb);
            }
            box.ScrollToEnd();
            shown = lines;
            summary.Foreground = W.Muted;
            summary.Text = L.T("Записей: " + all.Count, "Entries: " + all.Count) + (lines.Count != all.Count ? L.T(", показано: " + lines.Count, ", shown: " + lines.Count) : "") +
                L.T("  ·  хранятся последние " + Journal.Keep, "  ·  the last " + Journal.Keep + " are kept");
        }
    }

    // ================= Редактор списков =================
    class ListEditorW : WinBase
    {
        readonly string path;
        readonly bool ipList;
        readonly List<string> keep = new List<string>(), items = new List<string>();
        readonly TextBox input, search;
        readonly ListBox box;
        readonly TextBlock count, error;
        bool dirty;
        public bool Saved { get; private set; }
        public bool OpenInNotepad { get; private set; }

        public ListEditorW(Window owner, string file, string title, string description, bool ip) : base(title, owner)
        {
            path = file; ipList = ip;
            ListFile.Load(path, keep, items);
            var sp = new StackPanel { Width = 400, Margin = new Thickness(20, 16, 20, 16) };
            sp.Children.Add(W.T(title, W.Title, W.Text, true));
            var d = W.T(description, W.Small, W.Muted); d.Margin = new Thickness(0, 4, 0, 12);
            sp.Children.Add(d);

            var addRow = new Grid();
            addRow.ColumnDefinitions.Add(new ColumnDefinition()); addRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            input = new TextBox { Tag = ip ? L.T("IP или подсеть, например 1.2.3.0/24", "IP or subnet, e.g. 1.2.3.0/24") : L.T("домен, например example.com", "domain, e.g. example.com") };
            input.KeyDown += (s, e) => { if (e.Key == Key.Enter) { e.Handled = true; AddFromInput(); } };
            addRow.Children.Add(input);
            var add = new Pill(L.T("Добавить", "Add"), false, 36) { Margin = new Thickness(8, 0, 0, 0) };
            add.Click += delegate { AddFromInput(); };
            Grid.SetColumn(add, 1); addRow.Children.Add(add);
            sp.Children.Add(addRow);
            error = W.T("", W.Caption, W.Danger); error.Margin = new Thickness(2, 4, 0, 6);
            sp.Children.Add(error);
            search = new TextBox { Tag = L.T("Поиск…", "Search…") };
            search.TextChanged += delegate { Refill(); };
            sp.Children.Add(search);

            box = new ListBox { SelectionMode = SelectionMode.Extended, Background = Brushes.Transparent, BorderThickness = new Thickness(0), FontSize = W.Body };
            box.KeyDown += (s, e) => { if (e.Key == Key.Delete) RemoveSelected(); };
            box.SelectionChanged += delegate { UpdateCount(); };
            ScrollViewer.SetHorizontalScrollBarVisibility(box, ScrollBarVisibility.Disabled);
            sp.Children.Add(new Border { Background = W.Surface, CornerRadius = new CornerRadius(14), Padding = new Thickness(6), Margin = new Thickness(0, 10, 0, 0), Height = 300, Child = box });

            var row2 = new Grid { Margin = new Thickness(0, 10, 0, 0) };
            var remove = new FlatLink(L.T("Удалить выбранные", "Remove selected")) { HorizontalAlignment = HorizontalAlignment.Left };
            remove.Click += delegate { RemoveSelected(); };
            count = W.T("", W.Small, W.Dim); count.HorizontalAlignment = HorizontalAlignment.Right;
            row2.Children.Add(remove); row2.Children.Add(count);
            sp.Children.Add(row2);

            // буфер обмена, импорт, экспорт, проверка
            var tools = new WrapPanel { Margin = new Thickness(0, 8, 0, 0) };
            Action<string, Action> tool = (t, a) => { var l = new FlatLink(t, W.Caption) { Margin = new Thickness(0, 0, 14, 2) }; l.Click += delegate { a(); }; tools.Children.Add(l); };
            tool(L.T("Вставить из буфера", "Paste from clipboard"), () => { try { input.Text = Clipboard.GetText(); AddFromInput(); } catch { } });
            tool(L.T("Импорт из файла…", "Import from file…"), ImportFile);
            tool(L.T("Экспорт в файл…", "Export to file…"), ExportFile);
            tool(L.T("Найти дубли и ошибки", "Find duplicates and errors"), CheckList);
            sp.Children.Add(tools);

            var row3 = new Grid { Margin = new Thickness(0, 14, 0, 0) };
            var notepad = new FlatLink(L.T("Открыть в Блокноте", "Open in Notepad")) { HorizontalAlignment = HorizontalAlignment.Left, VerticalAlignment = VerticalAlignment.Center };
            notepad.Click += delegate { OpenInNotepad = true; Close(); };
            var save = new Pill(L.T("Сохранить", "Save")) { MinWidth = 140, HorizontalAlignment = HorizontalAlignment.Right };
            save.Click += delegate { if (WriteFile()) Close(); };
            row3.Children.Add(notepad); row3.Children.Add(save);
            sp.Children.Add(row3);
            Root.Child = sp;
            Refill();
            Loaded += delegate { input.Focus(); };
            Closing += OnClosingAsk;
        }

        bool WriteFile()
        {
            try { ListFile.Write(path, keep, items, ipList); }
            catch (Exception ex) { error.Foreground = W.Danger; error.Text = ex.Message; return false; }
            dirty = false; Saved = true;
            return true;
        }

        void AddFromInput()
        {
            int added, dup; List<string> bad;
            ListFile.AddFrom(input.Text, ipList, items, out added, out dup, out bad);
            if (added > 0) { dirty = true; input.Text = ""; search.Text = ""; }
            Refill();
            if (added > 0) { box.SelectedIndex = box.Items.Count - 1; box.ScrollIntoView(box.SelectedItem); }
            if (bad.Count > 0) { error.Foreground = W.Danger; error.Text = L.T("Не похоже на ", "Doesn't look like ") + (ipList ? "IP" : L.T("домен", "a domain")) + ": " + string.Join(", ", bad); }
            else if (dup > 0) { error.Foreground = W.Warn; error.Text = L.T("Уже есть в списке", "Already in the list"); }
            else error.Text = "";
        }

        void ImportFile()
        {
            var d = new Microsoft.Win32.OpenFileDialog { Filter = L.T("Текстовые файлы|*.txt|Все файлы|*.*", "Text files|*.txt|All files|*.*") };
            if (d.ShowDialog(this) != true) return;
            try
            {
                int added, dup; List<string> bad;
                ListFile.AddFrom(File.ReadAllText(d.FileName), ipList, items, out added, out dup, out bad);
                if (added > 0) dirty = true;
                Refill();
                error.Foreground = added > 0 ? W.Accent : W.Warn;
                error.Text = L.T("Добавлено: " + added + ", уже были: " + dup + (bad.Count > 0 ? ", не подошли: " + bad.Count : ""),
                                 "Added: " + added + ", already there: " + dup + (bad.Count > 0 ? ", rejected: " + bad.Count : ""));
            }
            catch (Exception ex) { error.Foreground = W.Danger; error.Text = ex.Message; }
        }

        void ExportFile()
        {
            var d = new Microsoft.Win32.SaveFileDialog { Filter = L.T("Текстовые файлы|*.txt", "Text files|*.txt"), FileName = System.IO.Path.GetFileName(path) };
            if (d.ShowDialog(this) != true) return;
            try { File.WriteAllLines(d.FileName, items, new System.Text.UTF8Encoding(false)); error.Foreground = W.Accent; error.Text = L.T("Сохранено: ", "Saved: ") + d.FileName; }
            catch (Exception ex) { error.Foreground = W.Danger; error.Text = ex.Message; }
        }

        // Дубли (в том числе «www.» и разный регистр) и записи, которые zapret не поймёт.
        void CheckList()
        {
            var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            var dups = new List<string>(); var bad = new List<string>(); var fixedUp = new List<string>();
            foreach (string s in items)
            {
                string problem;
                string n = ListFile.Normalize(s, ipList, out problem);
                if (string.IsNullOrEmpty(n)) { bad.Add(s); continue; }
                string key = ipList ? n : (n.StartsWith("www.") ? n.Substring(4) : n);
                if (!seen.Add(key)) { dups.Add(s); continue; }
                if (n != s) fixedUp.Add(s + " → " + n);
            }
            if (dups.Count == 0 && bad.Count == 0 && fixedUp.Count == 0) { error.Foreground = W.Accent; error.Text = L.T("Дублей и ошибок нет", "No duplicates or errors"); return; }
            string msg = (dups.Count > 0 ? L.T("Дубли: ", "Duplicates: ") + string.Join(", ", dups.Take(8)) + (dups.Count > 8 ? "…" : "") + "\n" : "") +
                         (bad.Count > 0 ? L.T("Ошибки: ", "Errors: ") + string.Join(", ", bad.Take(8)) + (bad.Count > 8 ? "…" : "") + "\n" : "") +
                         (fixedUp.Count > 0 ? L.T("Можно поправить: ", "Can be fixed: ") + string.Join(", ", fixedUp.Take(5)) + (fixedUp.Count > 5 ? "…" : "") + "\n" : "") +
                         "\n" + L.T("Убрать дубли и ошибки и поправить записи?", "Remove duplicates and errors and fix the entries?");
            if (AskW.Show(this, msg, Title, MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes) return;
            var clean = new List<string>(); seen.Clear();
            foreach (string s in items)
            {
                string problem;
                string n = ListFile.Normalize(s, ipList, out problem);
                if (string.IsNullOrEmpty(n)) continue;
                if (seen.Add(ipList ? n : (n.StartsWith("www.") ? n.Substring(4) : n))) clean.Add(n);
            }
            items.Clear(); items.AddRange(clean);
            dirty = true;
            Refill();
            error.Foreground = W.Accent;
            error.Text = L.T("Готово. Нажмите «Сохранить».", "Done. Click Save.");
        }

        void RemoveSelected()
        {
            var sel = box.SelectedItems.Cast<string>().ToList();
            if (sel.Count == 0) return;
            foreach (string s in sel) items.Remove(s);
            dirty = true;
            Refill();
        }

        void Refill()
        {
            string q = search.Text.Trim();
            box.Items.Clear();
            foreach (string s in items) if (q == "" || s.IndexOf(q, StringComparison.OrdinalIgnoreCase) >= 0) box.Items.Add(s);
            UpdateCount();
        }

        void UpdateCount()
        {
            string t = L.T("Записей: ", "Entries: ") + items.Count;
            if (box.Items.Count != items.Count) t += L.T(", найдено: ", ", found: ") + box.Items.Count;
            if (box.SelectedItems.Count > 1) t += L.T(", выбрано: ", ", selected: ") + box.SelectedItems.Count;
            if (dirty) t += L.T("  ·  не сохранено", "  ·  unsaved");
            count.Text = t;
        }

        void OnClosingAsk(object sender, System.ComponentModel.CancelEventArgs e)
        {
            if (!dirty || Saved) return;
            var r = AskW.Show(this, L.T("Сохранить изменения в списке?", "Save changes to the list?"), Title, MessageBoxButton.YesNoCancel, MessageBoxImage.Question);
            if (r == MessageBoxResult.Cancel) { e.Cancel = true; OpenInNotepad = false; return; }
            if (r == MessageBoxResult.Yes && !WriteFile()) { e.Cancel = true; OpenInNotepad = false; }
        }
    }

    // ================= О программе =================
    class AboutW : WinBase
    {
        public const string RepoUrl = "https://github.com/ryxIbtw/ZapretGUI";
        public const string ZapretUrl = "https://github.com/Flowseal/zapret-discord-youtube";
        public const string LicenseUrl = "https://github.com/ryxIbtw/ZapretGUI/blob/main/LICENSE";

        public AboutW(Window owner, string zapretVersion) : base(L.T("О программе", "About"), owner)
        {
            var sp = new StackPanel { Width = 340, Margin = new Thickness(20, 22, 20, 16) };
            sp.Children.Add(new Image { Source = MainWindow.LogoImage(64), Width = 64, Height = 64 });
            var name = W.T("Zapret GUI", W.Status, W.Text, true); name.HorizontalAlignment = HorizontalAlignment.Center; name.Margin = new Thickness(0, 10, 0, 0);
            sp.Children.Add(name);
            var ver = W.T(L.T("Версия ", "Version ") + SelfUpdate.Current.ToString(3) + "  ·  GUI by " + BrandHeader.Author, W.Small, W.Muted);
            ver.HorizontalAlignment = HorizontalAlignment.Center;
            sp.Children.Add(ver);

            var card = new CardBox { Margin = new Thickness(0, 16, 0, 0) };
            var repo = new SettingRowW(L.T("Репозиторий ZapretGUI", "ZapretGUI repository"), false, null, "github.com/ryxIbtw/ZapretGUI", true);
            var zap = new SettingRowW("zapret-discord-youtube", false, null, "by " + BrandHeader.ZapretAuthor + (zapretVersion != "" ? L.T("  ·  установлена v", "  ·  installed v") + zapretVersion : ""), true);
            var lic = new SettingRowW(L.T("Лицензия", "License"), false, null, "MIT  ·  © 2026 " + BrandHeader.Author, true);
            repo.Click += delegate { Open(RepoUrl); }; zap.Click += delegate { Open(ZapretUrl); }; lic.Click += delegate { Open(LicenseUrl); };
            card.Add(repo); card.Add(zap); card.Add(lic);
            sp.Children.Add(card);
            sp.Children.Add(new TextBlock { Text = L.T("Неофициальный интерфейс. Сам zapret-discord-youtube принадлежит его авторам.", "Unofficial GUI. zapret-discord-youtube itself belongs to its authors."),
                TextWrapping = TextWrapping.Wrap, TextAlignment = TextAlignment.Center, Foreground = W.Dim, FontSize = W.Caption, Margin = new Thickness(10, 10, 10, 0) });

            string hash = SelfUpdate.FileSha256(WF.Application.ExecutablePath) ?? "—";
            var hrow = new Grid { Margin = new Thickness(2, 14, 2, 4) };
            hrow.Children.Add(W.T(L.T("SHA256 этого файла", "SHA256 of this file"), W.Caption, W.Muted));
            var copy = new FlatLink(L.T("Копировать", "Copy")) { HorizontalAlignment = HorizontalAlignment.Right };
            copy.Click += delegate { try { Clipboard.SetText(hash); } catch { } copy.Text = L.T("Скопировано", "Copied"); };
            hrow.Children.Add(copy);
            sp.Children.Add(hrow);
            sp.Children.Add(new Border { Background = W.Surface, CornerRadius = new CornerRadius(12), Padding = new Thickness(10, 8, 10, 8),
                Child = new TextBlock { Text = hash.Length == 64 ? hash.Substring(0, 32) + "\n" + hash.Substring(32) : hash, FontFamily = W.MonoFont, FontSize = 11.5,
                    Foreground = W.Text, TextAlignment = TextAlignment.Center } });
            var close = new FlatLink(L.T("Закрыть", "Close")) { HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0, 14, 0, 0) };
            close.Click += delegate { Close(); };
            sp.Children.Add(close);
            Root.Child = sp;
        }

        static void Open(string url) { Unelevated.Open(url); }
    }
}
