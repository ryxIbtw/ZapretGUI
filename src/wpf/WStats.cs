// Окно «Статистика»: когда YouTube и Discord работали, на какой стратегии, и сводка по стратегиям.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media;

namespace ZapretGui
{
    // Полоса из отрезков (сервис или стратегия) с подсказкой при наведении.
    class StatBar : FrameworkElement
    {
        List<StatSeg> segs = new List<StatSeg>();
        List<DateTime> dividers = new List<DateTime>();
        DateTime from, to;
        bool strategyBand, withDate;
        readonly Dictionary<string, int> strategyIndex = new Dictionary<string, int>();
        readonly ToolTip tip = new ToolTip();

        public StatBar(bool strategy)
        {
            strategyBand = strategy;
            Height = 20;
            tip.PlacementTarget = this;
            tip.Placement = PlacementMode.Relative;
            MouseMove += (s, e) => Hover(e.GetPosition(this).X);
            MouseLeave += delegate { tip.IsOpen = false; };
        }

        public void Set(List<StatSeg> s, DateTime f, DateTime t, List<DateTime> div, bool date)
        {
            segs = s; from = f; to = t; dividers = div; withDate = date;
            strategyIndex.Clear();
            foreach (var x in segs)
                if (x.Kind == 3 && !strategyIndex.ContainsKey(x.Strategy)) strategyIndex[x.Strategy] = strategyIndex.Count;
            InvalidateVisual();
        }

        double X(DateTime t) { return (t - from).TotalSeconds / Math.Max(1, (to - from).TotalSeconds) * ActualWidth; }

        Brush BrushOf(StatSeg s)
        {
            if (s.Kind == -1 || s.Kind == 1 || s.Kind == 2) return W.Knob;
            if (s.Kind == 4) return W.Warn;
            if (s.Kind == 5) return W.Danger;
            if (!strategyBand) return W.Good;
            int i;
            strategyIndex.TryGetValue(s.Strategy, out i);
            return new SolidColorBrush(W.A(W.Accent.Color, i % 2 == 0 ? 0.42 : 0.22));
        }

        protected override void OnRender(DrawingContext dc)
        {
            double w = ActualWidth, h = ActualHeight;
            if (w <= 0) return;
            var rect = new Rect(0, 0, w, h);
            dc.PushClip(new RectangleGeometry(rect, 5, 5));
            dc.DrawRectangle(W.Bg, null, rect);
            foreach (var s in segs)
            {
                if (s.Kind == 0 || (strategyBand && s.Kind != 3)) continue;
                double x0 = X(s.From), x1 = X(s.To);
                if (x1 - x0 < 1) x1 = x0 + 1;
                dc.DrawRectangle(BrushOf(s), null, new Rect(x0, 0, x1 - x0, h));
                if (strategyBand && x1 - x0 > 30)
                {
                    var ft = Text(s.Strategy, W.Text);
                    ft.MaxTextWidth = x1 - x0 - 8; ft.MaxLineCount = 1; ft.Trimming = TextTrimming.CharacterEllipsis;
                    dc.DrawText(ft, new Point(x0 + 5, (h - ft.Height) / 2));
                }
            }
            var pen = new Pen(W.Surface, 1);
            foreach (var d in dividers) { double x = Math.Round(X(d)) + 0.5; dc.DrawLine(pen, new Point(x, 0), new Point(x, h)); }
            dc.Pop();
        }

        internal static FormattedText Text(string s, Brush b)
        {
#pragma warning disable 618
            return new FormattedText(s ?? "", CultureInfo.CurrentUICulture, FlowDirection.LeftToRight,
                new Typeface(W.SmallFont, FontStyles.Normal, FontWeights.Normal, FontStretches.Normal), W.Caption, b);
#pragma warning restore 618
        }

        void Hover(double x)
        {
            StatSeg hit = null;
            foreach (var s in segs)
            {
                if (s.Kind == 0 || (strategyBand && s.Kind != 3)) continue;
                double x0 = X(s.From), x1 = Math.Max(X(s.To), x0 + 1);
                if (x >= x0 - 1 && x <= x1 + 1) { hit = s; break; }
            }
            if (hit == null) { tip.IsOpen = false; return; }
            string fmt = withDate ? "dd.MM HH:mm" : "HH:mm";
            string when = hit.From.ToString(fmt) + " – " + hit.To.ToString(withDate && hit.To.Date == hit.From.Date ? "HH:mm" : fmt);
            string what;
            if (strategyBand) what = hit.Strategy;
            else
            {
                what = hit.Kind == -1 ? L.T("проверка шла через VPN — не считается", "checked through a VPN — not counted") : hit.Kind == 1 ? L.T("обход выключен", "bypass off") : hit.Kind == 2 ? L.T("нет интернета", "no internet") :
                       hit.Kind == 3 ? L.T("работает", "working") : hit.Kind == 4 ? L.T("работает частично", "partly working") : L.T("не открывается", "unreachable");
                if (hit.AvgMs >= 0) what += "  ·  " + hit.AvgMs + L.T(" мс", " ms");
            }
            tip.Content = when + "\n" + what;
            tip.HorizontalOffset = x + 12;
            tip.VerticalOffset = ActualHeight + 4;
            if (!tip.IsOpen) tip.IsOpen = true;
        }
    }

