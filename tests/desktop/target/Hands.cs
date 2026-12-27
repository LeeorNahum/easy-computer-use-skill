// Says which keys and buttons are held down and where the pointer is, one line whenever it is asked. It only looks.
using System; using System.Runtime.InteropServices; using System.Text;
static class Hands {
  struct P { public int X, Y; }
  [DllImport("user32.dll")] static extern short GetAsyncKeyState(int k); [DllImport("user32.dll")] static extern bool GetCursorPos(out P p); [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr c);
  static void Main() { SetProcessDpiAwarenessContext(new IntPtr(-4)); string l; while ((l = Console.ReadLine()) != null) { var s = new StringBuilder(); for (int k = 1; k < 255; k++) if (GetAsyncKeyState(k) < 0) s.Append(s.Length > 0 ? "," : "").Append(k); P p; GetCursorPos(out p); Console.WriteLine("{\"held\":[" + s + "],\"pointer\":[" + p.X + "," + p.Y + "]}"); } }
}
