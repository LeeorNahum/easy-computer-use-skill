// A form that shows a message when a field is left empty, and waits for the answer. A second window of the same app belongs to another thread.
//   Asks.exe <forms|wpf> <log> <title> <x> <y>
using System; using System.IO; using System.Text; using System.Threading; using F = System.Windows.Forms; using D = System.Drawing; using W = System.Windows; using WC = System.Windows.Controls;
static class Asks
{
    static StreamWriter log; static readonly object one = new object();
    static void Put(string got, string detail) { lock (one) { log.WriteLine("{\"got\":\"" + got + "\",\"detail\":\"" + detail + "\"}"); log.Flush(); } }
    class Quiet : F.Form { protected override bool ShowWithoutActivation { get { return true; } } }
    static F.Form Make(string title, int x, int y) { return new Quiet { Text = title, StartPosition = F.FormStartPosition.Manual, Location = new D.Point(x, y), Size = new D.Size(380, 230) }; }
    [System.Runtime.InteropServices.DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
    static void Wpf(string title, int x, int y)
    {
        var w = new W.Window { Title = title, Width = 380, Height = 230, ShowActivated = false, WindowStartupLocation = W.WindowStartupLocation.Manual }; var all = new WC.StackPanel { Margin = new W.Thickness(10) }; w.Content = all; var field = new WC.TextBox(); var second = new WC.TextBox(); var save = new WC.Button { Content = "Save" };
        W.Automation.AutomationProperties.SetName(field, "Field"); W.Automation.AutomationProperties.SetName(second, "Second"); second.TextChanged += (s, e) => Put("text", second.Text); save.Click += (s, e) => Put("click", "Save"); foreach (var e in new W.UIElement[] { field, second, save }) all.Children.Add(e);
        field.LostKeyboardFocus += (s, e) => { if (field.Text == "" && e.NewFocus != null) { Put("asks", ""); W.MessageBox.Show(w, "The field is empty.", title + " asks"); Put("answered", ""); field.Text = "no longer empty"; } };
        w.SourceInitialized += (s, e) => { double by = W.Interop.HwndSource.FromVisual(w) == null ? 1 : W.PresentationSource.FromVisual(w).CompositionTarget.TransformToDevice.M11; w.Left = x / by; w.Top = y / by; }; w.ContentRendered += (s, e) => { field.Focus(); Put("ready", ""); }; new W.Application().Run(w);
    }
    [STAThread] static void Main(string[] a)
    {
        SetProcessDpiAwarenessContext(new IntPtr(-4)); F.Application.EnableVisualStyles(); log = new StreamWriter(a[1], false, new UTF8Encoding(false)); string title = a[2]; int x = int.Parse(a[3]), y = int.Parse(a[4]);
        var beside = new Thread(() => { var o = Make(title + " other", x, y + 240); var b = new F.Button { Text = "Else", Bounds = new D.Rectangle(10, 50, 140, 30) }; b.Click += (s, e) => Put("click", "Else"); o.Controls.Add(b); F.Application.Run(o); }) { IsBackground = true }; beside.SetApartmentState(ApartmentState.STA); beside.Start();
        if (a[0] == "wpf") { Wpf(title, x, y); return; }
        var f = Make(title, x, y); var field = new F.TextBox { AccessibleName = "Field", Bounds = new D.Rectangle(10, 10, 200, 24) }; var second = new F.TextBox { AccessibleName = "Second", Bounds = new D.Rectangle(10, 45, 200, 24) }; second.TextChanged += (s, e) => Put("text", second.Text);
        var save = new F.Button { Text = "Save", Bounds = new D.Rectangle(10, 85, 140, 30) }; save.Click += (s, e) => Put("click", "Save"); f.Controls.AddRange(new F.Control[] { field, second, save });
        // It comes to the front, as the message of an app that has just been used does
        field.Leave += (s, e) => { if (field.Text == "") { Put("asks", ""); F.MessageBox.Show(f, "The field is empty.", title + " asks", F.MessageBoxButtons.OK, F.MessageBoxIcon.None, F.MessageBoxDefaultButton.Button1); Put("answered", ""); field.Text = "no longer empty"; } };
        f.Shown += (s, e) => { f.ActiveControl = field; Put("ready", ""); }; F.Application.Run(f);
    }
}