    // Подписи времени под полосами.
    class StatAxis : FrameworkElement
    {
        List<Tuple<DateTime, string>> ticks = new List<Tuple<DateTime, string>>();
        DateTime from, to;
        public StatAxis() { Height = 16; }
        public void Set(List<Tuple<DateTime, string>> t, DateTime f, DateTime e) { ticks = t; from = f; to = e; InvalidateVisual(); }
        protected override void OnRender(DrawingContext dc)
        {
            double w = ActualWidth;
            if (ticks.Count == 0) return;
            var texts = ticks.Select(t => StatBar.Text(t.Item2, W.Dim)).ToList();
            var xs = new double[ticks.Count];
            for (int i = 0; i < xs.Length; i++)
            {
                double x = (ticks[i].Item1 - from).TotalSeconds / Math.Max(1, (to - from).TotalSeconds) * w - texts[i].Width / 2;
                xs[i] = Math.Max(0, Math.Min(w - texts[i].Width, x));
            }
            // подписи налезают — показать каждую вторую, третью…; отсчёт справа, чтобы последняя дата была видна всегда
            int step = 1, last = xs.Length - 1;
            for (; step < xs.Length; step++)
            {
                bool fits = true;
                for (int i = last; i - step >= 0; i -= step) if (xs[i - step] + texts[i - step].Width + 6 > xs[i]) fits = false;
                if (fits) break;
            }
            for (int i = last; i >= 0; i -= step) dc.DrawText(texts[i], new Point(xs[i], 2));
        }
    }

    // Переключатель «Сегодня / Неделя / Месяц».
    class RangeTab : Clickable
    {
        readonly TextBlock tb;
        bool on;
        public RangeTab(string text)
        {
            CornerRadius = new CornerRadius(8);
            Padding = new Thickness(12, 4, 12, 5);
            tb = W.T(text, W.Small, W.Muted);
            Child = tb;
        }
        public string Text { get { return tb.Text; } set { tb.Text = value; } }
        public bool On { get { return on; } set { on = value; Background = on ? (Brush)W.Knob : Brushes.Transparent; tb.Foreground = on ? W.Text : W.Muted; } }
        protected override void OnHot(bool h) { if (!on) tb.Foreground = h ? W.Text : W.Muted; }
    }

    // Линия среднего пинга по времени.
    class PingChart : FrameworkElement
    {
        double[] data = new double[0];
        public PingChart() { Height = 64; }
        public void Set(double[] d) { data = d; InvalidateVisual(); }
        public double Max { get { double m = 0; foreach (var v in data) if (v > m) m = v; return m; } }
        protected override void OnRender(DrawingContext dc)
        {
            double w = Math.Max(1, ActualWidth - 46), h = ActualHeight;   // справа — место для подписи, чтобы линия на неё не налезала
            dc.DrawRectangle(Brushes.Transparent, null, new Rect(0, 0, ActualWidth, h));
            double max = Math.Max(50, Max * 1.15);
            var pen = new Pen(W.Accent, 1.6) { LineJoin = PenLineJoin.Round };
            var grid = new Pen(W.Line, 1);
            dc.DrawLine(grid, new Point(0, h - 0.5), new Point(w, h - 0.5));
            dc.DrawLine(grid, new Point(0, h / 2), new Point(w, h / 2));
            var lbl = StatBar.Text(Math.Round(max / 2) + L.T(" мс", " ms"), W.Dim);
            dc.DrawText(lbl, new Point(ActualWidth - lbl.Width, (h - lbl.Height) / 2));
            if (data.Length == 0) return;
            double step = w / data.Length;
            Point? prev = null;
            for (int i = 0; i < data.Length; i++)
            {
                if (data[i] < 0) { prev = null; continue; }   // нет данных — разрыв линии
                var p = new Point(step * (i + 0.5), h - 2 - (h - 4) * Math.Min(1, data[i] / max));
                if (prev != null) dc.DrawLine(pen, prev.Value, p); else dc.DrawEllipse(W.Accent, null, p, 1.4, 1.4);
                prev = p;
            }
        }
    }

    // Столбики: в какие часы суток чаще перебои.
    class HourBars : FrameworkElement
    {
        double[] data = new double[24];
        readonly ToolTip tip = new ToolTip();
        public HourBars()
        {
            Height = 70;
            tip.PlacementTarget = this; tip.Placement = PlacementMode.Relative;
            MouseMove += (s, e) =>
            {
                double x = e.GetPosition(this).X;
                int hr = (int)(x / Math.Max(1, ActualWidth) * 24);
                if (hr < 0 || hr > 23) return;
                tip.Content = hr.ToString("00") + ":00–" + ((hr + 1) % 24).ToString("00") + ":00  ·  " +
                    HourBars.Share(data[hr]);
                tip.HorizontalOffset = x + 12; tip.VerticalOffset = ActualHeight;
                tip.IsOpen = true;
            };
            MouseLeave += delegate { tip.IsOpen = false; };
        }
        public void Set(double[] d) { data = d; InvalidateVisual(); }
        // Текст подсказки: доля времени с перебоями.
        internal static string Share(double v)
        {
            if (v < 0) return L.T("нет данных", "no data");
            if (v == 0) return L.T("без перебоев", "no problems");
            return L.T("перебои ", "problems ") + (v < 0.01 ? L.T("меньше 1", "under 1") : Math.Round(v * 100).ToString()) + L.T("% времени", "% of the time");
        }
        // «Всё хорошо» — приглушённый зелёный, как «работает» на полосах.
        internal static Brush Calm { get { return new SolidColorBrush(W.A(W.Good.Color, 0.28)); } }
        protected override void OnRender(DrawingContext dc)
        {
            double w = ActualWidth, h = ActualHeight - 14;
            dc.DrawRectangle(Brushes.Transparent, null, new Rect(0, 0, w, ActualHeight));
            double bw = w / 24;
            for (int i = 0; i < 24; i++)
            {
                double v = data[i];
                var r = new Rect(i * bw + 1.5, 0, Math.Max(1, bw - 3), h);
                dc.DrawRoundedRectangle(W.Bg, null, r, 3, 3);
                if (v >= Stats.Noticeable)
                {
                    double bh = Math.Max(3, h * Math.Min(1, v * 4));   // 25% времени с перебоями — полный столбик
                    dc.DrawRoundedRectangle(v >= 0.1 ? W.Danger : W.Warn, null, new Rect(r.X, h - bh, r.Width, bh), 3, 3);
                }
                else if (v >= 0) dc.DrawRoundedRectangle(Calm, null, new Rect(r.X, h - 3, r.Width, 3), 1.5, 1.5);
                if (i % 3 == 0) dc.DrawText(StatBar.Text(i.ToString("00"), W.Dim), new Point(i * bw + 1, h + 1));
            }
        }
    }

