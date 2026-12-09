// Большое окно (с 3.0): меню слева и страницы справа. Окно растягивается и запоминает размер.
// Простой режим («одна кнопка») остаётся прежним маленьким окном.
// Страницы «Стратегии», «Статистика», «Диагностика», «Журнал», «О программе» — это содержимое прежних окон,
// встроенное в страницу (WinBase.TakeContent); маленькие вопросы и редакторы по-прежнему открываются окошками.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;

namespace ZapretGui
{
    // Пункт меню слева: значок и подпись; выбранный — подсвечен цветом акцента.
    class NavItem : Clickable
    {
        readonly Border hover;
        readonly Ico icon;
        readonly TextBlock tb;
        readonly Border mark;
        bool on;
        public NavItem(string iconName, string text)
        {
            Height = 40;
            CornerRadius = new CornerRadius(10);
            Margin = new Thickness(0, 0, 0, 2);
            var g = new Grid();
            hover = new Border { Background = W.SurfaceHover, CornerRadius = new CornerRadius(10), Opacity = 0 };
            g.Children.Add(hover);
            mark = new Border { Width = 3, Height = 18, CornerRadius = new CornerRadius(2), Background = W.Accent, HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(2, 0, 0, 0), Opacity = 0 };
            g.Children.Add(mark);
            var row = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(14, 0, 8, 0) };
            icon = new Ico(iconName, 18, W.Muted) { VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(icon);
            tb = W.T(text, W.Body, W.Text);
            tb.Margin = new Thickness(12, 0, 0, 1); tb.VerticalAlignment = VerticalAlignment.Center;
            row.Children.Add(tb);
            g.Children.Add(row);
            Child = g;
            ToolTip = text;
        }
        public bool On
        {
            get { return on; }
            set
            {
                on = value;
                Fx.To(hover, OpacityProperty, on ? 1 : (Hot ? 0.7 : 0), 120);
                mark.Opacity = on ? 1 : 0;
                icon.Brush = on ? W.Accent : W.Muted;
                tb.Foreground = on ? W.Text : W.Text;
                tb.FontWeight = on ? FontWeights.SemiBold : FontWeights.Normal;
            }
        }
        protected override void OnHot(bool h) { if (!on) Fx.To(hover, OpacityProperty, h ? 0.7 : 0, 120); }
    }

    partial class MainWindow
    {
        // Большое окно — всегда, кроме простого режима.
        bool Full { get { return !simple; } }

        string page = "home";
        WinBase pageWin;          // встроенное окно открытой страницы
        Grid extPage;             // страницы, собранные из прежних окон
        readonly Dictionary<string, NavItem> navItems = new Dictionary<string, NavItem>();
        StackPanel recentBox;     // «Последние события» на главной
        Action<string> recentHook;

        static readonly string[][] NavTop = {
            new[] { "home", "power" }, new[] { "strategies", "list" }, new[] { "sites", "globe" },
            new[] { "stats", "chart" }, new[] { "diag", "wrench" }, new[] { "journal", "file" } };
        static readonly string[][] NavBottom = { new[] { "settings", "gear" }, new[] { "about", "info" } };

        static string NavName(string key)
        {
            switch (key)
            {
                case "home": return L.T("Главная", "Home");
                case "strategies": return L.T("Стратегии", "Strategies");
                case "sites": return L.T("Сайты и списки", "Sites and lists");
                case "stats": return L.T("Статистика", "Statistics");
                case "diag": return L.T("Диагностика", "Diagnostics");
                case "journal": return L.T("Журнал", "Event log");
                case "settings": return L.T("Настройки", "Settings");
                default: return L.T("О программе", "About");
            }
        }

        // ---------- размер окна ----------

