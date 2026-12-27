//! A window of Windows and what can be asked about it without waiting for the program it belongs to. The server and the
//! helpers share this. Nothing in here reads inside a window.
use crate::sys;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{LazyLock, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::BOOL,
};

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|broken| broken.into_inner())
}

/// Every measure of this process is then in the screen's own pixels, on every display
pub fn see_real_pixels() {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// A window by its handle, as a number that can cross threads
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct Win(pub isize);

pub const DIALOG_CLASS: &str = "#32770";
/// The frame Windows puts around an app from the Store. The app's own window, of its own process, is inside it.
const FRAME_CLASS: &str = "ApplicationFrameWindow";
const CORE_CLASS: &str = "Windows.UI.Core.CoreWindow";

impl Win {
    pub fn h(self) -> HWND {
        HWND(self.0 as *mut _)
    }
    pub fn is_none(self) -> bool {
        self.0 == 0
    }
    pub fn exists(self) -> bool {
        unsafe { IsWindow(Some(self.h())).as_bool() }
    }
    pub fn visible(self) -> bool {
        unsafe { IsWindowVisible(self.h()).as_bool() }
    }
    pub fn minimized(self) -> bool {
        unsafe { IsIconic(self.h()).as_bool() }
    }
    pub fn maximized(self) -> bool {
        unsafe { IsZoomed(self.h()).as_bool() }
    }
    /// Whether it takes input. A window with a dialog over it usually does not.
    pub fn enabled(self) -> bool {
        unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(self.h()).as_bool() }
    }
    pub fn hung(self) -> bool {
        unsafe { IsHungAppWindow(self.h()).as_bool() }
    }
    /// Whether its program answers a message within this long
    pub fn pumping(self, ms: i64) -> bool {
        let answered = unsafe { SendMessageTimeoutW(self.h(), WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, ms.clamp(1, 60_000) as u32, None) };
        answered.0 != 0
    }
    pub fn text(self) -> String {
        let mut buffer = [0u16; 512];
        let length = unsafe { GetWindowTextW(self.h(), &mut buffer) };
        String::from_utf16_lossy(&buffer[..length as usize])
    }
    pub fn class(self) -> String {
        let mut buffer = [0u16; 128];
        let length = unsafe { GetClassNameW(self.h(), &mut buffer) };
        String::from_utf16_lossy(&buffer[..length as usize])
    }
    pub fn pid(self) -> u32 {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(self.h(), Some(&mut pid)) };
        pid
    }
    pub fn thread(self) -> u32 {
        unsafe { GetWindowThreadProcessId(self.h(), None) }
    }
    /// The process of the app in it. A Store app shows inside a frame that belongs to Windows. A minimized or suspended one is
    /// not in its frame, and then the frame's own process is all there is.
    pub fn app_pid(self) -> u32 {
        let own = self.pid();
        if self.class() != FRAME_CLASS {
            return own;
        }
        self.children().into_iter().filter(|c| c.class() == CORE_CLASS).map(Win::pid).find(|pid| *pid != own).unwrap_or(own)
    }
    /// Its left, top, width and height in pixels, with the invisible border Windows adds for resizing
    pub fn rect(self) -> [i32; 4] {
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(self.h(), &mut r) };
        [r.left, r.top, r.right - r.left, r.bottom - r.top]
    }
    /// Where a minimized window comes back to, and the place of any other, each left, top, width and height
    pub fn home_rect(self) -> [i32; 4] {
        let mut at = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if !self.minimized() || unsafe { GetWindowPlacement(self.h(), &mut at) }.is_err() {
            return self.rect();
        }
        let r = at.rcNormalPosition;
        [r.left, r.top, r.right - r.left, r.bottom - r.top]
    }
    /// The same as a person sees it, without that border
    pub fn seen_rect(self) -> [i32; 4] {
        let mut r = RECT::default();
        match unsafe { DwmGetWindowAttribute(self.h(), DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size_of::<RECT>() as u32) } {
            Ok(()) if r.right > r.left && !self.minimized() => [r.left, r.top, r.right - r.left, r.bottom - r.top],
            _ => self.rect(),
        }
    }
    pub fn owner(self) -> Win {
        unsafe { GetWindow(self.h(), GW_OWNER) }.map_or(Win(0), Win::from)
    }
    /// The window at the end of its chain of owners
    pub fn root(self) -> Win {
        let root = Win::from(unsafe { GetAncestor(self.h(), GA_ROOTOWNER) });
        if root.is_none() { self } else { root }
    }
    /// Whether it belongs to another window: a dialog or a menu it opened, or itself. The menus of some apps, File Explorer among them,
    /// have no owner, and Windows says which window a menu that is open now works for.
    pub fn belongs_to(self, win: Win) -> bool {
        self.root() == win.root() || self.class() == "#32768" && {
            let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
            unsafe { GetGUIThreadInfo(self.thread(), &mut info) }.is_ok() && !info.hwndMenuOwner.is_invalid() && Win::from(info.hwndMenuOwner).root() == win.root()
        }
    }
    /// The top-level window a control is in
    pub fn top(self) -> Win {
        let top = Win::from(unsafe { GetAncestor(self.h(), GA_ROOT) });
        if top.is_none() { self } else { top }
    }
    pub fn control(self, id: i32) -> Option<Win> {
        unsafe { GetDlgItem(Some(self.h()), id) }.ok().map(Win::from).filter(|w| !w.is_none())
    }
    pub fn control_id(self) -> i32 {
        unsafe { GetDlgCtrlID(self.h()) }
    }
    pub fn children(self) -> Vec<Win> {
        let mut found = Vec::new();
        let _ = unsafe { EnumChildWindows(Some(self.h()), Some(collect), LPARAM(&raw mut found as isize)) };
        found
    }
    /// Every top-level window, the front one first
    pub fn all() -> Vec<Win> {
        let mut found = Vec::new();
        let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut found as isize)) };
        found
    }
    pub fn foreground() -> Win {
        Win::from(unsafe { GetForegroundWindow() })
    }
    pub fn style(self) -> WINDOW_STYLE {
        WINDOW_STYLE(unsafe { GetWindowLongPtrW(self.h(), GWL_STYLE) } as u32)
    }
    pub fn ex_style(self) -> WINDOW_EX_STYLE {
        WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(self.h(), GWL_EXSTYLE) } as u32)
    }
    pub fn on_top(self) -> bool {
        self.ex_style().contains(WS_EX_TOPMOST)
    }
    /// Whether Windows keeps it off the screen though it counts as visible, as with a Store app that is suspended or a
    /// window on another virtual desktop
    pub fn cloaked(self) -> bool {
        let mut why = 0u32;
        unsafe { DwmGetWindowAttribute(self.h(), DWMWA_CLOAKED, (&raw mut why).cast(), 4) }.is_ok() && why != 0
    }
    /// How opaque the whole window is, when its program or somebody else set that. None for an ordinary window, and for one
    /// that draws its own transparency.
    pub fn alpha(self) -> Option<u8> {
        if !self.ex_style().contains(WS_EX_LAYERED) {
            return None;
        }
        let (mut alpha, mut flags) = (255, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
        unsafe { GetLayeredWindowAttributes(self.h(), None, Some(&mut alpha), Some(&mut flags)) }.ok()?;
        flags.contains(LWA_ALPHA).then_some(alpha)
    }
    /// The name of its program, as notepad
    pub fn program(self) -> String {
        program_name(self.app_pid())
    }
    pub fn is_chrome(self) -> bool {
        program_name(self.pid()).eq_ignore_ascii_case("chrome")
    }
    /// A window of Chrome's that Easy Browser Use holds out of sight for agents: hidden, or fully transparent. Those stay out of
    /// every list and nothing here touches them.
    pub fn is_easy_browser_use(self) -> bool {
        let root = self.root();
        root.is_chrome() && (!root.visible() || root.alpha() == Some(0))
    }
}
impl From<HWND> for Win {
    fn from(h: HWND) -> Win {
        Win(h.0 as isize)
    }
}
unsafe extern "system" fn collect(h: HWND, found: LPARAM) -> BOOL {
    unsafe { (*(found.0 as *mut Vec<Win>)).push(Win::from(h)) };
    true.into()
}