    // Карта «день недели × час»: чем краснее клетка, тем чаще в это время перебои.
    class WeekHeat : FrameworkElement
    {
        double[,] data = new double[7, 24];
        readonly ToolTip tip = new ToolTip();
        const double LabelW = 26;
        public WeekHeat()
        {
            Height = 7 * 15 + 16;
            tip.PlacementTarget = this; tip.Placement = PlacementMode.Relative;
            MouseMove += (s, e) =>
            {
                var p = e.GetPosition(this);
                double cw = (ActualWidth - LabelW) / 24;
                int h = (int)((p.X - LabelW) / cw), d = (int)(p.Y / 15);
                if (h < 0 || h > 23 || d < 0 || d > 6) { tip.IsOpen = false; return; }
                double v = data[d, h];
                tip.Content = Day(d, true) + ", " + h.ToString("00") + ":00–" + ((h + 1) % 24).ToString("00") + ":00  ·  " +
                    HourBars.Share(v);
                tip.HorizontalOffset = p.X + 12; tip.VerticalOffset = p.Y + 14; tip.IsOpen = true;
            };
            MouseLeave += delegate { tip.IsOpen = false; };
        }
        static string Day(int d, bool full)
        {
            string[] ru = full ? new[] { "Понедельник", "Вторник", "Среда", "Четверг", "Пятница", "Суббота", "Воскресенье" } : new[] { "Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс" };
            string[] en = full ? new[] { "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday" } : new[] { "Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun" };
            return L.En ? en[d] : ru[d];
        }
        public void Set(double[,] d) { data = d; InvalidateVisual(); }
        protected override void OnRender(DrawingContext dc)
        {
            double w = ActualWidth;
            dc.DrawRectangle(Brushes.Transparent, null, new Rect(0, 0, w, ActualHeight));
            double cw = (w - LabelW) / 24;
            for (int d = 0; d < 7; d++)
            {
                dc.DrawText(StatBar.Text(Day(d, false), W.Dim), new Point(0, d * 15 + 1));
                for (int h = 0; h < 24; h++)
                {
                    double v = data[d, h];
                    Brush b = v < 0 ? (Brush)W.Bg : v < Stats.Noticeable ? HourBars.Calm : new SolidColorBrush(W.Mix(W.Warn.Color, W.Danger.Color, Math.Min(1, v * 3)));
                    dc.DrawRoundedRectangle(b, null, new Rect(LabelW + h * cw + 1, d * 15 + 1, Math.Max(1, cw - 2), 13), 2.5, 2.5);
                }
            }
            for (int h = 0; h < 24; h += 3) dc.DrawText(StatBar.Text(h.ToString("00"), W.Dim), new Point(LabelW + h * cw + 1, 7 * 15 + 1));
        }
    }

    // Сравнение стратегий: линия на каждую стратегию — процент времени без перебоев по дням.
    class StrategyLines : FrameworkElement
    {
        Dictionary<string, double[]> data = new Dictionary<string, double[]>();
        public static readonly Color[] Palette = { Color.FromRgb(52, 211, 153), Color.FromRgb(96, 165, 250), Color.FromRgb(251, 146, 60), Color.FromRgb(244, 114, 182), Color.FromRgb(167, 139, 250) };
        public StrategyLines() { Height = 110; }
        public void Set(Dictionary<string, double[]> d) { data = d; InvalidateVisual(); }
        protected override void OnRender(DrawingContext dc)
        {
            double w = ActualWidth - 34, h = ActualHeight - 4;
            dc.DrawRectangle(Brushes.Transparent, null, new Rect(0, 0, ActualWidth, ActualHeight));
            var grid = new Pen(W.Line, 1);
            foreach (int pct in new[] { 100, 50 })
            {
                double y = 2 + h * (1 - pct / 100.0);
                dc.DrawLine(grid, new Point(0, y), new Point(w, y));
                dc.DrawText(StatBar.Text(pct + "%", W.Dim), new Point(w + 4, y - 7));
            }
            int n = 0;
            foreach (var kv in data.Take(Palette.Length))
            {
                var pen = new Pen(new SolidColorBrush(Palette[n++]), 2) { LineJoin = PenLineJoin.Round };
                double step = kv.Value.Length > 1 ? w / (kv.Value.Length - 1) : w;
                Point? prev = null;
                for (int i = 0; i < kv.Value.Length; i++)
                {
                    double v = kv.Value[i];
                    if (v < 0) { prev = null; continue; }
                    var p = new Point(i * step, 2 + h * (1 - v / 100.0));
                    if (prev != null) dc.DrawLine(pen, prev.Value, p);
                    dc.DrawEllipse(pen.Brush, null, p, 2.2, 2.2);
                    prev = p;
                }
            }
        }
    }