        void ApplyWindowMode()
        {
            if (!Full)
            {
                MinWidth = 0; MinHeight = 0;
                ResizeMode = ResizeMode.CanMinimize;
                SizeToContent = SizeToContent.WidthAndHeight;
                return;
            }
            var wa = SystemParameters.WorkArea;
            ResizeMode = ResizeMode.CanResize;
            SizeToContent = SizeToContent.Manual;
            MinWidth = Math.Min(860, wa.Width); MinHeight = Math.Min(580, wa.Height);
            double w, h;
            if (!double.TryParse(Prefs.Get("WinW", ""), NumberStyles.Float, CultureInfo.InvariantCulture, out w) || w < MinWidth) w = 1120;
            if (!double.TryParse(Prefs.Get("WinH", ""), NumberStyles.Float, CultureInfo.InvariantCulture, out h) || h < MinHeight) h = 760;
            Width = Math.Min(w, wa.Width); Height = Math.Min(h, wa.Height);
            if (Prefs.Get("WinMax", "0") == "1" && snapPath == null) WindowState = WindowState.Maximized;
        }

        void SaveSize()
        {
            if (!Full || snapPath != null) return;
            Prefs.Set("WinMax", WindowState == WindowState.Maximized ? "1" : "0");
            if (WindowState != WindowState.Normal) return;
            Prefs.Set("WinW", ActualWidth.ToString("0", CultureInfo.InvariantCulture));
            Prefs.Set("WinH", ActualHeight.ToString("0", CultureInfo.InvariantCulture));
        }

        // ---------- каркас ----------

        void BuildFullUi()
        {
            cardYt = cardDc = null; picker = null; todayBar = null; banner = null;
            navItems.Clear();
            var root = new Grid { Background = W.Bg, LayoutTransform = rootScale };
            rootGrid = root;
            rootScale.ScaleX = rootScale.ScaleY = Theme.UiScale;
            root.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            root.ColumnDefinitions.Add(new ColumnDefinition());

            root.Children.Add(BuildSidebar());

            var right = new Grid();
            right.RowDefinitions.Add(new RowDefinition());
            right.RowDefinitions.Add(new RowDefinition { Height = new GridLength(26) });
            Grid.SetColumn(right, 1);
            root.Children.Add(right);

            pages = new Grid { ClipToBounds = true };
            right.Children.Add(pages);
            mainPage = Page(); settingsPage = Page(); welcomePage = Page(); extPage = Page();
            pages.Children.Add(mainPage); pages.Children.Add(settingsPage); pages.Children.Add(welcomePage); pages.Children.Add(extPage);
            CreateRows();
            BuildPanelPage();
            BuildSettingsPage();
            BuildWelcomePage();

            hint = W.T("", W.Small, W.Muted);
            hint.HorizontalAlignment = HorizontalAlignment.Center;
            hint.VerticalAlignment = VerticalAlignment.Center;
            hint.Margin = new Thickness(16, 0, 16, 4);
            Grid.SetRow(hint, 1);
            right.Children.Add(hint);

            Content = root;
            if (page == "settings") settingsOpen = true;
            ShowPage(false);
        }