/// The file a process runs from, remembered for a few seconds, since a list of windows asks for the same ones again and again
pub fn program_file(pid: u32) -> Option<PathBuf> {
    static KNOWN: LazyLock<Mutex<HashMap<u32, (Option<PathBuf>, Instant)>>> = LazyLock::new(Mutex::default);
    if let Some((file, at)) = lock(&KNOWN).get(&pid)
        && at.elapsed() < Duration::from_secs(5)
    {
        return file.clone();
    }
    let file = sys::program_of(pid);
    let mut known = lock(&KNOWN);
    known.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(5));
    known.insert(pid, (file.clone(), Instant::now()));
    file
}
pub fn program_name(pid: u32) -> String {
    program_file(pid).and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned())).unwrap_or_default()
}

/// One display: its place and the part of it apps may use, each left, top, width and height, and how much Windows enlarges things
#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    pub rect: [i32; 4],
    pub work: [i32; 4],
    pub scale: f64,
    pub main: bool,
}
/// Every display, the main one first and the others from left to right
pub fn displays() -> Vec<Display> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
        let place = |r: RECT| [r.left, r.top, r.right - r.left, r.bottom - r.top];
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut dpi, mut same) = (96, 96);
        unsafe {
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
                let display = Display { rect: place(info.rcMonitor), work: place(info.rcWork), scale: f64::from(dpi) / 96.0, main: info.dwFlags & MONITORINFOF_PRIMARY != 0 };
                (*(found.0 as *mut Vec<Display>)).push(display);
            }
        }
        true.into()
    }
    let mut found: Vec<Display> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut found as isize)) };
    found.sort_by_key(|d| (!d.main, d.rect[0], d.rect[1]));
    found
}

/// How often the clipboard has changed, and the process that put there what it holds
pub fn clipboard_now() -> (u32, u32) {
    use windows::Win32::System::DataExchange::{GetClipboardOwner, GetClipboardSequenceNumber};
    unsafe { (GetClipboardSequenceNumber(), GetClipboardOwner().map_or(0, |owner| Win::from(owner).pid())) }
}