    class StatsW : WinBase
    {
        readonly WeekHeat heat = new WeekHeat();
        readonly StrategyLines lines = new StrategyLines();
        readonly WrapPanel linesLegend = new WrapPanel { Margin = new Thickness(0, 6, 0, 0) };
        readonly TextBlock ownLine;
        Border linesCard;
        readonly PingChart ping = new PingChart();
        readonly HourBars hours = new HourBars();
        readonly StackPanel outList = new StackPanel();
        readonly TextBlock weekCmp, pingNote;
        readonly StackPanel extra = new StackPanel();
        List<StatRec> lastRecs = new List<StatRec>();
        readonly Func<DateTime, List<StatRec>> load;
        readonly RangeTab[] tabs;
        readonly StatBar barYt = new StatBar(false), barDc = new StatBar(false), barStrat = new StatBar(true);
        readonly StatAxis axis = new StatAxis();
        readonly TextBlock tYt, tDc, tOut, tOn, empty;
        readonly Grid table = new Grid();
        readonly StackPanel tableBox = new StackPanel();
        readonly Action repaint, added;
        bool stale, loading, closed;

        public StatsW(Window owner, Func<DateTime, List<StatRec>> loader) : base(L.T("Статистика", "Statistics"), owner)
        {
            load = loader;
            var sp = new StackPanel { Width = 600, Margin = new Thickness(20, 16, 20, 16) };

            var head = new Grid();
            head.Children.Add(W.T(Title, W.Title, W.Text, true));
            var tabRow = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center };
            tabs = new[] { new RangeTab(L.T("Сегодня", "Today")), new RangeTab(L.T("Неделя", "Week")), new RangeTab(AllLabel()) };
            for (int i = 0; i < tabs.Length; i++)
            {
                int idx = i;
                tabs[i].Click += delegate { Select(idx); };
                tabs[i].Margin = new Thickness(4, 0, 0, 0);
                tabRow.Children.Add(tabs[i]);
            }
            head.Children.Add(tabRow);
            sp.Children.Add(head);
            var sub = W.T(L.T("Проверка раз в минуту, пока программа запущена (в окне или в трее). Наведите на полосу, чтобы увидеть подробности.",
                "Checked every minute while the app is running (window or tray). Hover a bar for details."), W.Small, W.Muted);
            sub.TextWrapping = TextWrapping.Wrap; sub.Margin = new Thickness(0, 4, 0, 12);
            sp.Children.Add(sub);