        FrameworkElement BuildSidebar()
        {
            var side = new Border { Width = 232, Background = W.Surface, BorderBrush = W.Line, BorderThickness = new Thickness(0, 0, 1, 0) };
            var dock = new DockPanel { Margin = new Thickness(12, 14, 12, 12), LastChildFill = false };

            var brand = new BrandHeader { Margin = new Thickness(8, 0, 0, 18) };
            DockPanel.SetDock(brand, Dock.Top);
            dock.Children.Add(brand);
            foreach (var n in NavTop)
            {
                var it = NavButton(n[0], n[1]);
                DockPanel.SetDock(it, Dock.Top);
                dock.Children.Add(it);
            }

            // низ: версия, тема, настройки, о программе
            var foot = new Grid { Margin = new Thickness(4, 10, 0, 0) };
            version = W.T("", W.Small, W.Dim);
            version.VerticalAlignment = VerticalAlignment.Center;
            version.TextTrimming = TextTrimming.CharacterEllipsis;
            version.MouseLeftButtonUp += delegate { if (newVersion != null) UpdateZapret(); };
            foot.Children.Add(version);
            var btns = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right };
            gear = new IconButton("gear");   // в большом окне настройки — пункт меню; кнопка нужна для общего кода
            gear.Visibility = Visibility.Collapsed;
            themeBtn = new IconButton(Theme.IsLight ? "sun" : "moon");
            themeBtn.ToolTip = L.T("Светлая или тёмная тема", "Light or dark theme");
            themeBtn.Click += delegate { SetThemeMode(Theme.IsLight ? (Theme.Flavor == "warm" ? "amoled" : "dark") : (Theme.Flavor == "amoled" ? "warm" : "light")); };
            btns.Children.Add(gear); btns.Children.Add(themeBtn);
            foot.Children.Add(btns);
            DockPanel.SetDock(foot, Dock.Bottom);
            dock.Children.Add(foot);
            var status = BuildSideStatus();
            DockPanel.SetDock(status, Dock.Bottom);
            dock.Children.Add(status);
            for (int i = NavBottom.Length - 1; i >= 0; i--)
            {
                var it = NavButton(NavBottom[i][0], NavBottom[i][1]);
                DockPanel.SetDock(it, Dock.Bottom);
                dock.Children.Add(it);
            }
            side.Child = dock;
            return side;
        }

        // ---------- состояние внизу меню: видно на любой странице (в том числе ход подбора) ----------

        System.Windows.Shapes.Ellipse sideDot;
        TextBlock sideTitle, sideSub;
        Grid sideBar;
        ScaleTransform sideFill;
        FlatLink sideStop;
        Pill stratPickBtn;   // «Подобрать стратегию» на странице «Стратегии»

        FrameworkElement BuildSideStatus()
        {
            var card = new Clickable { Background = W.Bg, CornerRadius = new CornerRadius(12), Padding = new Thickness(12, 10, 12, 10), Margin = new Thickness(0, 8, 0, 8) };
            card.Click += delegate { if (page != "home") Navigate("home"); };
            card.ToolTip = L.T("Открыть главную", "Open Home");
            var sp = new StackPanel();
            var row = new StackPanel { Orientation = Orientation.Horizontal };
            sideDot = new System.Windows.Shapes.Ellipse { Width = 8, Height = 8, Fill = W.Dim, VerticalAlignment = VerticalAlignment.Center };
            row.Children.Add(sideDot);
            sideTitle = W.T("", W.Small, W.Text, true); sideTitle.Margin = new Thickness(8, 0, 0, 1); sideTitle.TextTrimming = TextTrimming.CharacterEllipsis;
            row.Children.Add(sideTitle);
            sp.Children.Add(row);
            sideSub = W.T("", W.Caption, W.Muted); sideSub.Margin = new Thickness(16, 2, 0, 0); sideSub.TextTrimming = TextTrimming.CharacterEllipsis;
            sp.Children.Add(sideSub);
            sideBar = new Grid { Height = 4, Margin = new Thickness(0, 8, 0, 0), Visibility = Visibility.Collapsed };
            sideBar.Children.Add(new Border { Background = W.Knob, CornerRadius = new CornerRadius(2) });
            sideFill = new ScaleTransform(0, 1);
            sideBar.Children.Add(new Border { Background = W.Accent, CornerRadius = new CornerRadius(2), RenderTransform = sideFill });
            sp.Children.Add(sideBar);
            sideStop = new FlatLink(L.T("Остановить подбор", "Stop the test")) { Margin = new Thickness(0, 6, 0, 0), Visibility = Visibility.Collapsed, HorizontalAlignment = HorizontalAlignment.Left };
            sideStop.Click += delegate { if (picking) TogglePower(); };
            sp.Children.Add(sideStop);
            card.Child = sp;
            return card;
        }

