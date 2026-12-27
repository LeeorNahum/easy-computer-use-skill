// Test windows that save bound fields, act on the chosen row and lay controls over others. Each logs what truly reached it.  Office.exe <wpf|classic|pair|frame|dates|slow> <log> <title> <x> <y>
using System; using System.ComponentModel; using System.Drawing; using System.IO; using System.Linq; using System.Text; using System.Runtime.InteropServices;
using W = System.Windows; using WC = System.Windows.Controls; using F = System.Windows.Forms;
public class Model : INotifyPropertyChanged { string street = "old", city = "old"; public event PropertyChangedEventHandler PropertyChanged; public string Street { get { return street; } set { street = value; if (PropertyChanged != null) PropertyChanged(this, new PropertyChangedEventArgs("Street")); } } public string City { get { return city; } set { city = value; } } }
static class Two {
  static StreamWriter log;
  static void Put(string what, string d) { lock (log) { log.WriteLine("{\"got\":\"" + what + "\",\"detail\":\"" + (d ?? "").Replace("\\", "\\\\").Replace("\"", "'").Replace("\r", "").Replace("\n", "\\n") + "\"}"); log.Flush(); } }
  [DllImport("user32.dll")] static extern bool SetProcessDPIAware();
  class Quiet : F.Form { protected override bool ShowWithoutActivation { get { return true; } } }
  static Quiet Form(string title, int x, int y) { return new Quiet { Text = title, StartPosition = F.FormStartPosition.Manual, Location = new Point(x, y), ClientSize = new Size(520, 360) }; }
  static F.TextBox Box(F.Form f, string name, int x, int y, int w, int h) { var t = new F.TextBox { Name = name, AccessibleName = name, Multiline = h > 25, Bounds = new Rectangle(x, y, w, h) }; f.Controls.Add(t); t.TextChanged += (s, e) => Put(name, t.Text); return t; }
  static F.Button Button(F.Form f, string name, int x, int y) { var b = new F.Button { Text = name, Bounds = new Rectangle(x, y, 90, 28) }; b.Click += (s, e) => Put("click", name); f.Controls.Add(b); return b; }
  // Every letter takes the box a while, as in an app that checks or saves the whole text each time
  static void Slow(string title, int x, int y) {
    var f = Form(title, x, y); var t = new F.TextBox { Name = "Note", AccessibleName = "Note", Multiline = true, MaxLength = 0, Bounds = new Rectangle(10, 10, 400, 100) }; f.Controls.Add(t);
    t.TextChanged += (s, e) => System.Threading.Thread.Sleep(t.TextLength > 100 ? 80 : 0); Button(f, "Save", 10, 130); F.Application.Run(f);
  }
  static void Classic(string title, int x, int y) {
    var f = Form(title, x, y); var m = new Model();
    var ro = Box(f, "Record", 10, 10, 200, 60); ro.Text = "kept"; ro.ReadOnly = true;
    var num = Box(f, "Number", 10, 80, 200, 22); num.KeyPress += (s, e) => { if (!char.IsDigit(e.KeyChar) && !char.IsControl(e.KeyChar)) e.Handled = true; };
    var city = Box(f, "City", 10, 110, 200, 22); city.DataBindings.Add("Text", m, "City", true, F.DataSourceUpdateMode.OnValidation);
    var save = Button(f, "Save", 230, 10); save.Click += (s, e) => Put("saved city", m.City);
    var list = new F.ListBox { AccessibleName = "Files", Bounds = new Rectangle(10, 140, 200, 70) }; list.Items.AddRange(new object[] { "Alpha", "Beta", "Gamma" }); list.SelectedIndexChanged += (s, e) => Put("selected", "" + list.SelectedItem); list.KeyDown += (s, e) => { if (e.KeyCode == F.Keys.Delete) Put("delete", "" + list.SelectedItem); }; f.Controls.Add(list);
    var view = new F.ListView { AccessibleName = "Mails", View = F.View.Details, FullRowSelect = true, Bounds = new Rectangle(230, 140, 250, 100) }; view.Columns.Add("Subject", 200); foreach (var n in new[] { "Mail one", "Mail two", "Mail three" }) view.Items.Add(n); view.SelectedIndexChanged += (s, e) => Put("mails", string.Join("+", view.SelectedItems.Cast<F.ListViewItem>().Select(i => i.Text))); view.KeyDown += (s, e) => { if (e.KeyCode == F.Keys.Delete) Put("delete mail", string.Join("+", view.SelectedItems.Cast<F.ListViewItem>().Select(i => i.Text))); }; f.Controls.Add(view);
    var tags = new F.ListBox { AccessibleName = "Tags", SelectionMode = F.SelectionMode.MultiExtended, Bounds = new Rectangle(10, 220, 200, 60) }; tags.Items.AddRange(new object[] { "Red", "Green", "Blue" }); tags.SelectedIndexChanged += (s, e) => Put("tags", string.Join("+", tags.SelectedItems.Cast<object>())); f.Controls.Add(tags);
    var color = new F.ComboBox { AccessibleName = "Color", DropDownStyle = F.ComboBoxStyle.DropDownList, Bounds = new Rectangle(230, 50, 150, 22) }; color.Items.AddRange(new object[] { "Cyan", "Pink" }); color.SelectedIndexChanged += (s, e) => Put("color", "" + color.SelectedItem); color.SelectionChangeCommitted += (s, e) => Put("color committed", "" + color.SelectedItem); f.Controls.Add(color);
    var up = new F.NumericUpDown { AccessibleName = "Copies", Bounds = new Rectangle(230, 80, 80, 22), Maximum = 50 }; up.ValueChanged += (s, e) => Put("copies", "" + up.Value); f.Controls.Add(up);
    var strip = new F.ContextMenuStrip(); foreach (var n in new[] { "Rename", "Erase" }) { var name = n; strip.Items.Add(name, null, (s, e) => Put("context", name)); } strip.Opened += (s, e) => Put("context", "opened"); strip.Closed += (s, e) => Put("context", "closed");
    var area = new F.Button { Text = "Area", Bounds = new Rectangle(230, 250, 100, 40), ContextMenuStrip = strip }; f.Controls.Add(area);
    F.Application.Run(f);
  }
  static void Pair(string title, int x, int y) {
    var a = Form(title + " A", x, y); a.ClientSize = new Size(300, 120); Button(a, "Quiet", 10, 10);
    var b = Form(title + " B", x, y + 200); b.ClientSize = new Size(300, 120); var ask = Button(b, "Ask", 10, 10); ask.Click += (s, e) => { var d = Form(title + " Dialog", x + 330, y + 200); d.ClientSize = new Size(200, 80); d.Show(b); var t = new F.Timer { Interval = 1500 }; t.Tick += (q, r) => { t.Stop(); d.Close(); }; t.Start(); };
    b.Show(); F.Application.Run(a);
  }
  static void Dates(string title, int x, int y) {
    var f = Form(title, x, y); F.DateTimePickerFormat[] all = { F.DateTimePickerFormat.Short, F.DateTimePickerFormat.Long, F.DateTimePickerFormat.Time }; var names = new[] { "Deliver on", "Pay on", "Time" };
    for (int n = 0; n < 3; n++) { var name = names[n]; f.Controls.Add(new F.Label { Text = name, Bounds = new Rectangle(10, 14 + 40 * n, 100, 22) }); var day = new F.DateTimePicker { AccessibleName = name, Format = all[n], Value = new DateTime(2026, 12, 1, 9, 30, 0), Bounds = new Rectangle(120, 10 + 40 * n, 250, 24) }; day.ValueChanged += (s, e) => Put(name, day.Value.ToString("yyyy-MM-dd HH:mm:ss")); f.Controls.Add(day); }
    F.Application.Run(f);
  }
  static void Frame(string title, int x, int y) {
    var f = Form(title, x, y); f.IsMdiContainer = true; int pages = 1;
    var d = new F.Form { Text = "Document", MdiParent = f, Bounds = new Rectangle(10, 10, 300, 160) }; var said = new F.Label { Text = "Pages 1", Bounds = new Rectangle(10, 50, 120, 22) }; d.Controls.Add(said);
    Button(d, "Add page", 10, 10).Click += (s, e) => said.Text = "Pages " + ++pages;
    d.Show(); F.Application.Run(f);
  }
  static WC.TextBlock Say(string t) { return new WC.TextBlock { Text = t, Margin = new W.Thickness(4) }; }
  static WC.TextBox Field(string name, string logged) { var t = new WC.TextBox { Width = 90, Margin = new W.Thickness(2) }; if (name != null) W.Automation.AutomationProperties.SetName(t, name); t.TextChanged += (s, e) => Put(logged, t.Text); return t; }
  static WC.StackPanel Row(params W.UIElement[] all) { var p = new WC.StackPanel { Orientation = WC.Orientation.Horizontal }; foreach (var e in all) p.Children.Add(e); return p; }
  static WC.Button Press(string name) { var b = new WC.Button { Content = name, Margin = new W.Thickness(4), Padding = new W.Thickness(8, 2, 8, 2) }; b.Click += (s, e) => Put("click", name); b.MouseDoubleClick += (s, e) => Put("double click", name); b.MouseRightButtonUp += (s, e) => Put("right click", name); return b; }
  static void Wpf(string title, int x, int y) {
    var m = new Model(); var w = new W.Window { Title = title, Left = x, Top = y, Width = 520, Height = 420, ShowActivated = false, WindowStartupLocation = W.WindowStartupLocation.Manual, DataContext = m };
    var c = new WC.StackPanel();
    var street = Field("Street", "street box"); street.SetBinding(WC.TextBox.TextProperty, "Street"); var save = Press("Save"); save.Click += (s, e) => Put("saved street", m.Street); c.Children.Add(Row(Say("Street"), street, save));
    c.Children.Add(Row(Field(null, "first box"), Say("Width"), Field(null, "second box"), Say("Height")));
    c.Children.Add(Row(Say("Verification code"), Field(null, "code box")));
    var files = new WC.ListBox { Height = 70 }; W.Automation.AutomationProperties.SetName(files, "Files"); foreach (var n in new[] { "Alpha", "Beta", "Gamma" }) files.Items.Add(n); files.SelectionChanged += (s, e) => Put("selected", "" + files.SelectedItem); files.KeyDown += (s, e) => { if (e.Key == W.Input.Key.Delete) Put("delete", "" + files.SelectedItem); }; c.Children.Add(files);
    var tags = new WC.ListBox { Height = 70, SelectionMode = WC.SelectionMode.Multiple }; W.Automation.AutomationProperties.SetName(tags, "Tags"); foreach (var n in new[] { "Red", "Green", "Blue" }) tags.Items.Add(n); tags.SelectionChanged += (s, e) => Put("tags", string.Join("+", tags.SelectedItems.Cast<object>())); c.Children.Add(tags);
    var under = new WC.Grid { Width = 300, Height = 60 }; under.Children.Add(Press("Archive")); var cover = new WC.Border { Background = W.Media.Brushes.White }; cover.Child = Press("Erase all"); under.Children.Add(cover); c.Children.Add(under);
    var ask = Press("Ask"); ask.Click += (s, e) => { Put("dialog", W.MessageBox.Show(w, "Really?", "Two Sure " + title, W.MessageBoxButton.OKCancel).ToString()); }; c.Children.Add(ask);
    w.StateChanged += (s, e) => Put("window", w.WindowState.ToString());
    w.Content = c; new W.Application().Run(w);
  }
  [STAThread] static void Main(string[] a) {
    SetProcessDPIAware(); log = new StreamWriter(a[1], false, new UTF8Encoding(false)); int x = int.Parse(a[3]), y = int.Parse(a[4]); F.Application.EnableVisualStyles();
    if (a[0] == "classic") Classic(a[2], x, y); if (a[0] == "pair") Pair(a[2], x, y); if (a[0] == "frame") Frame(a[2], x, y); if (a[0] == "dates") Dates(a[2], x, y); if (a[0] == "slow") Slow(a[2], x, y); if (a[0] == "wpf") Wpf(a[2], x, y);
  }
}