            // полосы
            var card = new Border { Background = W.Surface, CornerRadius = new CornerRadius(14), Padding = new Thickness(14, 12, 14, 10) };
            var g = new Grid();
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(84) });
            g.ColumnDefinitions.Add(new ColumnDefinition());
            var labels = new[] { "YouTube", "Discord", L.T("Стратегия", "Strategy"), "" };
            var cells = new FrameworkElement[] { barYt, barDc, barStrat, axis };
            for (int i = 0; i < 4; i++)
            {
                g.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
                var lb = W.T(labels[i], W.Body, i < 2 ? W.Text : W.Muted);
                lb.VerticalAlignment = VerticalAlignment.Center;
                Grid.SetRow(lb, i); g.Children.Add(lb);
                cells[i].Margin = new Thickness(0, i == 3 ? 4 : 0, 0, i < 2 ? 7 : 0);
                Grid.SetRow(cells[i], i); Grid.SetColumn(cells[i], 1); g.Children.Add(cells[i]);
            }
            card.Child = g;
            sp.Children.Add(card);

            // легенда
            var legend = new WrapPanel { Margin = new Thickness(2, 10, 0, 14) };
            Action<Brush, string> sw = (b, t) =>
            {
                var it = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0, 0, 16, 0) };
                it.Children.Add(new Border { Width = 10, Height = 10, CornerRadius = new CornerRadius(3), Background = b, VerticalAlignment = VerticalAlignment.Center,
                    BorderBrush = b == W.Bg ? W.Line : null, BorderThickness = new Thickness(b == W.Bg ? 1 : 0) });
                var tb = W.T(t, W.Small, W.Muted); tb.Margin = new Thickness(6, 0, 0, 0);
                it.Children.Add(tb);
                legend.Children.Add(it);
            };
            sw(W.Good, L.T("работает", "working"));
            sw(W.Warn, L.T("частично", "partly"));
            sw(W.Danger, L.T("не открывается", "unreachable"));
            sw(W.Knob, L.T("обход выключен, нет сети", "bypass off, no internet"));
            sw(W.Bg, L.T("нет данных", "no data"));
            sp.Children.Add(legend);

            // плитки
            tiles = new UniformGrid { Columns = 4 };
            Func<string, TextBlock> tile = cap =>
            {
                var b = new Border { Background = W.Surface, CornerRadius = new CornerRadius(12), Padding = new Thickness(12, 9, 12, 10), Margin = new Thickness(0, 0, 8, 8) };
                var st = new StackPanel();
                st.Children.Add(W.T(cap, W.Small, W.Muted));
                var v = W.T("—", W.Status, W.Text, true); v.Margin = new Thickness(0, 2, 0, 0);
                st.Children.Add(v);
                b.Child = st;
                tiles.Children.Add(b);
                return v;
            };
            tYt = tile(L.T("YouTube работал", "YouTube up"));
            tDc = tile(L.T("Discord работал", "Discord up"));
            tOut = tile(L.T("Сбоев", "Outages"));
            tOn = tile(L.T("Обход включён", "Bypass on"));
            tiles.Margin = new Thickness(0, 0, -8, -8);
            sp.Children.Add(tiles);
            weekCmp = W.T("", W.Small, W.Muted); weekCmp.Margin = new Thickness(2, 8, 0, 0); weekCmp.TextWrapping = TextWrapping.Wrap;
            sp.Children.Add(weekCmp);
            ownLine = W.T("", W.Small, W.Muted); ownLine.Margin = new Thickness(2, 4, 0, 0); ownLine.TextWrapping = TextWrapping.Wrap;
            sp.Children.Add(ownLine);

            // пинг, сбои по часам, список сбоев
            Func<string, FrameworkElement, TextBlock, Border> section = (title, content, note) =>
            {
                var b = new Border { Background = W.Surface, CornerRadius = new CornerRadius(14), Padding = new Thickness(14, 10, 14, 10), Margin = new Thickness(0, 10, 0, 0) };
                var st = new StackPanel();
                var hg = new Grid();
                hg.ColumnDefinitions.Add(new ColumnDefinition());
                hg.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
                hg.Children.Add(W.T(title, W.Body, W.Text));
                if (note != null) { note.Margin = new Thickness(10, 0, 0, 0); Grid.SetColumn(note, 1); hg.Children.Add(note); }
                st.Children.Add(hg);
                content.Margin = new Thickness(0, 8, 0, 0);
                st.Children.Add(content);
                b.Child = st;
                return b;
            };
            pingNote = W.T("", W.Small, W.Muted);
            extra.Children.Add(section(L.T("Пинг", "Ping"), ping, pingNote));
            var hn = W.T(L.T("наведите на столбик", "hover a bar"), W.Small, W.Dim);
            extra.Children.Add(section(L.T("Перебои по часам суток", "Problems by hour of day"), hours, hn));
            extra.Children.Add(section(L.T("Когда обычно ломается: день недели × час", "When it usually breaks: weekday × hour"), heat, W.T(L.T("наведите на клетку", "hover a cell"), W.Small, W.Dim)));
            var linesBox = new StackPanel();
            linesBox.Children.Add(lines);
            linesBox.Children.Add(linesLegend);
            linesCard = section(L.T("Сравнение стратегий по дням", "Strategies compared by day"), linesBox, W.T(L.T("% времени без перебоев", "% of time without problems"), W.Small, W.Dim));
            extra.Children.Add(linesCard);
            extra.Children.Add(section(L.T("Последние сбои", "Recent outages"), outList, null));
            sp.Children.Add(extra);

            // по стратегиям
            var th = W.T(L.T("По стратегиям", "By strategy"), W.BodyStrong, W.Text, true); th.Margin = new Thickness(0, 16, 0, 6);
            tableBox.Children.Add(th);
            var tcard = new Border { Background = W.Surface, CornerRadius = new CornerRadius(14), Padding = new Thickness(14, 8, 14, 8), Child = table };
            tableBox.Children.Add(tcard);
            sp.Children.Add(tableBox);
            empty = W.T("", W.Small, W.Muted);
            empty.TextWrapping = TextWrapping.Wrap; empty.Margin = new Thickness(0, 16, 0, 0);
            sp.Children.Add(empty);

            var foot = new Grid { Margin = new Thickness(0, 14, 0, 0) };
            var open = new FlatLink(L.T("Открыть файл", "Open file")) { HorizontalAlignment = HorizontalAlignment.Left };
            open.Click += delegate
            {
                try { if (File.Exists(Stats.FilePath)) Unelevated.ShowInFolder(Stats.FilePath); }
                catch { }
            };
            var left = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Left };
            left.Children.Add(open);
            var csv = new FlatLink(L.T("Экспорт в CSV", "Export to CSV")) { Margin = new Thickness(14, 0, 0, 0) };
            csv.Click += delegate { ExportCsv(); };
            left.Children.Add(csv);
            var clear = new FlatLink(L.T("Очистить", "Clear")) { Margin = new Thickness(14, 0, 0, 0) };
            clear.Click += delegate
            {
                if (AskW.Show(this, L.T("Удалить всю статистику? Это нельзя отменить.", "Delete all statistics? This can't be undone."),
                        L.T("Статистика", "Statistics"), MessageBoxButton.YesNo, MessageBoxImage.Warning) != MessageBoxResult.Yes) return;
                Stats.Clear();
                Journal.Add(L.T("Статистика очищена", "Statistics cleared"));
                Select(cur);
            };
            left.Children.Add(clear);
            foot.Children.Remove(open);
            foot.Children.Add(left);
            var keepRow = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right };
            Action fillKeep = null;
            fillKeep = () =>
            {
                keepRow.Children.Clear();
                keepRow.Children.Add(W.T(L.T("Хранить: ", "Keep: "), W.Small, W.Dim));
                foreach (int d in new[] { 7, 30, 90 })
                {
                    int dd = d;
                    var l = new FlatLink(d.ToString()) { Margin = new Thickness(4, 0, 4, 0) };
                    if (d == Stats.KeepDays) l.Child = W.T(d.ToString(), W.Small, W.Accent, true);
                    l.Click += delegate
                    {
                        // срок меняется сразу, окно остаётся открытым
                        Stats.KeepDays = dd;
                        Journal.Add(L.T("Статистика хранится ", "Statistics kept for ") + dd + L.T(" дней", " days"));
                        SyncAllTab();
                        fillKeep();
                        Select(dd == 7 && cur == 2 ? 1 : cur);
                    };
                    keepRow.Children.Add(l);
                }
                keepRow.Children.Add(W.T(L.T("дней", "days"), W.Small, W.Dim));
            };
            fillKeep();
            foot.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            foot.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            foot.Children.Add(keepRow);
            sp.Children.Add(foot);
            // узкая страница: плитки в два ряда, «Хранить» — отдельной строкой
            sp.SizeChanged += delegate
            {
                bool narrow = sp.ActualWidth < 500;
                tiles.Columns = narrow ? 2 : 4;
                Grid.SetRow(keepRow, narrow ? 1 : 0);
                keepRow.HorizontalAlignment = narrow ? HorizontalAlignment.Left : HorizontalAlignment.Right;
            };
            body = sp;

            // длинное окно — с прокруткой
            // окно можно растягивать: полосы и графики подстраиваются под ширину, остальное прокручивается
            sp.Width = double.NaN; sp.MinWidth = 600;
            Root.Child = new ScrollViewer { Content = sp, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled };
            ResizeMode = ResizeMode.CanResize;
            SizeToContent = SizeToContent.Manual;
            double k = Math.Max(0.75, Theme.UiScale);
            MinWidth = 660 * k; MinHeight = 420 * k;
            Width = 680 * k;
            Height = Math.Min(1100 * k, SystemParameters.WorkArea.Height * 0.9);
            repaint = () => { barYt.InvalidateVisual(); barDc.InvalidateVisual(); barStrat.InvalidateVisual(); axis.InvalidateVisual(); ping.InvalidateVisual(); hours.InvalidateVisual(); heat.InvalidateVisual(); lines.InvalidateVisual(); };
            W.Changed += repaint;
            // новая запись (раз в минуту) — страница обновляется сама; пока её не видно, ждём, когда покажут
            added = () => { stale = true; Refresh(); };
            Stats.Added += added;
            barYt.IsVisibleChanged += delegate { Refresh(); };
            Closed += delegate { closed = true; W.Changed -= repaint; Stats.Added -= added; };
            SyncAllTab();
            Select(0);
        }

        readonly StackPanel body;
        readonly UniformGrid tiles;
        // на странице большого окна ширину задаёт страница
        protected override void OnEmbed(FrameworkElement content) { body.MinWidth = 0; }

        // «Всё» при сроке 7 дней — то же самое, что «Неделя».
        void SyncAllTab()
        {
            tabs[2].Text = AllLabel();
            tabs[2].Visibility = Stats.KeepDays == 7 ? Visibility.Collapsed : Visibility.Visible;
        }

        // Перечитать записи в фоне (за 90 дней их много) и показать.
        void Refresh()
        {
            if (!stale || loading || closed || !barYt.IsVisible) return;
            stale = false; loading = true;
            int range = cur;
            DateTime from = FromOf(range);
            System.Threading.ThreadPool.QueueUserWorkItem(delegate
            {
                List<StatRec> recs = null, prev = null;
                try { recs = load(from); if (range == 1) prev = load(from.AddDays(-7)); } catch { }
                Dispatcher.BeginInvoke((Action)delegate
                {
                    loading = false;
                    if (closed) return;
                    if (recs != null && cur == range && FromOf(range) == from) Show(range, from, recs, prev);
                    else if (recs != null) stale = true;   // пока читали, выбрали другую вкладку или сменился день
                    Refresh();
                });
            });
        }

        static DateTime FromOf(int range) { return range == 0 ? DateTime.Today : DateTime.Today.AddDays(range == 1 ? -6 : -(Stats.KeepDays - 1)); }

        public void Select(int range)
        {
            DateTime from = FromOf(range);
            Show(range, from, load(from), range == 1 ? load(from.AddDays(-7)) : null);
        }

        void Show(int range, DateTime from, List<StatRec> recs, List<StatRec> before)
        {
            for (int i = 0; i < tabs.Length; i++) tabs[i].On = i == range;
            DateTime to = DateTime.Today.AddDays(1);

            var ticks = new List<Tuple<DateTime, string>>();
            var div = new List<DateTime>();
            var culture = new CultureInfo(L.En ? "en-US" : "ru-RU");
            if (range == 0)
                for (int hr = 0; hr <= 24; hr += 3) ticks.Add(Tuple.Create(from.AddHours(hr), hr.ToString("00") + ":00"));
            else
                for (DateTime d = from; d < to; d = d.AddDays(1))
                {
                    if (d > from) div.Add(d);
                    if (range == 1) ticks.Add(Tuple.Create(d.AddHours(12), d.ToString("ddd d", culture)));
                    else if ((to - d).Days % 5 == 1) ticks.Add(Tuple.Create(d.AddHours(12), d.ToString("dd.MM")));
                }
            bool date = range > 0;
            barYt.Set(Stats.Segments(recs, 0, from, to), from, to, div, date);
            barDc.Set(Stats.Segments(recs, 1, from, to), from, to, div, date);
            barStrat.Set(Stats.Segments(recs, 2, from, to), from, to, div, date);
            axis.Set(ticks, from, to);

            double yt = Stats.UpPct(recs, 0, from, to), dc = Stats.UpPct(recs, 1, from, to);
            SetPct(tYt, yt); SetPct(tDc, dc);
            int outs = Stats.Outages(recs, 0, from, to) + Stats.Outages(recs, 1, from, to);
            tOut.Text = yt < 0 && dc < 0 ? "—" : outs.ToString();
            tOut.Foreground = outs > 0 ? W.Warn : W.Text;
            var by = Stats.ByStrategy(recs, from, to);
            double onSec = 0; foreach (var s in by) onSec += s.OnSec;
            tOn.Text = onSec > 0 ? Dur(onSec) : "—";
            FillTable(by);
            tableBox.Visibility = by.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
            empty.Text = recs.Count == 0
                ? L.T("За этот период данных нет. Статистика собирается, пока программа запущена — в окне или в трее.",
                      "No data for this period. Statistics are collected while the app is running — in the window or in the tray.")
                : by.Count == 0 ? L.T("Обход за этот период не включался.", "The bypass was not on during this period.") : "";
            empty.Visibility = empty.Text == "" ? Visibility.Collapsed : Visibility.Visible;

            cur = range; lastRecs = recs;
            extra.Visibility = recs.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
            // пинг: сутки — по 15 минут, неделя — по часу, дольше — по 4 часа
            int buckets = range == 0 ? 96 : range == 1 ? 168 : (int)Math.Max(1, (to - from).TotalHours / 4);
            ping.Set(Stats.PingSeries(recs, from, to, buckets));
            var all = recs.Where(r => r.Judged).SelectMany(r => new[] { r.YtMs, r.DcMs }).Where(m => m >= 0).ToList();
            pingNote.Text = all.Count == 0 ? "" : L.T("в среднем ", "average ") + (int)all.Average() + L.T(" мс", " ms");
            hours.Set(Stats.FailByHour(recs, from, to));
            heat.Set(Stats.FailByWeekdayHour(recs, from, to));
            FillOutages(recs, from, to);

            // сравнение стратегий: имеет смысл за неделю и дольше, если стратегий было хотя бы две
            int days = (int)Math.Round((to - from).TotalDays);
            var per = range == 0 ? new Dictionary<string, double[]>() : Stats.UpByDayPerStrategy(recs, from, days);
            var top = per.OrderByDescending(kv => kv.Value.Count(v => v >= 0)).Take(StrategyLines.Palette.Length).ToDictionary(kv => kv.Key, kv => kv.Value);
            linesCard.Visibility = top.Count >= 2 ? Visibility.Visible : Visibility.Collapsed;
            lines.Set(top);
            linesLegend.Children.Clear();
            int ci = 0;
            foreach (var kv in top)
            {
                var it = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0, 0, 14, 2) };
                it.Children.Add(new Border { Width = 10, Height = 3, Background = new SolidColorBrush(StrategyLines.Palette[ci++]), VerticalAlignment = VerticalAlignment.Center });
                var t = W.T(kv.Key, W.Caption, W.Muted); t.Margin = new Thickness(5, 0, 0, 0);
                it.Children.Add(t);
                linesLegend.Children.Add(it);
            }

            // свои сервисы
            var own = Stats.ServiceNames(recs);
            ownLine.Text = own.Count == 0 ? "" : L.T("Свои сервисы: ", "Own services: ") + string.Join(",  ", own.Select(nm => { double p = Stats.ServiceUpPct(recs, nm, from, to); return nm + " " + (p < 0 ? "—" : Pct(p)); }));
            ownLine.Visibility = own.Count == 0 ? Visibility.Collapsed : Visibility.Visible;

            // сравнение с прошлой неделей
            weekCmp.Text = "";
            if (range == 1 && before != null)
            {
                DateTime pf = from.AddDays(-7), pt = from;
                var prev = before.Where(r => r.T < pt).ToList();
                double pyt = Stats.UpPct(prev, 0, pf, pt), pdc = Stats.UpPct(prev, 1, pf, pt);
                if (pyt >= 0 && yt >= 0 && Stats.EnoughToCompare(prev))
                {
                    Func<double, double, string> diff = (a, b) => { int d = (int)Math.Round(a - b); return d == 0 ? L.T("так же", "same") : (d > 0 ? "+" : "") + d + "%"; };
                    weekCmp.Text = L.T("По сравнению с прошлой неделей: YouTube ", "Compared to last week: YouTube ") + diff(yt, pyt) +
                                   (pdc >= 0 && dc >= 0 ? ", Discord " + diff(dc, pdc) : "") + L.T(" (было ", " (was ") + Pct(pyt) + (pdc >= 0 ? " / " + Pct(pdc) : "") + ")";
                    int dy = (int)Math.Round(yt - pyt), dd = pdc >= 0 && dc >= 0 ? (int)Math.Round(dc - pdc) : 0;
                    weekCmp.Foreground = Math.Min(dy, dd) < 0 ? W.Warn : Math.Max(dy, dd) > 0 ? W.Good : W.Muted;
                }
            }
        }

        int cur;
        static string AllLabel() { return Stats.KeepDays == 30 ? L.T("Месяц", "Month") : Stats.KeepDays == 90 ? L.T("90 дней", "90 days") : L.T("Всё", "All"); }

        void FillOutages(List<StatRec> recs, DateTime from, DateTime to)
        {
            outList.Children.Clear();
            var all = Stats.OutageList(recs, 0, from, to).Select(s => Tuple.Create("YouTube", s))
                .Concat(Stats.OutageList(recs, 1, from, to).Select(s => Tuple.Create("Discord", s)))
                .OrderByDescending(x => x.Item2.From).Take(8).ToList();
            if (all.Count == 0) { outList.Children.Add(W.T(L.T("Сбоев не было", "No outages"), W.Small, W.Good)); return; }
            foreach (var x in all)
            {
                var s = x.Item2;
                var g = new Grid { Margin = new Thickness(0, 2, 0, 2) };
                foreach (double w in new[] { 66.0, 142, 84 }) g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(w) });
                g.ColumnDefinitions.Add(new ColumnDefinition());
                Action<int, string, Brush> c = (col, t, b) => { var tb = W.T(t, W.Small, b); if (col == 3) tb.ToolTip = t; Grid.SetColumn(tb, col); g.Children.Add(tb); };
                c(0, x.Item1, s.Kind == 5 ? W.Danger : W.Warn);
                c(1, s.From.ToString(s.From.Date == DateTime.Today ? "HH:mm" : "dd.MM HH:mm") + " – " + s.To.ToString("HH:mm"), W.Text);
                c(2, Dur((s.To - s.From).TotalSeconds), W.Muted);
                c(3, s.Strategy, W.Muted);
                outList.Children.Add(g);
            }
        }

        void ExportCsv()
        {
            var d = new Microsoft.Win32.SaveFileDialog { Filter = "CSV|*.csv", FileName = "zapretgui-stats-" + DateTime.Now.ToString("yyyy-MM-dd") + ".csv" };
            if (d.ShowDialog(this) != true) return;
            try { Stats.ExportCsv(lastRecs, d.FileName); Journal.Add(L.T("Статистика выгружена: ", "Statistics exported: ") + d.FileName); }
            catch (Exception ex) { AskW.Show(this, ex.Message, L.T("Экспорт", "Export"), MessageBoxButton.OK, MessageBoxImage.Warning); }
        }

        static void SetPct(TextBlock t, double v)
        {
            t.Text = v < 0 ? "—" : Pct(v);
            t.Foreground = PctBrush(v);
        }

        static string Pct(double v) { return v < 0 ? "—" : (v > 99 && v < 100 ? "99" : Math.Round(v).ToString()) + "%"; }
        static Brush PctBrush(double v) { return v < 0 ? W.Muted : v >= 95 ? W.Good : v >= 70 ? W.Warn : W.Danger; }

        static string Dur(double sec)
        {
            int m = (int)Math.Round(sec / 60);
            if (m < 1) return L.T("<1 мин", "<1 min");
            if (m < 60) return m + L.T(" мин", " min");
            int h = m / 60; m %= 60;
            if (h < 24) return h + L.T(" ч", " h") + (m > 0 ? " " + m + L.T(" мин", " min") : "");
            return h / 24 + L.T(" д ", " d ") + h % 24 + L.T(" ч", " h");
        }

        void FillTable(List<StatStrategy> by)
        {
            table.Children.Clear(); table.RowDefinitions.Clear(); table.ColumnDefinitions.Clear();
            table.ColumnDefinitions.Add(new ColumnDefinition());
            for (int i = 0; i < 4; i++) table.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });   // по содержимому: на узкой странице остаётся место для названия
            Action<int, int, string, Brush, bool> cell = (r, c, text, b, right) =>
            {
                var t = W.T(text, r == 0 ? W.Small : W.Body, b);
                t.Margin = new Thickness(right ? 16 : 0, r == 0 ? 2 : 6, 0, r == 0 ? 4 : 6);
                if (right) t.HorizontalAlignment = HorizontalAlignment.Right; else t.ToolTip = text;
                Grid.SetRow(t, r); Grid.SetColumn(t, c); table.Children.Add(t);
            };
            table.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            string[] hd = { L.T("Стратегия", "Strategy"), L.T("Время", "Time"), "YouTube", "Discord", L.T("Пинг", "Ping") };
            for (int c = 0; c < hd.Length; c++) cell(0, c, hd[c], W.Muted, c > 0);
            int n = Math.Min(by.Count, 6);
            for (int i = 0; i < n; i++)
            {
                var s = by[i];
                int r = i + 1;
                table.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
                var line = new Border { BorderBrush = W.Line, BorderThickness = new Thickness(0, 1, 0, 0), VerticalAlignment = VerticalAlignment.Top };
                Grid.SetRow(line, r); Grid.SetColumnSpan(line, 5); table.Children.Add(line);
                cell(r, 0, s.Name, W.Text, false);
                cell(r, 1, Dur(s.OnSec), W.Muted, true);
                cell(r, 2, Pct(s.YtPct), PctBrush(s.YtPct), true);
                cell(r, 3, Pct(s.DcPct), PctBrush(s.DcPct), true);
                cell(r, 4, s.AvgMs >= 0 ? s.AvgMs + L.T(" мс", " ms") : "—", W.Muted, true);
            }
            if (by.Count > n)
            {
                table.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
                cell(n + 1, 0, L.T("и ещё ", "and ") + (by.Count - n) + L.T(" — реже", " more, used less"), W.Dim, false);
            }
        }
    }
}
