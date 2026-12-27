// A window whose controls can show a message when something is done to them, for alerts.test.mjs. The message waits for its answer.
//   Alerts.exe <classic|forms|wpf> <title> <x> <y>
// A line "arm press" on its input has the next press show the message, and so on for: press, tick, pick, row, list, fill, key, file, leave. It answers "did".
using System; using System.IO; using System.Text; using System.Collections.Generic; using System.Runtime.InteropServices;
using F = System.Windows.Forms; using D = System.Drawing; using W = System.Windows; using WC = System.Windows.Controls;
static class Alerts
{
    static StreamWriter tells; static string title; static volatile string armed = ""; static Action<string> show;
    static void Say(string what, string detail) { lock (tells) { tells.WriteLine("{\"" + what + "\":\"" + detail + "\"}"); tells.Flush(); } }
    static void Did(string what) { if (armed != what) return; armed = ""; Say("asks", what); show("Is this right?"); Say("answered", what); }
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
    class Quiet : F.Form { protected override bool ShowWithoutActivation { get { return true; } } }
    class Over : F.IWin32Window { public IntPtr Handle { get; set; } }
    static void Choose(IntPtr owner) { using (var open = new F.OpenFileDialog { Title = title + " opens" }) if (open.ShowDialog(new Over { Handle = owner }) == F.DialogResult.OK) Did("file"); }
    [STAThread] static void Main(string[] a)
    {
        SetProcessDpiAwarenessContext(new IntPtr(-4)); tells = new StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false)); title = a[1]; int x = int.Parse(a[2]), y = int.Parse(a[3]);
        new System.Threading.Thread(() => { string line; while ((line = Console.In.ReadLine()) != null) { armed = line.Substring(4); Say("did", line); } Environment.Exit(0); }) { IsBackground = true }.Start();
        if (a[0] == "forms") Forms(x, y); else if (a[0] == "wpf") Wpf(x, y); else Classic(x, y);
    }

    static void Forms(int x, int y)
    {
        F.Application.EnableVisualStyles(); var f = new Quiet { Text = title, StartPosition = F.FormStartPosition.Manual, Location = new D.Point(x, y), ClientSize = new D.Size(420, 420) }; show = (text) => F.MessageBox.Show(f, text, title + " says"); int at = 10;
        Action<F.Control, string, int> put = (c, called, high) => { c.AccessibleName = called; c.SetBounds(10, at, 200, high); at += high + 8; f.Controls.Add(c); };
        var left = new F.TextBox(); left.Leave += (s, e) => Did("leave"); put(left, "Left", 24); var press = new F.Button { Text = "Press" }; press.Click += (s, e) => Did("press"); put(press, "Press", 28); var tick = new F.CheckBox { Text = "Tick" }; tick.CheckedChanged += (s, e) => Did("tick"); put(tick, "Tick", 24);
        foreach (var n in new[] { "First", "Second" }) { var pick = new F.RadioButton { Text = n, Checked = n == "First" }; pick.CheckedChanged += (s, e) => { if (pick.Checked) Did("pick"); }; put(pick, n, 24); }
        var rows = new F.ListBox { IntegralHeight = false }; rows.Items.AddRange(new object[] { "Row 1", "Row 2", "Row 3" }); rows.SelectedIndexChanged += (s, e) => Did("row"); put(rows, "Rows", 60); var list = new F.ComboBox { DropDownStyle = F.ComboBoxStyle.DropDownList }; list.Items.AddRange(new object[] { "Small", "Medium", "Large" }); list.SelectedIndexChanged += (s, e) => Did("list"); put(list, "Size", 24);
        var name = new F.TextBox(); name.TextChanged += (s, e) => Did("fill"); put(name, "Name", 24); var keys = new F.TextBox(); keys.KeyDown += (s, e) => { if (e.KeyCode == F.Keys.Enter) Did("key"); }; put(keys, "Keys", 24); var open = new F.Button { Text = "Browse" }; open.Click += (s, e) => Choose(f.Handle); put(open, "Browse", 28);
        F.Application.Run(f);
    }

    static T Named<T>(T e, string name) where T : W.DependencyObject { W.Automation.AutomationProperties.SetName(e, name); return e; }
    static void Wpf(int x, int y)
    {
        var w = new W.Window { Title = title, Left = x, Top = y, Width = 440, Height = 460, ShowActivated = false, WindowStartupLocation = W.WindowStartupLocation.Manual }; show = (text) => W.MessageBox.Show(w, text, title + " says"); var all = new WC.StackPanel { Margin = new W.Thickness(10) }; w.Content = all; Action<W.UIElement> put = (e) => all.Children.Add(e);
        var left = Named(new WC.TextBox(), "Left"); left.LostKeyboardFocus += (s, e) => { if (e.NewFocus != null) Did("leave"); }; put(left); var press = new WC.Button { Content = "Press" }; press.Click += (s, e) => Did("press"); put(press); var tick = new WC.CheckBox { Content = "Tick" }; tick.Checked += (s, e) => Did("tick"); tick.Unchecked += (s, e) => Did("tick"); put(tick);
        foreach (var n in new[] { "First", "Second" }) { var pick = new WC.RadioButton { Content = n, GroupName = "Pick", IsChecked = n == "First" }; pick.Checked += (s, e) => Did("pick"); put(pick); }
        var rows = Named(new WC.ListBox { Height = 80 }, "Rows"); foreach (var n in new[] { "Row 1", "Row 2", "Row 3" }) rows.Items.Add(n); rows.SelectionChanged += (s, e) => Did("row"); put(rows); var list = Named(new WC.ComboBox(), "Size"); foreach (var n in new[] { "Small", "Medium", "Large" }) list.Items.Add(new WC.ComboBoxItem { Content = n }); list.SelectionChanged += (s, e) => Did("list"); put(list);
        var name = Named(new WC.TextBox(), "Name"); name.TextChanged += (s, e) => Did("fill"); put(name); var keys = Named(new WC.TextBox(), "Keys"); keys.KeyDown += (s, e) => { if (e.Key == W.Input.Key.Enter) Did("key"); }; put(keys); var open = new WC.Button { Content = "Browse" }; open.Click += (s, e) => Choose(new W.Interop.WindowInteropHelper(w).Handle); put(open);
        new W.Application().Run(w);
    }

    // ---------- without a library: the controls of Windows itself ----------
    delegate IntPtr Proc(IntPtr h, uint m, IntPtr w, IntPtr l);
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Kind { public uint style; public Proc proc; public int a, b; public IntPtr inst, icon, cursor, back; public string menu, name; }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern ushort RegisterClass(ref Kind k);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateWindowEx(int ex, string kind, string text, uint style, int x, int y, int w, int h, IntPtr parent, IntPtr id, IntPtr inst, IntPtr more);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr DefWindowProc(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, string l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int MessageBox(IntPtr owner, string text, string title, uint kind);
    [StructLayout(LayoutKind.Sequential)] struct Msg { public IntPtr h; public uint m; public IntPtr w, l; public uint at; public int x, y; }
    [DllImport("user32.dll")] static extern int GetMessage(out Msg m, IntPtr h, uint from, uint to);
    [DllImport("user32.dll")] static extern bool TranslateMessage(ref Msg m);
    [DllImport("user32.dll")] static extern IntPtr DispatchMessage(ref Msg m);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int how);
    [DllImport("user32.dll")] static extern IntPtr SetWindowLongPtr(IntPtr h, int i, Proc p);
    [DllImport("user32.dll", EntryPoint = "SetWindowLongPtr")] static extern IntPtr SetWindowLongPtrBack(IntPtr h, int i, IntPtr p);
    [DllImport("user32.dll")] static extern IntPtr CallWindowProc(IntPtr was, IntPtr h, uint m, IntPtr w, IntPtr l);
    static readonly Proc main = Window, inKeys = Keys; static IntPtr top, wasKeys;
    static IntPtr Keys(IntPtr h, uint m, IntPtr w, IntPtr l) { if (m == 0x100 && (int)w == 13) Did("key"); return CallWindowProc(wasKeys, h, m, w, l); }
    static IntPtr Window(IntPtr h, uint m, IntPtr w, IntPtr l)
    {
        if (m == 2) Environment.Exit(0);
        if (m == 0x111 && l != IntPtr.Zero) { int id = (int)((long)w & 0xffff), code = (int)((long)w >> 16 & 0xffff);
            if (id == 1 && code == 0x200) Did("leave"); if (id == 2 && code == 0) Did("press"); if (id == 3 && code == 0) Did("tick"); if (id == 5 && code == 0) Did("pick"); if (id == 6 && code == 1) Did("row"); if (id == 7 && code == 1) Did("list"); if (id == 8 && code == 0x300) Did("fill"); if (id == 10 && code == 0) Choose(h); return IntPtr.Zero; }
        return DefWindowProc(h, m, w, l);
    }
    static void Classic(int x, int y)
    {
        var k = new Kind { proc = main, name = "EcuAlerts", back = (IntPtr)16 }; RegisterClass(ref k); top = CreateWindowEx(0, "EcuAlerts", title, 0x02CA0000, x, y, 440, 470, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero); show = (text) => MessageBox(top, text, title + " says", 0); int at = 10, id = 0;
        Func<string, string, uint, int, int, IntPtr> put = (kind, text, style, high, step) => { id++; if (kind != "BUTTON") CreateWindowEx(0, "STATIC", text, 0x50000000, 10, at, 60, 20, top, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero); var h = CreateWindowEx(kind == "EDIT" ? 0x200 : 0, kind, kind == "BUTTON" ? text : "", 0x50010000 | style, kind == "BUTTON" ? 10 : 80, at, 200, high, top, (IntPtr)id, IntPtr.Zero, IntPtr.Zero); at += step; return h; };
        put("EDIT", "Left", 0, 24, 32); put("BUTTON", "Press", 0, 28, 36); put("BUTTON", "Tick", 3, 24, 30); var first = put("BUTTON", "First", 0x20009, 24, 28); put("BUTTON", "Second", 9, 24, 30); var rows = put("LISTBOX", "Rows", 0x20001, 60, 68); foreach (var n in new[] { "Row 1", "Row 2", "Row 3" }) SendMessage(rows, 0x180, IntPtr.Zero, n); var list = put("COMBOBOX", "Size", 3, 200, 34); foreach (var n in new[] { "Small", "Medium", "Large" }) SendMessage(list, 0x143, IntPtr.Zero, n);
        put("EDIT", "Name", 0, 24, 32); var keys = put("EDIT", "Keys", 0, 24, 32); wasKeys = SetWindowLongPtr(keys, -4, inKeys); put("BUTTON", "Browse", 0x20000, 28, 36); SendMessage(first, 0xF1, (IntPtr)1, null); ShowWindow(top, 4); Msg one; while (GetMessage(out one, IntPtr.Zero, 0, 0) > 0) { TranslateMessage(ref one); DispatchMessage(ref one); }
    }
}
