// Windows on which the tools once did the wrong thing. Each logs what truly reached it.
//   Traps.exe <fields|busy|wpf> <log> <title> <x> <y> [how long it is busy at a time, in ms]
using System; using System.Drawing; using System.IO; using System.Text; using System.Runtime.InteropServices;
using W = System.Windows; using WC = System.Windows.Controls; using F = System.Windows.Forms;
static class Traps {
  static StreamWriter log; static int busy = 60;
  static void Put(string what, string d) { lock (log) { log.WriteLine("{\"got\":\"" + what + "\",\"detail\":\"" + d.Replace("\\", "\\\\").Replace("\"", "'").Replace("\r", "").Replace("\n", "\\n") + "\"}"); log.Flush(); } }
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  class Quiet : F.Form { protected override bool ShowWithoutActivation { get { return true; } } }
  static F.TextBox Box(F.Form f, string name, int x, int y, int w, int h) { var t = new F.TextBox { Name = name, AccessibleName = name, Multiline = h > 25, AcceptsReturn = h > 25, Bounds = new Rectangle(x, y, w, h) }; t.TextChanged += (s, e) => Put(name, t.Text); t.Enter += (s, e) => Put("focus", name); f.Controls.Add(t); return t; }
  static Quiet Form(string title, int x, int y) { return new Quiet { Text = title, StartPosition = F.FormStartPosition.Manual, Location = new Point(x, y), ClientSize = new Size(460, 330) }; }
  static F.Button Button(F.Form f, string name, int x, int y) { var b = new F.Button { Text = name, Bounds = new Rectangle(x, y, 90, 28) }; b.Click += (s, e) => Put("click", name); f.Controls.Add(b); return b; }
  static void Fields(string title, int x, int y) {
    var f = Form(title, x, y);
    Box(f, "First", 10, 10, 200, 22); Box(f, "Last", 10, 40, 200, 22);
    var notes = Box(f, "Notes", 10, 70, 200, 70); notes.Text = "  indented\r\nlast line\r\n";
    var filter = Box(f, "Filter", 10, 150, 200, 22); filter.TextChanged += (s, e) => System.Threading.Thread.Sleep(4200);
    Button(f, "Save", 230, 10); var ask = Button(f, "Ask", 330, 10); ask.Click += (s, e) => F.MessageBox.Show(f, "Really?", "Ecu Sure " + title);
    var area = new F.Panel { AccessibleName = "Area", BackColor = Color.SteelBlue, Bounds = new Rectangle(230, 50, 200, 100) };
    area.MouseDown += (s, e) => Put("area", e.Button + " held " + F.Control.ModifierKeys); f.Controls.Add(area);
    var menu = new F.MainMenu(); var file = new F.MenuItem("&File"); 
    foreach (var n in new[] { "&Print", "P&rint..." }) { var name = n; file.MenuItems.Add(new F.MenuItem(name, (s, e) => Put("menu", name))); }
    menu.MenuItems.Add(file); f.Menu = menu; F.Application.Run(f);
  }
  static void Busy(string title, int x, int y) {
    var f = Form(title, x, y); var t = Box(f, "Text", 10, 10, 300, 100); t.Text = "abc"; f.KeyPreview = true; t.KeyDown += (s, e) => { Put("key", e.KeyData.ToString()); if (e.Control) e.SuppressKeyPress = true; };
    var timer = new F.Timer { Interval = 30 }; timer.Tick += (s, e) => System.Threading.Thread.Sleep(busy); timer.Start(); F.Application.Run(f);
  }
  static F.Panel Drop(F.Form f, string name, Rectangle at) { var p = new F.Panel { AccessibleName = name, Name = name, AllowDrop = true, BackColor = Color.Gold, Bounds = at }; p.DragEnter += (s, e) => { e.Effect = F.DragDropEffects.Copy; Put("enter", name); }; p.DragDrop += (s, e) => Put("drop", name + " got " + e.Data.GetData(typeof(string))); f.Controls.Add(p); return p; }
  static void Drag(string title, int x, int y) {
    var f = Form(title, x, y); var src = new F.Button { Text = "Source", Bounds = new Rectangle(20, 20, 100, 60) };
    src.MouseDown += (s, e) => { Put("drag", "began"); Put("drag", "ended " + src.DoDragDrop("cargo", F.DragDropEffects.Copy)); }; src.MouseMove += (s, e) => { if (e.Button == F.MouseButtons.Left) { Put("drag", "began"); Put("drag", "ended " + src.DoDragDrop("cargo", F.DragDropEffects.Copy)); } };
    f.Controls.Add(src); var t = new F.Button { Text = "Goal", AllowDrop = true, Bounds = new Rectangle(250, 150, 120, 80) }; t.DragEnter += (s, e) => { e.Effect = F.DragDropEffects.Copy; Put("enter", "Goal"); }; t.DragDrop += (s, e) => Put("drop", "Goal"); f.Controls.Add(t); F.Application.Run(f);
  }
  static void Decoy(string title) { var p = F.Cursor.Position; var f = Form(title, p.X - 120, p.Y - 100); f.ClientSize = new Size(240, 170); f.TopMost = true; Drop(f, "Decoy", new Rectangle(0, 0, 240, 170)); F.Application.Run(f); }
  static void Wpf(string title, int x, int y) {
    var w = new W.Window { Title = title, Left = x, Top = y, Width = 460, Height = 340, ShowActivated = false, WindowStartupLocation = W.WindowStartupLocation.Manual };
    var g = new WC.Grid(); var c = new WC.StackPanel { Width = 200, HorizontalAlignment = W.HorizontalAlignment.Left };
    foreach (var n in new[] { "Invoice 12", "Invoice 13" }) { var name = n; var line = new WC.StackPanel { Orientation = WC.Orientation.Horizontal }; line.Children.Add(new WC.TextBlock { Text = name }); var d = new WC.Button { Content = "Delete", Margin = new W.Thickness(8) }; d.Click += (s, e) => { Put("deleted", name); c.Children.Remove(line); }; line.Children.Add(d); c.Children.Add(line); }
    var combo = new WC.ComboBox { IsEditable = true, Width = 150 }; W.Automation.AutomationProperties.SetName(combo, "Size"); combo.Items.Add("10 pt"); combo.Items.Add("20 pt"); combo.AddHandler(WC.Primitives.TextBoxBase.TextChangedEvent, new WC.TextChangedEventHandler((s, e) => { Put("size", combo.Text); if (combo.Text.Length > 0 && !combo.Text.EndsWith(" pt")) combo.Text = combo.Text + " pt"; })); c.Children.Add(combo);
    var under = new WC.Grid { Width = 200, Height = 150, HorizontalAlignment = W.HorizontalAlignment.Right, VerticalAlignment = W.VerticalAlignment.Top }; var b = new WC.Button { Content = "Erase all" }; b.Click += (s, e) => Put("click", "Erase all"); under.Children.Add(b); under.Children.Add(new WC.Border { Background = W.Media.Brushes.White, Child = new WC.TextBlock { Text = "Please read this message first" } });
    g.Children.Add(c); g.Children.Add(under); w.Content = g; new W.Application().Run(w);
  }
  [STAThread] static void Main(string[] a) {
    SetProcessDPIAware(); log = new StreamWriter(a[1], false, new UTF8Encoding(false)); int x = int.Parse(a[3]), y = int.Parse(a[4]); F.Application.EnableVisualStyles(); if (a.Length > 5) busy = int.Parse(a[5]);
    if (a[0] == "fields") Fields(a[2], x, y); if (a[0] == "busy") Busy(a[2], x, y); if (a[0] == "drag") Drag(a[2], x, y); if (a[0] == "decoy") Decoy(a[2]); if (a[0] == "wpf") Wpf(a[2], x, y);
  }
}