        // Вызывается из UpdateUi.
        void SyncSidebar()
        {
            if (!Full || sideTitle == null) return;
            string t = panelTitle != null ? panelTitle.Text : statusText;
            Brush b = panelTitle != null ? panelTitle.Foreground : statusBrush;
            if (picking)
            {
                sideTitle.Text = busyText ?? L.T("Подбор…", "Testing…");
                sideSub.Text = cancelPick ? L.T("останавливаю…", "stopping…") : (pickName ?? "");
                sideDot.Fill = W.Warn;
                sideBar.Visibility = Visibility.Visible;
                sideFill.ScaleX = Math.Max(0.02, Math.Min(1, pickProgress));
                sideStop.Visibility = cancelPick ? Visibility.Collapsed : Visibility.Visible;
            }
            else
            {
                sideTitle.Text = busy ? (busyText ?? t) : t;
                sideSub.Text = busy ? "" : (running ? selected : "");
                sideDot.Fill = busy ? W.Warn : running ? b : W.Dim;
                sideBar.Visibility = Visibility.Collapsed;
                sideStop.Visibility = Visibility.Collapsed;
            }
            sideTitle.ToolTip = sideTitle.Text; sideSub.ToolTip = sideSub.Text;
            if (stratPickBtn != null)
                stratPickBtn.Text = picking ? (cancelPick ? L.T("Останавливаю…", "Stopping…") : L.T("Остановить подбор · ", "Stop the test · ") + (int)Math.Round(pickProgress * 100) + "%")
                                            : L.T("Подобрать стратегию", "Find a strategy");
        }

        NavItem NavButton(string key, string icon)
        {
            var it = new NavItem(icon, NavName(key));
            it.Click += delegate
            {
                if (welcomeActive) DismissWelcome();
                Navigate(key);
            };
            navItems[key] = it;
            return it;
        }

