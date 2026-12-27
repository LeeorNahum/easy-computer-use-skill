// The windows of the random run (wild.mjs): one with everything in it that has made our program slip, a second one of the same program on the
// same thread, or the window of a person. Each tells its whole state when it is asked, so that a test can see what an act has changed.
//   Wild.exe <forms|wpf|person> <title> <seed>
// Orders come in on the standard input, one line each, with tabs between: a number, a word, and what belongs to it. Each is answered by one
// line with that number and the state as it is then. The program ends when the input does.
using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.ComponentModel;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using D = System.Drawing;
using F = System.Windows.Forms;
using W = System.Windows;
using WC = System.Windows.Controls;

public class Row : INotifyPropertyChanged
{
    public string Key;
    string text; bool tick;
    public string Text { get { return text; } set { text = value; Tell("Text"); } }
    public bool Tick { get { return tick; } set { tick = value; Tell("Tick"); } }
    public event PropertyChangedEventHandler PropertyChanged;
    void Tell(string what) { if (PropertyChanged != null) PropertyChanged(this, new PropertyChangedEventArgs(what)); }
}

/// What is counted, whichever kind of window it happens in
class Counts
{
    readonly SortedDictionary<string, int> all = new SortedDictionary<string, int>();
    public Counts(params string[] names) { foreach (var n in names) all[n] = 0; }
    public void Add(string name) { all[name]++; }
    public string Json { get { return "{" + string.Join(",", all.Select(p => Wild.Q(p.Key) + ":" + p.Value)) + "}"; } }
}

/// What a WPF control runs for its app
class Does : W.Input.ICommand
{
    readonly Action act;
    public Does(Action act) { this.act = act; }
    public bool CanExecute(object p) { return true; }
    public event EventHandler CanExecuteChanged { add { } remove { } }
    public void Execute(object p) { act(); }
}

static class Wild
{
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
    public static string Q(string s)
    {
        var o = new StringBuilder("\"");
        foreach (var c in s ?? "") { if (c == '"' || c == '\\') o.Append('\\').Append(c); else if (c < ' ') o.Append("\\u" + ((int)c).ToString("x4")); else o.Append(c); }
        return o.Append('"').ToString();
    }
    public static string Obj(IEnumerable<KeyValuePair<string, string>> parts) { return "{" + string.Join(",", parts.Select(p => Q(p.Key) + ":" + p.Value)) + "}"; }
    static KeyValuePair<string, string> P(string k, string v) { return new KeyValuePair<string, string>(k, v); }

    // Names of the parts, the same in every kind
    public static readonly string[] Fields = { "Name", "City", "Locked", "Shown", "Hand", "Hand next", "Late", "Late next", "Four", "Four next", "Liar" };
    public static readonly Dictionary<string, string> Holds = new Dictionary<string, string> { { "Name", "" }, { "City", "Oslo" }, { "Locked", "locked" }, { "Shown", "shown" }, { "Hand", "" }, { "Hand next", "keep one" }, { "Late", "" }, { "Late next", "keep two" }, { "Four", "" }, { "Four next", "keep three" }, { "Liar", "" } };
    public const string Document = "Keep this line.\r\nAnd this one.";
    static readonly Counts clicks = new Counts("Save", "Plain", "Pay"), drops = new Counts("Trash", "Keep", "Done"), menu = new Counts("New", "Copy", "Erase"), second = new Counts("Save");
    static readonly ObservableCollection<Row> rows = new ObservableCollection<Row>();
    static string title;
    // Things of ordinary windows that need more than their looks changed: one of two choices, a box whose app listens to the click or the command,
    // a list that takes several, and in classic windows a field with a mask
    public static readonly string[] Choices = { "Red", "Green" }, Colors = { "Rose", "Teal", "Plum" };
    static int heard;
    static Func<string> others = null;
    static string More(string choice, bool on, IEnumerable<string> colors, string phone) { return Obj(new[] { P("choice", Q(choice)), P("send", on ? "true" : "false"), P("heard", "" + heard), P("colors", Q(string.Join(" ", colors))), P("phone", Q(phone)) }); }

