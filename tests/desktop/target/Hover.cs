// Test windows with a menu that opens under the pointer and closes when the pointer leaves. Each logs what truly reached it.  Hover.exe <forms|wpf> <log> <title> <x> <y>
using System; using System.IO; using System.Text; using System.Runtime.InteropServices;
using D = System.Drawing; using W = System.Windows; using WC = System.Windows.Controls; using WP = System.Windows.Controls.Primitives; using F = System.Windows.Forms;
static class Hover {
  static StreamWriter log;
  static void Put(string what) { lock (log) { log.WriteLine("{\"got\":\"" + what + "\",\"detail\":\"\"}"); log.Flush(); } }
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] static extern bool GetCursorPos(out D.Point at);
  class Quiet : F.Form { protected override bool ShowWithoutActivation { get { return true; } } }
  static void Forms(string title, int x, int y) {
    var f = new Quiet { Text = title, StartPosition = F.FormStartPosition.Manual, Location = new D.Point(x, y), ClientSize = new D.Size(420, 260) };
    var more = new F.Button { Text = "More", Bounds = new D.Rectangle(20, 20, 120, 40) }; more.Click += (s, e) => Put("click More"); f.Controls.Add(more);
    var menu = new F.ToolStripDropDown(); foreach (var n in new[] { "Copy link", "Archive" }) { var name = n; menu.Items.Add(new F.ToolStripMenuItem(name, null, (s, e) => Put("entry " + name))); }
    menu.Opened += (s, e) => Put("opened"); menu.Closed += (s, e) => Put("closed");
    more.MouseEnter += (s, e) => { if (!menu.Visible) menu.Show(more, new D.Point(0, more.Height)); };
    var tip = new F.ToolTip(); var hint = new F.Button { Text = "Hint", Bounds = new D.Rectangle(280, 20, 100, 40) }; tip.SetToolTip(hint, "Saves a copy"); f.Controls.Add(hint);
    var watch = new F.Timer { Interval = 100 }; watch.Tick += (s, e) => { D.Point at; GetCursorPos(out at); if (menu.Visible && !menu.Bounds.Contains(at) && !more.RectangleToScreen(more.ClientRectangle).Contains(at)) menu.Close(); }; watch.Start();
    F.Application.Run(f);
  }
  static void Wpf(string title, int x, int y) {
    var w = new W.Window { Title = title, Left = x, Top = y, Width = 420, Height = 260, ShowActivated = false, WindowStartupLocation = W.WindowStartupLocation.Manual };
    var all = new WC.StackPanel { HorizontalAlignment = W.HorizontalAlignment.Left }; var more = new WC.Button { Content = "More", Width = 120, Height = 40 }; more.Click += (s, e) => Put("click More");
    var entries = new WC.StackPanel { Background = W.Media.Brushes.White }; var popup = new WP.Popup { PlacementTarget = more, Placement = WP.PlacementMode.Bottom, Child = entries };
    foreach (var n in new[] { "Copy link", "Archive" }) { var name = n; var b = new WC.Button { Content = name, Width = 120, Height = 30 }; b.Click += (s, e) => { Put("entry " + name); popup.IsOpen = false; }; entries.Children.Add(b); }
    popup.Opened += (s, e) => Put("opened"); popup.Closed += (s, e) => Put("closed"); more.MouseEnter += (s, e) => popup.IsOpen = true;
    var watch = new W.Threading.DispatcherTimer { Interval = TimeSpan.FromMilliseconds(100) }; watch.Tick += (s, e) => { if (popup.IsOpen && !more.IsMouseOver && !entries.IsMouseOver) popup.IsOpen = false; }; watch.Start();
    all.Children.Add(more); all.Children.Add(popup); w.Content = all; new W.Application().Run(w);
  }
  [STAThread] static void Main(string[] a) {
    SetProcessDPIAware(); log = new StreamWriter(a[1], false, new UTF8Encoding(false)); int x = int.Parse(a[3]), y = int.Parse(a[4]); F.Application.EnableVisualStyles();
    if (a[0] == "forms") Forms(a[2], x, y); else Wpf(a[2], x, y);
  }
}
