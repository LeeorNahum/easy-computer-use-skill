// A window to test tools on, which logs what truly reached it. Opens without taking the front.
//   Target.exe <forms|wpf|forms2|wpf2> <log.jsonl> <title> <x> <y>      forms2 and wpf2 have a second window in the same process,
//                                                                       "Second <title>", with a text box of its own
// Both kinds hold: a text box, a "Save" button, a "Bold" checkbox, a list of 200 rows, a menu "File > Export" and a
// "Drawing" area painted by the program itself, which no accessibility tree describes.
using System;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using W = System.Windows;
using WC = System.Windows.Controls;
using F = System.Windows.Forms;

static class Target
{
    static StreamWriter log; static string logPath; static bool two;
    static void Put(string what, string detail)
    {
        long t = (long)(DateTime.UtcNow - new DateTime(1970, 1, 1)).TotalMilliseconds;
        log.WriteLine("{\"t\":" + t + ",\"got\":\"" + what + "\",\"detail\":\"" + detail.Replace("\\", "\\\\").Replace("\"", "'").Replace("\r", "").Replace("\n", "\\n") + "\"}"); log.Flush();
    }
    [DllImport("user32.dll")] static extern bool SetProcessDPIAware();

    class Quiet : F.Form { protected override bool ShowWithoutActivation { get { return true; } } }
    class Canvas : F.Control
    {
        public Canvas() { SetStyle(F.ControlStyles.UserPaint | F.ControlStyles.AllPaintingInWmPaint | F.ControlStyles.OptimizedDoubleBuffer | F.ControlStyles.Selectable, true); }
        protected override void OnPaint(F.PaintEventArgs e) { e.Graphics.Clear(Color.SteelBlue); e.Graphics.FillEllipse(Brushes.Gold, 20, 20, 60, 60); }
    }
    static void Forms(string title, int x, int y)
    {
        F.Application.EnableVisualStyles();
        var f = new Quiet { Text = title, StartPosition = F.FormStartPosition.Manual, Location = new Point(x, y), ClientSize = new Size(520, 420) };
        var menu = new F.MenuStrip(); var file = new F.ToolStripMenuItem("File"); var export = new F.ToolStripMenuItem("Export");
        export.Click += (s, e) => Put("menu", "Export"); file.DropDownItems.Add(export); menu.Items.Add(file);
        var text = new F.TextBox { Name = "Note", AccessibleName = "Note", Multiline = true, Bounds = new Rectangle(10, 35, 300, 60) }; text.TextChanged += (s, e) => Put("text", text.Text);
        var save = new F.Button { Text = "Save", Bounds = new Rectangle(320, 35, 90, 30) }; save.Click += (s, e) => Put("click", "Save");
        var bold = new F.CheckBox { Text = "Bold", Bounds = new Rectangle(320, 70, 90, 25) }; bold.CheckedChanged += (s, e) => Put("check", bold.Checked.ToString());
        var list = new F.ListBox { AccessibleName = "Rows", Bounds = new Rectangle(10, 105, 200, 300) }; for (int i = 1; i <= 200; i++) list.Items.Add("Row " + i);
        list.SelectedIndexChanged += (s, e) => Put("select", "" + list.SelectedItem);
        var tip = new F.ContextMenuStrip(); tip.Opened += (s, e) => Put("context", "opened"); tip.Items.Add("Rename"); list.ContextMenuStrip = tip;
        int top = 0; var tick = new F.Timer { Interval = 50 }; tick.Tick += (s, e) => { if (File.Exists(logPath + ".hang")) { File.Delete(logPath + ".hang"); Put("hanging", ""); System.Threading.Thread.Sleep(12000); } if (list.TopIndex != top) { top = list.TopIndex; Put("scroll", "" + top); } }; tick.Start();
        var draw = new Canvas { Bounds = new Rectangle(220, 105, 290, 300) };
        draw.MouseDown += (s, e) => { Put("canvas-" + e.Button, e.X + "," + e.Y); }; draw.MouseUp += (s, e) => Put("canvas-up", e.X + "," + e.Y); draw.MouseWheel += (s, e) => Put("canvas-wheel", "" + e.Delta);
        var ask = new F.Button { Text = "Ask", Bounds = new Rectangle(420, 35, 80, 30) }; ask.Click += (s, e) => { Put("ask", ""); Put("answer", F.MessageBox.Show(f, "Really?", "Ecu Question", F.MessageBoxButtons.OKCancel).ToString()); };
        f.KeyPreview = true; f.KeyDown += (s, e) => Put("key", e.KeyData.ToString());
        f.Activated += (s, e) => Put("activated", ""); f.Deactivate += (s, e) => Put("deactivated", "");
        f.Controls.AddRange(new F.Control[] { text, save, ask, bold, list, draw, menu }); f.MainMenuStrip = menu;
        if (two)
        {
            var other = new Quiet { Text = "Second " + title, StartPosition = F.FormStartPosition.Manual, Location = new Point(x + 60, y + 40), ClientSize = new Size(420, 320) };
            var its = new F.TextBox { AccessibleName = "Other", Bounds = new Rectangle(10, 10, 300, 30) }; its.TextChanged += (s, e) => Put("other", its.Text); other.Controls.Add(its); other.Show();
        }
        F.Application.Run(f);
    }
    class Surface : W.FrameworkElement
    {
        protected override void OnRender(W.Media.DrawingContext d) { d.DrawRectangle(W.Media.Brushes.SteelBlue, null, new W.Rect(RenderSize)); d.DrawEllipse(W.Media.Brushes.Gold, null, new W.Point(50, 50), 30, 30); }
    }
    static void Wpf(string title, int x, int y)
    {
        var w = new W.Window { Title = title, Left = x, Top = y, Width = 540, Height = 470, ShowActivated = false, WindowStartupLocation = W.WindowStartupLocation.Manual };
        var c = new WC.Canvas(); Action<W.UIElement, double, double> at = (e, l, t) => { WC.Canvas.SetLeft(e, l); WC.Canvas.SetTop(e, t); c.Children.Add(e); };
        var menu = new WC.Menu { Width = 100 }; var file = new WC.MenuItem { Header = "File" }; var export = new WC.MenuItem { Header = "Export" }; export.Click += (s, e) => Put("menu", "Export"); file.Items.Add(export); menu.Items.Add(file); at(menu, 0, 0);
        var text = new WC.TextBox { Width = 300, Height = 60, AcceptsReturn = true }; W.Automation.AutomationProperties.SetName(text, "Note"); text.TextChanged += (s, e) => Put("text", text.Text); at(text, 10, 35);
        var save = new WC.Button { Content = "Save", Width = 90, Height = 28 }; save.Click += (s, e) => Put("click", "Save"); at(save, 320, 35);
        var bold = new WC.CheckBox { Content = "Bold" }; bold.Checked += (s, e) => Put("check", "True"); bold.Unchecked += (s, e) => Put("check", "False"); at(bold, 320, 72);
        var list = new WC.ListBox { Width = 200, Height = 300 }; W.Automation.AutomationProperties.SetName(list, "Rows"); for (int i = 1; i <= 200; i++) list.Items.Add("Row " + i);
        list.SelectionChanged += (s, e) => Put("select", "" + list.SelectedItem); list.AddHandler(WC.ScrollViewer.ScrollChangedEvent, new WC.ScrollChangedEventHandler((s, e) => { if (e.VerticalChange != 0) Put("scroll", "" + (int)e.VerticalOffset); }));
        var tip = new WC.ContextMenu(); tip.Items.Add("Rename"); tip.Opened += (s, e) => Put("context", "opened"); list.ContextMenu = tip; at(list, 10, 105);
        var draw = new Surface { Width = 290, Height = 300 }; draw.MouseDown += (s, e) => { var p = e.GetPosition(draw); Put("canvas-" + e.ChangedButton, (int)p.X + "," + (int)p.Y); }; draw.MouseUp += (s, e) => { var p = e.GetPosition(draw); Put("canvas-up", (int)p.X + "," + (int)p.Y); }; draw.MouseWheel += (s, e) => Put("canvas-wheel", "" + e.Delta); at(draw, 220, 105);
        var ask = new WC.Button { Content = "Ask", Width = 80, Height = 28 }; ask.Click += (s, e) => { Put("ask", ""); Put("answer", W.MessageBox.Show(w, "Really?", "Ecu Question", W.MessageBoxButton.OKCancel).ToString()); }; at(ask, 420, 35);
        w.PreviewKeyDown += (s, e) => Put("key", e.Key.ToString()); w.Activated += (s, e) => Put("activated", ""); w.Deactivated += (s, e) => Put("deactivated", "");
        w.Content = c;
        if (two)
        {
            var its = new WC.TextBox { Height = 30, VerticalAlignment = W.VerticalAlignment.Top }; W.Automation.AutomationProperties.SetName(its, "Other"); its.TextChanged += (s, e) => Put("other", its.Text);
            new W.Window { Title = "Second " + title, Left = x + 60, Top = y + 40, Width = 440, Height = 360, ShowActivated = false, WindowStartupLocation = W.WindowStartupLocation.Manual, Content = its }.Show();
        }
        new W.Application().Run(w);
    }
    [STAThread]
    static void Main(string[] a)
    {
        SetProcessDPIAware(); logPath = a[1]; log = new StreamWriter(a[1], false, new UTF8Encoding(false)); Put("started", a[0]);
        two = a[0].EndsWith("2");
        if (a[0].StartsWith("wpf")) Wpf(a[2], int.Parse(a[3]), int.Parse(a[4])); else Forms(a[2], int.Parse(a[3]), int.Parse(a[4]));
    }
}