        static ScrollViewer Scroll(FrameworkElement content)
        {
            return new ScrollViewer { Content = content, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
        }

        // ---------- переходы ----------

        internal void Navigate(string key)
        {
            if (!Full) return;
            if (busy && key != "home" && key != "journal" && key != "stats" && key != "about" && !(picking && key == "strategies")) { Toast(L.T("Подождите, программа занята", "Please wait, the app is busy")); return; }
            if (pageWin != null) { var old = pageWin; pageWin = null; try { old.ReleaseEmbedded(); } catch { } }
            extPage.Children.Clear();
            stratPickBtn = null;
            page = key;
            settingsOpen = key == "settings";
            Grid show;
            if (key == "home") show = mainPage;
            else if (key == "settings") show = settingsPage;
            else
            {
                show = extPage;
                FrameworkElement content = null;
                try { content = BuildExtPage(key); }
                catch (Exception ex) { content = W.T(ex.Message, W.Body, W.Danger); }
                if (content != null) extPage.Children.Add(content);
            }
            foreach (var g in new[] { mainPage, settingsPage, welcomePage, extPage }) if (g != show) g.Visibility = Visibility.Collapsed;
            Fx.Set((TranslateTransform)show.RenderTransform, TranslateTransform.XProperty, 0);
            show.Visibility = Visibility.Visible;
            if (!Fx.Off && IsVisible) { show.Opacity = 0; Fx.To(show, OpacityProperty, 1, 160); } else show.Opacity = 1;
            foreach (var kv in navItems) kv.Value.On = kv.Key == key;
            if (pageWin != null) { var pw = pageWin; Dispatcher.BeginInvoke((Action)delegate { if (pageWin == pw) pw.PageShown(); }); }
            UpdateUi();
        }

        FrameworkElement BuildExtPage(string key)
        {
            WinBase w = null;
            switch (key)
            {
                case "strategies": w = new StrategiesW(this); break;
                case "stats": w = new StatsW(this, snapPath != null ? StatsSource : Stats.Load); break;
                case "diag": w = new DiagW(this, z); break;
                case "journal": w = new JournalW(this, JournalHeader); break;
                case "about": return BuildAboutPage();
                case "sites": return BuildSitesPage();
            }
            if (w == null) return null;
            return Embed(w, key == "strategies" ? StrategiesExtras() : null);
        }

        // Содержимое окна — на страницу; «Готово» / «Закрыть» возвращают на главную.
        FrameworkElement Embed(WinBase w, FrameworkElement extra)
        {
            pageWin = w;
            w.EmbedClose = () => Navigate("home");
            var c = w.TakeContent();
            if (c is ScrollViewer)   // окно уже со своей прокруткой (статистика)
            {
                var sv = (ScrollViewer)c;
                c = sv.Content as FrameworkElement;
                sv.Content = null;
            }
            if (c == null) return null;
            c.Margin = new Thickness(28, 18, 28, 20);
            // кнопки страницы — сразу под заголовком и пояснением окна
            var sp = c as StackPanel;
            if (extra != null) { if (sp != null && sp.Children.Count >= 2) sp.Children.Insert(2, extra); else if (sp != null) sp.Children.Add(extra); }
            return Scroll(LeftMax(c, 1000));
        }

        // Тянется по ширине окна, но не шире max, и прижат влево (как страницы настроек в Windows).
        static FrameworkElement LeftMax(FrameworkElement e, double max)
        {
            var host = new Grid();
            e.HorizontalAlignment = HorizontalAlignment.Left;
            host.Children.Add(e);
            host.SizeChanged += delegate
            {
                double w = host.ActualWidth - e.Margin.Left - e.Margin.Right;
                if (w > 0) e.Width = Math.Min(max, w);
            };
            return host;
        }

        // ---------- страница «Стратегии»: над списком — подбор и прошлые результаты ----------

        FrameworkElement StrategiesExtras()
        {
            var bar = new WrapPanel { Margin = new Thickness(0, 0, 0, 8) };
            var pick = new Pill(L.T("Подобрать стратегию", "Find a strategy"), false, 36) { Margin = new Thickness(0, 0, 10, 6) };
            pick.Click += delegate { if (picking) TogglePower(); else AutoPick(); };   // во время подбора — «Остановить»
            stratPickBtn = pick;
            var last = new Pill(L.T("Результаты прошлого подбора", "Last test results"), true, 36) { Margin = new Thickness(0, 0, 10, 6) };
            last.Click += delegate { ShowLastPick(); };
            var targets = new Pill(L.T("Сайты для проверки…", "Test sites…"), true, 36) { Margin = new Thickness(0, 0, 10, 6) };
            targets.Click += delegate { EditTargets(); };
            var more = new Pill(L.T("Ещё…", "More…"), true, 36) { Margin = new Thickness(0, 0, 10, 6) };
            more.Click += delegate
            {
                var m = WMenu.Create();
                var sub = WMenu.Sub(m, L.T("Стратегии", "Strategies"));
                MoreStrategyItems(sub);
                foreach (var it in sub.Items.Cast<object>().ToList()) { sub.Items.Remove(it); m.Items.Add(it); }
                m.Items.Remove(sub);
                WMenu.ShowBelow(m, more);
            };
            bar.Children.Add(pick); bar.Children.Add(last); bar.Children.Add(targets); bar.Children.Add(more);
            return bar;
        }

        // ---------- страница «Сайты и списки» ----------

        FrameworkElement BuildSitesPage()
        {
            var sp = new StackPanel { Margin = new Thickness(28, 18, 28, 20) };
            sp.Children.Add(W.T(NavName("sites"), W.Title, W.Text, true));
            var lead = W.T(L.T("Какие сайты идут через обход, а какие нет. После изменения списка программа предложит перезапустить обход.",
                "Which sites go through the bypass and which don't. After you change a list, the app offers to restart the bypass."), W.Small, W.Muted);
            lead.TextWrapping = TextWrapping.Wrap; lead.Margin = new Thickness(0, 4, 0, 14);
            sp.Children.Add(lead);

            // «Проверить сайт» — прямо на странице
            var check = new CheckSiteW(this);
            pageWin = check;
            check.EmbedClose = () => Navigate("home");
            var cc = check.TakeContent();
            if (cc != null)
            {
                cc.Margin = new Thickness(0);
                sp.Children.Add(new Border { Background = W.Surface, CornerRadius = new CornerRadius(14), Padding = new Thickness(16, 12, 16, 12), Child = cc });
            }

            sp.Children.Add(Section(L.T("Мои списки", "My lists")));
            var lists = new CardBox();
            var mine = new SettingRowW(L.T("Мои домены", "My domains"), false, "list", L.T("эти сайты тоже идут через обход", "these sites also go through the bypass"), true);
            mine.Click += delegate { EditList("list-general-user.txt"); };
            var excl = new SettingRowW(L.T("Исключения", "Exclusions"), false, "x", L.T("эти сайты обход не трогает", "the bypass leaves these sites alone"), true);
            excl.Click += delegate { EditList("list-exclude-user.txt"); };
            var ipx = new SettingRowW(L.T("IP-исключения", "IP exclusions"), false, "x", L.T("эти IP-адреса обход не трогает", "the bypass leaves these IPs alone"), true);
            ipx.Click += delegate { EditList("ipset-exclude-user.txt"); };
            var clip = new SettingRowW(L.T("Добавить сайт из буфера обмена", "Add a site from the clipboard"), false, "download", L.T("скопируйте ссылку и нажмите", "copy a link and click"), true);
            clip.Click += delegate { AddFromClipboard(); };
            lists.Add(mine); lists.Add(excl); lists.Add(ipx); lists.Add(clip);
            sp.Children.Add(lists);

            sp.Children.Add(Section("IPSet"));
            var ip = new CardBox();
            var upd = new SettingRowW(L.T("Обновить список IPSet", "Update the IPSet list"), false, "download", L.T("свежий список адресов от Flowseal", "a fresh address list from Flowseal"), true);
            upd.Click += delegate { UpdateIpset(); };
            ip.Add(upd);
            sp.Children.Add(ip);
            var note = W.T(L.T("Режим IPSet и еженедельное обновление списка — в «Настройки» → «Обход».", "The IPSet mode and the weekly list update are in Settings → Bypass."), W.Caption, W.Dim);
            note.Margin = new Thickness(4, 6, 0, 0);
            sp.Children.Add(note);
            return Scroll(LeftMax(sp, 900));
        }

        static TextBlock Section(string text)
        {
            var t = W.T(text, W.BodyStrong, W.Text, true);
            t.Margin = new Thickness(4, 18, 0, 8);
            return t;
        }

        // ---------- страница «О программе» ----------

        FrameworkElement BuildAboutPage()
        {
            // своя раскладка, как у остальных страниц: заголовок слева, карточки во всю ширину
            // (окно «О программе» в простом режиме — прежнее, по центру)
            var sp = new StackPanel { Margin = new Thickness(28, 18, 28, 20) };
            sp.Children.Add(W.T(NavName("about"), W.Title, W.Text, true));

            // программа: логотип, название, версии
            var head = new Grid { Margin = new Thickness(0, 14, 0, 0) };
            head.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            head.ColumnDefinitions.Add(new ColumnDefinition());
            head.Children.Add(new Image { Source = LogoImage(52), Width = 52, Height = 52, VerticalAlignment = VerticalAlignment.Center });
            var names = new StackPanel { Margin = new Thickness(14, 0, 0, 0), VerticalAlignment = VerticalAlignment.Center };
            names.Children.Add(W.T("Zapret GUI", W.Status, W.Text, true));
            string zv = z.LocalVersion;
            names.Children.Add(W.T(L.T("Версия ", "Version ") + SelfUpdate.Current.ToString(3) + "  ·  zapret " + (zv != "" ? "v" + zv : "—") + "  ·  GUI by " + BrandHeader.Author, W.Small, W.Muted));
            Grid.SetColumn(names, 1); head.Children.Add(names);
            sp.Children.Add(head);

            sp.Children.Add(Section(L.T("Ссылки", "Links")));
            var links = new CardBox();
            var repo = new SettingRowW(L.T("Репозиторий ZapretGUI", "ZapretGUI repository"), false, "globe", "github.com/ryxIbtw/ZapretGUI", true);
            repo.Click += delegate { Unelevated.Open(AboutW.RepoUrl); };
            var zap = new SettingRowW("zapret-discord-youtube", false, "globe", "by " + BrandHeader.ZapretAuthor + (zv != "" ? L.T("  ·  установлена v", "  ·  installed v") + zv : ""), true);
            zap.Click += delegate { Unelevated.Open(AboutW.ZapretUrl); };
            var lic = new SettingRowW(L.T("Лицензия", "License"), false, "file", "MIT  ·  © 2026 " + BrandHeader.Author, true);
            lic.Click += delegate { Unelevated.Open(AboutW.LicenseUrl); };
            links.Add(repo); links.Add(zap); links.Add(lic);
            sp.Children.Add(links);
            var note = W.T(L.T("Неофициальный интерфейс. Сам zapret-discord-youtube принадлежит его авторам.", "Unofficial GUI. zapret-discord-youtube itself belongs to its authors."), W.Caption, W.Dim);
            note.Margin = new Thickness(4, 6, 0, 0);
            sp.Children.Add(note);

            // проверка файла: SHA256 и подлинность сборки
            sp.Children.Add(Section(L.T("Проверка файла", "File check")));
            string hash = SelfUpdate.FileSha256(System.Windows.Forms.Application.ExecutablePath) ?? "—";
            var hcard = new Border { Background = W.Surface, CornerRadius = new CornerRadius(14), Padding = new Thickness(16, 12, 14, 12) };
            var hg = new Grid();
            hg.ColumnDefinitions.Add(new ColumnDefinition());
            hg.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            var htexts = new StackPanel();
            htexts.Children.Add(W.T(L.T("SHA256 этого файла", "SHA256 of this file"), W.Caption, W.Muted));
            htexts.Children.Add(new TextBlock { Text = hash, FontFamily = W.MonoFont, FontSize = 12, Foreground = W.Text, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 4, 0, 0) });
            var vh = W.T(L.T("Подлинность сборки: gh attestation verify ZapretGUI.exe -R ryxIbtw/ZapretGUI", "Build provenance: gh attestation verify ZapretGUI.exe -R ryxIbtw/ZapretGUI"), W.Caption, W.Dim);
            vh.Margin = new Thickness(0, 6, 0, 0); vh.TextWrapping = TextWrapping.Wrap;
            htexts.Children.Add(vh);
            hg.Children.Add(htexts);
            var copy = new FlatLink(L.T("Копировать", "Copy")) { VerticalAlignment = VerticalAlignment.Top, Margin = new Thickness(12, 0, 0, 0) };
            copy.Click += delegate { try { Clipboard.SetText(hash); } catch { } copy.Text = L.T("Скопировано", "Copied"); };
            Grid.SetColumn(copy, 1); hg.Children.Add(copy);
            hcard.Child = hg;
            sp.Children.Add(hcard);

            sp.Children.Add(Section(L.T("Помощь", "Help")));
            var help = new CardBox();
            var faq = new SettingRowW(L.T("Справка: частые вопросы", "Help: common questions"), false, "help", "", true);
            faq.Click += delegate { new HelpW(this).ShowDialog(); };
            var rep = new SettingRowW(L.T("Сообщить о проблеме", "Report a problem"), false, "alert", L.T("журнал и сведения о системе — в один клик", "log and system info in one click"), true);
            rep.Click += delegate { ShowReport(); };
            var disc = new SettingRowW(L.T("Обсуждения на GitHub", "Discussions on GitHub"), false, "chat", "", true);
            disc.Click += delegate { Shell(HelpW.DiscussionsUrl, null); };
            var classic = new SettingRowW(L.T("Классическое меню zapret (service.bat)", "Classic zapret menu (service.bat)"), false, "list", "", true);
            classic.Click += delegate { OpenServiceBat(); };
            var folder = new SettingRowW(L.T("Открыть папку zapret", "Open the zapret folder"), false, "file", z.Root, true);
            folder.Click += delegate { Shell("explorer.exe", "\"" + z.Root + "\""); };
            help.Add(faq); help.Add(rep); help.Add(disc); help.Add(classic); help.Add(folder);
            sp.Children.Add(help);
            return Scroll(LeftMax(sp, 900));
        }

