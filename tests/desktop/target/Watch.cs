// Records what a desktop tool does to the user, without slowing input: front-window changes, pointer moves, injected
// input (raw input with no device) and new visible windows. Logs program and class names only, never titles or keys.
//   Watch.exe watch <out.jsonl> <stop file> <max seconds>
//   Watch.exe keys <seconds> <windows>  sends a key no app uses ten times a second, as if somebody typed all the while, whenever one of
//                                   those windows (with commas between) has the front
//   Watch.exe type <window> <letters>   types small letters and digits, each only while that window has the front
//   Watch.exe click <x> <y> <window>  clicks there as another program would, if that window lies under the point, and puts the pointer back
//   Watch.exe point <x> <y> <window>  takes the pointer there, if that window lies under the point, and leaves it
//   Watch.exe tree <pid>            memory of a process and everything under it
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

static class Watch
{
    delegate IntPtr WndProc(IntPtr h, uint m, IntPtr w, IntPtr l);
    delegate bool EnumProc(IntPtr h, IntPtr l);
    [StructLayout(LayoutKind.Sequential)] struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct MSG { public IntPtr h; public uint m; public IntPtr w, l; public uint t; public POINT p; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct WNDCLASS { public uint style; public WndProc proc; public int a, b; public IntPtr inst, icon, cur, bg; public string menu, name; }
    [StructLayout(LayoutKind.Sequential)] struct RID { public ushort page, usage; public uint flags; public IntPtr target; }
    [StructLayout(LayoutKind.Sequential)] struct RIH { public uint type, size; public IntPtr device, w; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct PE { public uint size, usage, pid; public IntPtr heap; public uint module, threads, parent; public int pri; public uint flags; [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)] public string exe; }
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(POINT p);
    [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint which); // 2 is the window, 3 the one it belongs to
    [DllImport("user32.dll")] static extern bool GetCursorPos(out POINT p);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc p, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern ushort RegisterClassW(ref WNDCLASS c);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateWindowExW(uint ex, string c, string n, uint s, int x, int y, int w, int h, IntPtr p, IntPtr m, IntPtr i, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr DefWindowProcW(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetMessageW(out MSG m, IntPtr h, uint a, uint b);
    [DllImport("user32.dll")] static extern IntPtr DispatchMessageW(ref MSG m);
    [DllImport("user32.dll")] static extern bool RegisterRawInputDevices(RID[] d, uint n, uint size);
    [DllImport("user32.dll")] static extern uint GetRawInputData(IntPtr h, uint cmd, out RIH data, ref uint size, uint header);
    [DllImport("user32.dll", EntryPoint = "GetRawInputData")] static extern uint GetRawInputBytes(IntPtr h, uint cmd, byte[] data, ref uint size, uint header);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, IntPtr extra);
    [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] static extern void mouse_event(uint flags, uint x, uint y, uint data, IntPtr extra);
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr GetModuleHandleW(string n);
    [DllImport("kernel32.dll")] static extern IntPtr CreateToolhelp32Snapshot(uint f, uint pid);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool Process32FirstW(IntPtr s, ref PE e);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool Process32NextW(IntPtr s, ref PE e);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);

    static StreamWriter log;
    static int injectedKeys, injectedMouse, realKeys, realMouse;
    static WndProc keep;
    static readonly Dictionary<uint, string> names = new Dictionary<uint, string>();

    static string Who(IntPtr h)
    {
        if (h == IntPtr.Zero) return "none";
        uint pid; GetWindowThreadProcessId(h, out pid);
        string n;
        if (!names.TryGetValue(pid, out n)) { try { n = Process.GetProcessById((int)pid).ProcessName; } catch { n = "?"; } names[pid] = n; }
        var c = new StringBuilder(128); GetClassNameW(h, c, 128);
        return n + "/" + c;
    }
    static long Now() { return (long)(DateTime.UtcNow - new DateTime(1970, 1, 1)).TotalMilliseconds; }
    static void Put(string kind, string rest) { lock (log) { log.WriteLine("{\"t\":" + Now() + ",\"kind\":\"" + kind + "\"," + rest + "}"); log.Flush(); } }
    static string Q(string s) { return "\"" + s.Replace("\\", "\\\\").Replace("\"", "'") + "\""; }

    // F22 is what Chromium sends itself to be let in front, and 0xE8 is the mark of the program under test. No other key is named.
    static string Which(IntPtr l)
    {
        var data = new byte[64]; uint size = 64; int at = Marshal.SizeOf(typeof(RIH));
        if (GetRawInputBytes(l, 0x10000003, data, ref size, (uint)at) == uint.MaxValue) return "unread";
        int key = BitConverter.ToUInt16(data, at + 6);
        return (key == 0x85 ? "F22" : key == 0xE8 ? "mark" : "other") + ((data[at + 2] & 1) == 0 ? " down" : " up");
    }
    static IntPtr Raw(IntPtr h, uint m, IntPtr w, IntPtr l)
    {
        if (m == 0x00FF)
        {
            RIH head; uint size = (uint)Marshal.SizeOf(typeof(RIH));
            if (GetRawInputData(l, 0x10000005, out head, ref size, size) != uint.MaxValue)
            {
                bool injected = head.device == IntPtr.Zero;
                if (head.type == 1 && injected) Put("sent", "\"key\":" + Q(Which(l)));
                if (head.type == 1) { if (injected) Interlocked.Increment(ref injectedKeys); else Interlocked.Increment(ref realKeys); }
                else if (head.type == 0) { if (injected) Interlocked.Increment(ref injectedMouse); else Interlocked.Increment(ref realMouse); }
            }
        }
        return DefWindowProcW(h, m, w, l);
    }
    static void Listen()
    {
        keep = Raw;
        var c = new WNDCLASS { proc = keep, name = "EcuWatch", inst = GetModuleHandleW(null) };
        RegisterClassW(ref c);
        IntPtr h = CreateWindowExW(0, "EcuWatch", "", 0, 0, 0, 0, 0, new IntPtr(-3), IntPtr.Zero, c.inst, IntPtr.Zero);
        var d = new[] { new RID { page = 1, usage = 2, flags = 0x100, target = h }, new RID { page = 1, usage = 6, flags = 0x100, target = h } };
        bool ok = RegisterRawInputDevices(d, 2, (uint)Marshal.SizeOf(typeof(RID)));
        Put("listening", "\"ok\":" + (ok ? "true" : "false"));
        MSG m; while (GetMessageW(out m, IntPtr.Zero, 0, 0) > 0) DispatchMessageW(ref m);
    }
    static HashSet<IntPtr> Visible()
    {
        var s = new HashSet<IntPtr>();
        EnumWindows((h, l) => { if (IsWindowVisible(h)) s.Add(h); return true; }, IntPtr.Zero);
        return s;
    }
    static int Main(string[] a)
    {
        SetProcessDpiAwarenessContext(new IntPtr(-4));
        if (a.Length == 3 && a[0] == "keys")
        {
            var own = new HashSet<long>(); foreach (var w in a[2].Split(',')) own.Add(long.Parse(w));
            for (int i = 0; i < 10 * int.Parse(a[1]); i++)
            {
                if (own.Contains((long)GetAncestor(GetForegroundWindow(), 3))) { keybd_event(0xE8, 0, 0, IntPtr.Zero); keybd_event(0xE8, 0, 2, IntPtr.Zero); }
                Thread.Sleep(100);
            }
            return 0;
        }
        if (a.Length == 3 && a[0] == "type")
        {
            foreach (char c in a[2])
            {
                if (GetAncestor(GetForegroundWindow(), 3) != new IntPtr(long.Parse(a[1]))) return 3;
                byte key = (byte)char.ToUpperInvariant(c); keybd_event(key, 0, 0, IntPtr.Zero); keybd_event(key, 0, 2, IntPtr.Zero); Thread.Sleep(20);
            }
            return 0;
        }
        if (a.Length == 4 && a[0] == "point")
        {
            // Rests there, as a hand on the mouse does. It moves a little, since an app hears of the pointer only then.
            POINT to; to.X = int.Parse(a[1]); to.Y = int.Parse(a[2]);
            if (GetAncestor(WindowFromPoint(to), 2) != new IntPtr(long.Parse(a[3]))) return 3;
            for (int i = 4; i >= 0; i--) { SetCursorPos(to.X + i, to.Y); mouse_event(1, 0, 0, 0, IntPtr.Zero); Thread.Sleep(30); }
            return 0;
        }
        if (a.Length == 4 && a[0] == "click")
        {
            // Another window can lie over the point, and that one is not for a test to click
            POINT was, to; to.X = int.Parse(a[1]); to.Y = int.Parse(a[2]);
            if (GetAncestor(WindowFromPoint(to), 2) != new IntPtr(long.Parse(a[3]))) return 3;
            GetCursorPos(out was); SetCursorPos(to.X, to.Y); mouse_event(2, 0, 0, 0, IntPtr.Zero); mouse_event(4, 0, 0, 0, IntPtr.Zero); Thread.Sleep(30); SetCursorPos(was.X, was.Y); return 0;
        }
        if (a.Length == 2 && a[0] == "tree") return Tree(uint.Parse(a[1]));
        if (a.Length != 4 || a[0] != "watch") { Console.Error.WriteLine("watch <out> <stop file> <seconds> | tree <pid>"); return 2; }
        log = new StreamWriter(a[1], false, new UTF8Encoding(false));
        new Thread(Listen) { IsBackground = true }.Start();
        var end = Stopwatch.StartNew(); double max = double.Parse(a[3]) * 1000;
        IntPtr front = GetForegroundWindow(); POINT at; GetCursorPos(out at);
        Put("start", "\"front\":" + Q(Who(front)) + ",\"x\":" + at.X + ",\"y\":" + at.Y);
        var seen = Visible(); int n = 0; int ik = 0, im = 0, rk = 0, rm = 0;
        while (end.Elapsed.TotalMilliseconds < max)
        {
            IntPtr f = GetForegroundWindow();
            if (f != front) { front = f; Put("front", "\"who\":" + Q(Who(f))); }
            POINT p; if (GetCursorPos(out p) && (p.X != at.X || p.Y != at.Y)) { at = p; Put("pointer", "\"x\":" + p.X + ",\"y\":" + p.Y); }
            if (++n % 20 == 0)
            {
                int k = injectedKeys, mo = injectedMouse, k2 = realKeys, m2 = realMouse;
                if (k != ik || mo != im || k2 != rk || m2 != rm)
                {
                    Put("input", "\"injectedKeys\":" + (k - ik) + ",\"injectedMouse\":" + (mo - im) + ",\"realKeys\":" + (k2 - rk) + ",\"realMouse\":" + (m2 - rm));
                    ik = k; im = mo; rk = k2; rm = m2;
                }
                var now = Visible();
                foreach (var h in now) if (!seen.Contains(h)) Put("window", "\"who\":" + Q(Who(h)));
                seen = now;
                if (File.Exists(a[2])) break;
            }
            Thread.Sleep(5);
        }
        Put("end", "\"injectedKeys\":" + injectedKeys + ",\"injectedMouse\":" + injectedMouse + ",\"realKeys\":" + realKeys + ",\"realMouse\":" + realMouse);
        return 0;
    }
    static int Tree(uint root)
    {
        var parent = new Dictionary<uint, uint>();
        IntPtr s = CreateToolhelp32Snapshot(2, 0); var e = new PE(); e.size = (uint)Marshal.SizeOf(typeof(PE));
        if (Process32FirstW(s, ref e)) do parent[e.pid] = e.parent; while (Process32NextW(s, ref e));
        CloseHandle(s);
        var all = new List<uint> { root };
        for (int i = 0; i < all.Count; i++) foreach (var kv in parent) if (kv.Value == all[i] && !all.Contains(kv.Key)) all.Add(kv.Key);
        long priv = 0, ws = 0; int live = 0; var list = new List<string>();
        foreach (var id in all) try { using (var p = Process.GetProcessById((int)id)) { priv += p.PrivateMemorySize64; ws += p.WorkingSet64; live++; list.Add(p.ProcessName); } } catch { }
        Console.WriteLine("{\"processes\":" + live + ",\"privateMB\":" + (priv / 1048576.0).ToString("0.0") + ",\"workingMB\":" + (ws / 1048576.0).ToString("0.0") + ",\"names\":" + Q(string.Join(" ", list.ToArray())) + "}");
        return 0;
    }
}