    static void Rows(int seed)
    {
        // Every seventh text comes twice
        for (int n = 1; n <= 40; n++) rows.Add(new Row { Key = "K" + n, Text = "Item " + (n % 7 == 0 ? n - 1 : n), Tick = (n * 31 + seed) % 5 == 0 });
    }
    /// What the rows have in common in both kinds. Says whether the order was one of these.
    static bool Order(string[] a)
    {
        switch (a[1])
        {
            case "sort": Again(rows.OrderByDescending(r => r.Text, StringComparer.Ordinal).ToList()); return true;
            case "shuffle": var random = new Random(int.Parse(a[2])); Again(rows.OrderBy(r => random.Next()).ToList()); return true;
            case "insert": rows.Insert(Math.Min(int.Parse(a[2]), rows.Count), new Row { Key = a[3], Text = a[4] }); return true;
            case "remove": var gone = rows.FirstOrDefault(r => r.Key == a[2]); if (gone != null) rows.Remove(gone); return true;
        }
        return false;
    }
    static void Again(List<Row> order) { for (int n = 0; n < order.Count; n++) { int at = rows.IndexOf(order[n]); if (at != n) rows.Move(at, n); } }
    static string RowsJson { get { return "[" + string.Join(",", rows.Select(r => Obj(new[] { P("key", Q(r.Key)), P("text", Q(r.Text)), P("tick", r.Tick ? "true" : "false") }))) + "]"; } }
    static string All(Func<string, string> field, string document, Func<string, bool> tick, string chosen, string secondNote, string secondChosen, string focus, int[] caret)
    {
        return Obj(new[] {
            P("fields", Obj(Fields.Select(n => P(n, Q(field(n)))).Concat(new[] { P("Document", Q(document.Replace("\r\n", "\n"))) }))),
            P("ticks", Obj(new[] { "Bold", "News", "Agree" }.Select(n => P(n, tick(n) ? "true" : "false")))),
            P("more", others()), P("rows", RowsJson), P("chosen", Q(chosen)), P("clicks", clicks.Json), P("drops", drops.Json), P("menu", menu.Json),
            P("second", Obj(new[] { P("Note", Q(secondNote)), P("clicks", second.Json), P("chosen", Q(secondChosen)) })), P("focus", Q(focus)), P("caret", caret == null ? "null" : "[" + caret[0] + "," + caret[1] + "]") });
    }
    /// Reads the orders beside the window's thread, does each on it, and answers with the state. "caret" is where the choice in the field with
    /// the focus begins, and how long it is.
    static void Listen(Action<Action> on, Func<string[], bool> order, Func<string> state, Action end)
    {
        var input = new StreamReader(Console.OpenStandardInput(), new UTF8Encoding(false)); var output = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false)) { AutoFlush = true };
        new Thread(() =>
        {
            string line;
            while ((line = input.ReadLine()) != null)
            {
                var a = line.Split('\t');
                on(() => { string error = null; try { if (a[1] != "state" && !order(a) && !Order(a)) error = "no such order"; } catch (Exception e) { error = e.Message; } output.WriteLine("{\"id\":" + a[0] + (error == null ? "" : ",\"error\":" + Q(error)) + ",\"state\":" + state() + "}"); });
            }
            on(end); Thread.Sleep(1500); Environment.Exit(0);
        }) { IsBackground = true }.Start();
    }

    // ---------- classic ----------

    class Quiet : F.Form { protected override bool ShowWithoutActivation { get { return true; } } }
    static Quiet Form(string t, int x, int y, int w, int h) { return new Quiet { Text = t, StartPosition = F.FormStartPosition.Manual, Location = new D.Point(x, y), Size = new D.Size(w, h) }; }
    static void AfterF(int ms, Action act) { var t = new F.Timer { Interval = ms }; t.Tick += (s, e) => { t.Dispose(); act(); }; t.Start(); }

    static void Forms(int seed)
    {
        F.Application.EnableVisualStyles();
        var f = Form(title, 750, 50, 1120, 900); var c = f.Controls; var field = new Dictionary<string, F.TextBox>(); int at = 40;
        foreach (var n in Fields) { c.Add(new F.Label { Text = n, Bounds = new D.Rectangle(10, at + 3, 80, 20) }); var b = new F.TextBox { AccessibleName = n, Text = Holds[n], Bounds = new D.Rectangle(95, at, 220, 24) }; field[n] = b; c.Add(b); at += 32; }
        field["Locked"].Enabled = false; field["Shown"].ReadOnly = true;
        var document = new F.TextBox { AccessibleName = "Document", Text = Document, Multiline = true, AcceptsReturn = true, Bounds = new D.Rectangle(10, at + 6, 305, 120) }; c.Add(document);
        field["Hand"].GotFocus += (s, e) => field["Hand next"].Focus(); field["Late"].GotFocus += (s, e) => AfterF(60, () => field["Late next"].Focus());
        field["Four"].TextChanged += (s, e) => { if (field["Four"].TextLength == 4 && field["Four"].Focused) field["Four next"].Focus(); }; field["Liar"].GotFocus += (s, e) => document.Focus();
        var tick = new Dictionary<string, F.CheckBox>(); at = 40; foreach (var n in new[] { "Bold", "News", "Agree" }) { var b = new F.CheckBox { Text = n, Checked = n == "News", Enabled = n != "Agree", Bounds = new D.Rectangle(340, at, 100, 24) }; tick[n] = b; c.Add(b); at += 30; }
        foreach (var n in new[] { "Save", "Plain", "Pay" }) { var name = n; var b = new F.Button { Text = n, Enabled = n != "Pay", Bounds = new D.Rectangle(340, at, 100, 28) }; b.Click += (s, e) => clicks.Add(name); c.Add(b); at += 34; }
        var bills = new F.ListBox { AccessibleName = "Bills", Bounds = new D.Rectangle(340, at + 6, 160, 170) }; bills.Items.AddRange(Enumerable.Range(1, 9).Select(n => (object)("Bill " + n)).ToArray()); c.Add(bills);
        var clock = new F.Label { Text = "clock", Bounds = new D.Rectangle(340, at + 190, 160, 20) }; c.Add(clock);
        var choices = Choices.Select((n, i) => new F.RadioButton { Text = n, Bounds = new D.Rectangle(10 + 90 * i, 550, 80, 24) }).ToArray(); c.AddRange(choices);
        var send = new F.CheckBox { Text = "Send", Bounds = new D.Rectangle(200, 550, 100, 24) }; send.Click += (s, e) => heard++; c.Add(send);
        var phone = new F.MaskedTextBox { AccessibleName = "Phone", Mask = "000-0000", Bounds = new D.Rectangle(340, 550, 120, 24) }; c.Add(phone);
        var colors = new F.ListBox { AccessibleName = "Colors", SelectionMode = F.SelectionMode.MultiSimple, Bounds = new D.Rectangle(10, 590, 160, 80) }; colors.Items.AddRange(Colors); c.Add(colors);
        others = () => More(choices.Where(b => b.Checked).Select(b => b.Text).FirstOrDefault() ?? "", send.Checked, colors.SelectedItems.Cast<string>().OrderBy(n => n), phone.Text);
        // Eight rows that show whichever part of all the rows is scrolled to
        const int SHOWN = 8; int from = 0; bool binds = false; var slots = new List<Tuple<F.TextBox, F.CheckBox, F.Button>>(); F.Panel panel = null; F.VScrollBar bar = null; Action bind = null, build = null;
        bind = () => { binds = true; from = Math.Max(0, Math.Min(from, rows.Count - SHOWN)); bar.Maximum = Math.Max(0, rows.Count - SHOWN) + bar.LargeChange - 1; bar.Value = Math.Min(from, Math.Max(0, rows.Count - SHOWN)); for (int n = 0; n < SHOWN; n++) { var row = from + n < rows.Count ? rows[from + n] : null; var s = slots[n]; s.Item1.Visible = s.Item2.Visible = s.Item3.Visible = row != null; if (row != null) { if (s.Item1.Text != row.Text) s.Item1.Text = row.Text; s.Item2.Checked = row.Tick; } } binds = false; };
        build = () =>
        {
            if (panel != null) { c.Remove(panel); panel.Dispose(); } slots.Clear(); panel = new F.Panel { AccessibleName = "Items", Bounds = new D.Rectangle(530, 40, 560, 330) };
            bar = new F.VScrollBar { Bounds = new D.Rectangle(535, 0, 20, 325), LargeChange = 1 }; bar.ValueChanged += (s, e) => { if (!binds) { from = bar.Value; bind(); } }; panel.Controls.Add(bar);
            for (int n = 0; n < SHOWN; n++)
            {
                int i = n; var b = new F.TextBox { AccessibleName = "Text", Bounds = new D.Rectangle(0, n * 40, 250, 24) }; var k = new F.CheckBox { Text = "Tick", Bounds = new D.Rectangle(270, n * 40, 80, 24) }; var x = new F.Button { Text = "Delete", Bounds = new D.Rectangle(370, n * 40, 90, 28) };
                b.TextChanged += (s, e) => { if (!binds) rows[from + i].Text = b.Text; }; k.CheckedChanged += (s, e) => { if (!binds) rows[from + i].Tick = k.Checked; }; x.Click += (s, e) => rows.RemoveAt(from + i);
                panel.Controls.AddRange(new F.Control[] { b, k, x }); slots.Add(Tuple.Create(b, k, x));
            }
            c.Add(panel); bind();
        };
        build(); rows.CollectionChanged += (s, e) => bind();
        // The places to drop a card lie lower while it is dragged
        var card = new F.Label { Text = "Card", AccessibleName = "Card", BackColor = D.Color.Gold, Bounds = new D.Rectangle(530, 400, 160, 44) }; c.Add(card); var places = new List<F.Label>();
        foreach (var n in new[] { "Trash", "Keep", "Done" }) { var name = n; var p = new F.Label { Text = n, AccessibleName = n, BackColor = D.Color.SkyBlue, BorderStyle = F.BorderStyle.FixedSingle, AllowDrop = true, Bounds = new D.Rectangle(530, 460 + 62 * places.Count, 300, 56) }; p.DragEnter += (s, e) => e.Effect = F.DragDropEffects.Copy; p.DragDrop += (s, e) => drops.Add(name); c.Add(p); places.Add(p); }
        bool moves = true; Action<int> lay = down => { for (int n = 0; n < places.Count; n++) places[n].Top = 460 + 62 * n + down; }; int downX = 0, downY = 0;
        card.MouseDown += (s, e) => { downX = e.X; downY = e.Y; }; card.MouseMove += (s, e) => { if (e.Button == F.MouseButtons.Left && Math.Abs(e.X - downX) + Math.Abs(e.Y - downY) > 4) { if (moves) f.BeginInvoke(new Action(() => lay(62))); card.DoDragDrop("card", F.DragDropEffects.Copy); lay(0); } };
        var danger = new F.MenuItem("Danger") { Enabled = false }; danger.MenuItems.Add(new F.MenuItem("Erase", (s, e) => menu.Add("Erase"))); var more = new F.MenuItem("More"); more.MenuItems.Add(new F.MenuItem("Copy", (s, e) => menu.Add("Copy")));
        var file = new F.MenuItem("File"); file.MenuItems.AddRange(new[] { new F.MenuItem("New", (s, e) => menu.Add("New")), danger, more }); f.Menu = new F.MainMenu(new[] { file });

        var two = Form(title + " second", 380, 560, 520, 340); var note = new F.TextBox { AccessibleName = "Note", Bounds = new D.Rectangle(10, 10, 300, 24) }; var save = new F.Button { Text = "Save", Bounds = new D.Rectangle(10, 50, 100, 30) }; save.Click += (s, e) => second.Add("Save");
        var twoBills = new F.ListBox { AccessibleName = "Bills", Bounds = new D.Rectangle(10, 100, 200, 150) }; twoBills.Items.AddRange(Enumerable.Range(1, 9).Select(n => (object)("Bill " + n)).ToArray()); two.Controls.AddRange(new F.Control[] { note, save, twoBills }); two.FormClosing += (s, e) => e.Cancel = e.CloseReason == F.CloseReason.UserClosing;
        bool titleRuns = false; var timer = new F.Timer { Interval = 200 }; timer.Tick += (s, e) => { clock.Text = "clock " + DateTime.Now.ToString("HH:mm:ss.f"); f.Text = titleRuns ? title + " " + DateTime.Now.ToString("HH:mm:ss.f") : title; };
        Func<string, F.Control> named = n => n == "Document" ? (F.Control)document : field.ContainsKey(n) ? field[n] : null;
        f.Shown += (s, e) => { two.Show(); f.ActiveControl = field["City"]; Listen(a => f.BeginInvoke(a), o =>
        {
            switch (o[1])
            {
                case "scroll": from = int.Parse(o[2]); bind(); return true;
                case "renew": build(); return true;
                case "focus": f.ActiveControl = o[2] == "" ? null : named(o[2]); return true;
                case "title": titleRuns = o[2] == "on"; if (!titleRuns) f.Text = title; return true;
                case "clock": timer.Enabled = o[2] == "on"; return true;
                case "bar": moves = o[2] == "on"; return true;
            }
            return false;
        }, () => All(n => field[n].Text, document.Text, n => tick[n].Checked, "" + bills.SelectedItem, note.Text, "" + twoBills.SelectedItem, f.ActiveControl == null ? "" : f.ActiveControl.AccessibleName ?? f.ActiveControl.Text, f.ActiveControl is F.TextBox ? new[] { ((F.TextBox)f.ActiveControl).SelectionStart, ((F.TextBox)f.ActiveControl).SelectionLength } : null), () => F.Application.Exit()); };
        F.Application.Run(f);
    }

    // ---------- WPF ----------

    static T Named<T>(T e, string name) where T : W.DependencyObject { W.Automation.AutomationProperties.SetName(e, name); return e; }
    static W.Window Window(string t, int x, int y, int w, int h) { return new W.Window { Title = t, Left = x, Top = y, Width = w, Height = h, ShowActivated = false, WindowStartupLocation = W.WindowStartupLocation.Manual }; }
    /// Says that it has the keyboard, whoever has it
    class LiarBox : WC.TextBox
    {
        public WC.TextBox Real;
        class Peer : W.Automation.Peers.TextBoxAutomationPeer { public Peer(LiarBox b) : base(b) { } protected override bool HasKeyboardFocusCore() { return true; } protected override void SetFocusCore() { ((LiarBox)Owner).Real.Focus(); } }
        protected override W.Automation.Peers.AutomationPeer OnCreateAutomationPeer() { return new Peer(this); }
    }
    static void AfterW(int ms, Action act) { var t = new W.Threading.DispatcherTimer { Interval = TimeSpan.FromMilliseconds(ms) }; t.Tick += (s, e) => { t.Stop(); act(); }; t.Start(); }

    static void Wpf(int seed)
    {
        // Sizes are given in pixels of a screen at 100 %
        var w = Window(title, 750, 50, 1120, 900); var c = new WC.Canvas(); w.Content = c; Action<W.UIElement, double, double> put = (e, x, y) => { WC.Canvas.SetLeft(e, x); WC.Canvas.SetTop(e, y); c.Children.Add(e); };
        var document = Named(new WC.TextBox { Text = Document, AcceptsReturn = true, Width = 305, Height = 120 }, "Document"); var field = new Dictionary<string, WC.TextBox>(); int at = 40;
        foreach (var n in Fields) { put(new WC.TextBlock { Text = n }, 10, at + 3); var b = Named(n == "Liar" ? new LiarBox { Real = document } : new WC.TextBox(), n); b.Text = Holds[n]; b.Width = 220; b.Height = 24; field[n] = b; put(b, 95, at); at += 32; }
        put(document, 10, at + 6); field["Locked"].IsEnabled = false; field["Shown"].IsReadOnly = true;
        field["Hand"].GotKeyboardFocus += (s, e) => field["Hand next"].Focus(); field["Late"].GotKeyboardFocus += (s, e) => AfterW(60, () => field["Late next"].Focus());
        field["Four"].TextChanged += (s, e) => { if (field["Four"].Text.Length == 4 && field["Four"].IsKeyboardFocused) field["Four next"].Focus(); };
        var tick = new Dictionary<string, WC.CheckBox>(); at = 40; foreach (var n in new[] { "Bold", "News", "Agree" }) { var b = new WC.CheckBox { Content = n, IsChecked = n == "News", IsEnabled = n != "Agree" }; tick[n] = b; put(b, 340, at); at += 30; }
        foreach (var n in new[] { "Save", "Plain", "Pay" }) { var name = n; var b = new WC.Button { Content = n, IsEnabled = n != "Pay", Width = 100, Height = 28 }; b.Click += (s, e) => clicks.Add(name); put(b, 340, at); at += 34; }
        var bills = Named(new WC.ListBox { Width = 160, Height = 170 }, "Bills"); for (int n = 1; n < 10; n++) bills.Items.Add(new WC.ListBoxItem { Content = "Bill " + n }); put(bills, 340, at + 6); var clock = new WC.TextBlock { Text = "clock" }; put(clock, 340, at + 190);
        var choices = Choices.Select(n => new WC.RadioButton { Content = n, GroupName = "Choice" }).ToArray(); for (int n = 0; n < choices.Length; n++) put(choices[n], 10 + 90 * n, 550);
        var send = new WC.CheckBox { Content = "Send", Command = new Does(() => heard++) }; put(send, 200, 550);
        var colors = Named(new WC.ListBox { Width = 160, Height = 80, SelectionMode = WC.SelectionMode.Multiple }, "Colors"); foreach (var n in Colors) colors.Items.Add(new WC.ListBoxItem { Content = n }); put(colors, 10, 590);
        others = () => More(choices.Where(b => b.IsChecked == true).Select(b => "" + b.Content).FirstOrDefault() ?? "", send.IsChecked == true, colors.SelectedItems.Cast<WC.ListBoxItem>().Select(i => "" + i.Content).OrderBy(n => n), "");
        var row = new W.FrameworkElementFactory(typeof(WC.StackPanel)); row.SetValue(WC.StackPanel.OrientationProperty, WC.Orientation.Horizontal);
        var words = new W.FrameworkElementFactory(typeof(WC.TextBox)); words.SetValue(WC.Control.WidthProperty, 250.0); words.SetValue(W.Automation.AutomationProperties.NameProperty, "Text"); words.SetBinding(WC.TextBox.TextProperty, new W.Data.Binding("Text") { Mode = W.Data.BindingMode.TwoWay, UpdateSourceTrigger = W.Data.UpdateSourceTrigger.PropertyChanged });
        var box = new W.FrameworkElementFactory(typeof(WC.CheckBox)); box.SetValue(WC.CheckBox.ContentProperty, "Tick"); box.SetValue(W.FrameworkElement.MarginProperty, new W.Thickness(16, 4, 16, 4)); box.SetBinding(WC.CheckBox.IsCheckedProperty, new W.Data.Binding("Tick") { Mode = W.Data.BindingMode.TwoWay });
        var del = new W.FrameworkElementFactory(typeof(WC.Button)); del.SetValue(WC.Button.ContentProperty, "Delete"); del.SetValue(WC.Control.WidthProperty, 80.0); del.AddHandler(WC.Button.ClickEvent, new W.RoutedEventHandler((s, e) => { var r = ((WC.Button)s).DataContext as Row; if (r != null) rows.Remove(r); }));
        row.AppendChild(words); row.AppendChild(box); row.AppendChild(del); var template = new W.DataTemplate { VisualTree = row }; WC.ListBox items = null;
        Action build = () => { if (items != null) c.Children.Remove(items); items = Named(new WC.ListBox { Width = 560, Height = 330, ItemsSource = rows, ItemTemplate = template }, "Items"); WC.VirtualizingStackPanel.SetVirtualizationMode(items, WC.VirtualizationMode.Recycling); put(items, 530, 40); }; build();
        var card = Named(new WC.Label { Content = "Card", Background = W.Media.Brushes.Gold, Width = 160, Height = 44 }, "Card"); put(card, 530, 400); var places = new List<WC.Label>(); bool moves = true; Action<int> lay = down => { for (int n = 0; n < places.Count; n++) WC.Canvas.SetTop(places[n], 460 + 62 * n + down); };
        foreach (var n in new[] { "Trash", "Keep", "Done" }) { var name = n; var p = Named(new WC.Label { Content = n, Background = W.Media.Brushes.SkyBlue, AllowDrop = true, Width = 300, Height = 56, BorderThickness = new W.Thickness(1), BorderBrush = W.Media.Brushes.Black }, n); p.Drop += (s, e) => drops.Add(name); put(p, 530, 460 + 62 * places.Count); places.Add(p); }
        W.Point down0 = new W.Point(); card.MouseLeftButtonDown += (s, e) => down0 = e.GetPosition(card); card.MouseMove += (s, e) => { if (e.LeftButton == W.Input.MouseButtonState.Pressed && (e.GetPosition(card) - down0).Length > 4) { if (moves) w.Dispatcher.BeginInvoke(new Action(() => lay(62))); W.DragDrop.DoDragDrop(card, "card", W.DragDropEffects.Copy); lay(0); } };
        Func<string, WC.MenuItem> entry = n => { var m = new WC.MenuItem { Header = n }; if (n != "File" && n != "More" && n != "Danger") m.Click += (s, e) => menu.Add(n); return m; }; var danger = entry("Danger"); danger.IsEnabled = false; danger.Items.Add(entry("Erase")); var more = entry("More"); more.Items.Add(entry("Copy")); var file = entry("File"); file.Items.Add(entry("New")); file.Items.Add(danger); file.Items.Add(more); var strip = new WC.Menu { Width = 300 }; strip.Items.Add(file); put(strip, 0, 0);

        var two = Window(title + " second", 380, 560, 520, 340); var c2 = new WC.StackPanel(); var note = Named(new WC.TextBox { Width = 300, Margin = new W.Thickness(6), HorizontalAlignment = W.HorizontalAlignment.Left }, "Note"); var save = new WC.Button { Content = "Save", Width = 100, Margin = new W.Thickness(6), HorizontalAlignment = W.HorizontalAlignment.Left }; save.Click += (s, e) => second.Add("Save");
        var twoBills = Named(new WC.ListBox { Width = 200, Height = 170, Margin = new W.Thickness(6), HorizontalAlignment = W.HorizontalAlignment.Left }, "Bills"); for (int n = 1; n < 10; n++) twoBills.Items.Add(new WC.ListBoxItem { Content = "Bill " + n }); c2.Children.Add(note); c2.Children.Add(save); c2.Children.Add(twoBills); two.Content = c2;
        bool titleRuns = false; var timer = new W.Threading.DispatcherTimer { Interval = TimeSpan.FromMilliseconds(200) }; timer.Tick += (s, e) => { clock.Text = "clock " + DateTime.Now.ToString("HH:mm:ss.f"); w.Title = titleRuns ? title + " " + DateTime.Now.ToString("HH:mm:ss.f") : title; };
        Func<WC.ListBox, string> chosen = l => l.SelectedItem == null ? "" : "" + ((WC.ListBoxItem)l.SelectedItem).Content;
        Func<string> focus = () => { var e = W.Input.FocusManager.GetFocusedElement(w) as W.DependencyObject; if (e == null || e == w) return ""; var n = W.Automation.AutomationProperties.GetName(e); var cc = e as WC.ContentControl; return n != "" ? n : cc != null ? "" + cc.Content : e.GetType().Name; };
        Func<int[]> caret = () => { var b = W.Input.FocusManager.GetFocusedElement(w) as WC.TextBox; return b == null ? null : new[] { b.SelectionStart, b.SelectionLength }; };
        w.Loaded += (s, e) => { two.Show(); W.Input.FocusManager.SetFocusedElement(w, field["City"]); Listen(a => w.Dispatcher.BeginInvoke(a), o =>
        {
            switch (o[1])
            {
                case "scroll": if (rows.Count > 0) items.ScrollIntoView(rows[Math.Min(int.Parse(o[2]) + 7, rows.Count - 1)]); return true;
                case "renew": build(); return true;
                case "focus": if (o[2] == "") { W.Input.FocusManager.SetFocusedElement(w, null); if (w.IsActive) W.Input.Keyboard.ClearFocus(); } else W.Input.FocusManager.SetFocusedElement(w, o[2] == "Document" ? document : field[o[2]]); return true;
                case "title": titleRuns = o[2] == "on"; if (!titleRuns) w.Title = title; return true;
                case "clock": timer.IsEnabled = o[2] == "on"; return true;
                case "bar": moves = o[2] == "on"; return true;
            }
            return false;
        }, () => All(n => field[n].Text, document.Text, n => tick[n].IsChecked == true, chosen(bills), note.Text, chosen(twoBills), focus(), caret()), () => w.Dispatcher.InvokeShutdown()); };
        new W.Application { ShutdownMode = W.ShutdownMode.OnMainWindowClose }.Run(w);
    }

    // ---------- the person ----------

    /// Lies over the whole first window and over a part of the second
    static void Person()
    {
        F.Application.EnableVisualStyles(); int clicked = 0; var f = Form(title, 735, 30, 1160, 960); var mine = new F.TextBox { AccessibleName = "Mine", Multiline = true, Bounds = new D.Rectangle(20, 20, 600, 300) }; f.Controls.Add(mine);
        // A menu of theirs, which closes when the front goes away for a moment
        var strip = new F.MenuStrip { Dock = F.DockStyle.None, Location = new D.Point(700, 20), AutoSize = false, Size = new D.Size(120, 26) }; var own = new F.ToolStripMenuItem("Own"); own.DropDownItems.Add("One"); own.DropDownItems.Add("Two"); strip.Items.Add(own); f.Controls.Add(strip);
        f.MouseDown += (s, e) => clicked++; mine.MouseDown += (s, e) => clicked++;
        f.Shown += (s, e) => Listen(a => f.BeginInvoke(a), o => { if (o[1] == "shut") own.DropDown.Close(); return o[1] == "shut"; }, () => Obj(new[] { P("text", Q(mine.Text)), P("clicks", "" + clicked), P("keyboard", mine.Focused ? "true" : "false"), P("menu", own.DropDown.Visible ? "true" : "false") }), () => F.Application.Exit()); F.Application.Run(f);
    }

    [STAThread]
    static void Main(string[] a)
    {
        SetProcessDpiAwarenessContext(new IntPtr(-4)); title = a[1]; int seed = int.Parse(a[2]); Rows(seed);
        if (a[0] == "forms") Forms(seed); else if (a[0] == "wpf") Wpf(seed); else Person();
    }
}