        // ---------- «Последние события» на главной ----------

        FrameworkElement BuildRecent()
        {
            var card = new Clickable { Background = W.Surface, CornerRadius = new CornerRadius(14), Padding = new Thickness(14, 10, 14, 10), Margin = new Thickness(0, 10, 0, 0) };
            card.Click += delegate { Navigate("journal"); };
            var sp = new StackPanel();
            var head = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0, 0, 0, 6) };
            head.Children.Add(new Ico("file", 15, W.Muted) { VerticalAlignment = VerticalAlignment.Center });
            var t = W.T(L.T("Последние события", "Recent events"), W.Body, W.Text); t.Margin = new Thickness(7, 0, 0, 1);
            head.Children.Add(t);
            sp.Children.Add(head);
            recentBox = new StackPanel();
            sp.Children.Add(recentBox);
            card.Child = sp;
            FillRecent();
            if (recentHook != null) Journal.Added -= recentHook;
            recentHook = line => Post(FillRecent);
            Journal.Added += recentHook;
            return card;
        }

        void FillRecent()
        {
            if (recentBox == null) return;
            recentBox.Children.Clear();
            var lines = Journal.Read();
            if (snapPath != null)   // снимок окна: выдуманные события, а не настоящий журнал (в нём бывают пути с именем пользователя)
            {
                string d = DateTime.Today.ToString("dd.MM.yyyy");
                lines = new List<string> {
                    d + " 09:12:40   " + L.T("Программа запущена, ZapretGUI v", "App started, ZapretGUI v") + SelfUpdate.Current.ToString(3) + L.T(", zapret v2.0.0 · обход выключен", ", zapret v2.0.0 · bypass off"),
                    d + " 09:12:47   " + L.T("Обход включён: general (ALT) (служба)", "Bypass on: general (ALT) (service)"),
                    d + " 09:12:49   " + L.T("Доступность: YouTube 3/3, Discord 3/3", "Availability: YouTube 3/3, Discord 3/3"),
                    d + " 13:05:02   YouTube WS: ws-disorder",
                    d + " 15:30:18   " + L.T("Стратегия сменена: general (ALT) → general (FAKE TLS AUTO ALT)", "Strategy changed: general (ALT) → general (FAKE TLS AUTO ALT)"),
                    d + " 15:30:21   " + L.T("Доступность: YouTube 3/3, Discord 3/3", "Availability: YouTube 3/3, Discord 3/3") };
            }
            foreach (string l in lines.Skip(Math.Max(0, lines.Count - 6)).Reverse())
            {
                // «07.12.2026 22:24:04   текст» → «22:24  текст»
                string time = l.Length > 16 ? l.Substring(11, 5) : "";
                string text = l.Length > 22 ? l.Substring(22).Trim() : l;
                var row = new Grid { Margin = new Thickness(0, 2, 0, 2) };
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(50) });
                row.ColumnDefinitions.Add(new ColumnDefinition());
                row.Children.Add(W.T(time, W.Small, W.Dim));
                var tx = W.T(text, W.Small, W.Muted); tx.TextTrimming = TextTrimming.CharacterEllipsis; tx.ToolTip = text;
                Grid.SetColumn(tx, 1); row.Children.Add(tx);
                recentBox.Children.Add(row);
            }
            if (lines.Count == 0) recentBox.Children.Add(W.T(L.T("Пока пусто", "Nothing yet"), W.Small, W.Dim));
        }
    }
}
