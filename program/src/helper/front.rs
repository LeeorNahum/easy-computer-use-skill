//! The front window, the mouse and the keyboard. Only the front helper works here, for the few things no other way reaches: it
//! brings a window forward, does one step with real input, and gives the front and the pointer back. One such step runs at a time
//! across this program and Easy Browser Use, which share a lock for it.
//!
//! A person comes first. A step begins once their own mouse and keyboard have been still for a moment, and stops when they start.
//! Only input from a device counts as theirs, so agents do not hold each other up.
use super::{
    desktop::*,
    gate::{self, By, Pass, What},
    uia::Record,
};
use crate::{common::*, sys};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        LazyLock, Mutex, MutexGuard, TryLockError,
        atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering::SeqCst},
    },
};
use windows::{
    Win32::{
        Foundation::*,
        System::{SystemInformation::GetTickCount, Threading::*},
        UI::{Input::KeyboardAndMouse::*, Input::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

pub fn handle(op: &str, p: &Value) -> Outcome {
    match op {
        "front.input" => input(p),
        "front.show" => show(p),
        // The action after pointing is done, or an agent looks at what the pointing showed
        "front.home" => {
            let _turn = turn(at_most(5000, "Nothing was done.")?)?;
            stop_pointing();
            Ok(json!({}))
        }
        "front.keep" => Ok(json!({ "pointing": keep_pointing() })),
        // Plays a person who touches the keyboard, which no program can do for real
        #[cfg(debug_assertions)]
        "front.touch" => {
            LAST.store(now_ms(), SeqCst);
            COUNT.fetch_add(1, SeqCst);
            Ok(json!({}))
        }
        // A step that hangs while it has the lock, before it changed anything
        #[cfg(debug_assertions)]
        "front.hang" => {
            let _turn = turn(5000)?;
            pause(p["ms"].as_i64().unwrap_or(0));
            Ok(json!({}))
        }
        // The same for somebody who clicks, in the helper that is asked
        #[cfg(debug_assertions)]
        "front.choose" => {
            CHOSE.store(now_ms(), SeqCst);
            Ok(json!({}))
        }
        // Before a helper with administrator rights works, so that the lock is there and everybody can take it
        "front.ready" => Ok(json!({ "lock": LOCK.is_some() })),
        _ => Err(fail("INVALID_ARGUMENT", format!("Unknown op '{op}'"))),
    }
}

// ---------- the person at the computer ----------

/// When a device last sent input, and how often it has
static LAST: AtomicI64 = AtomicI64::new(0);
static COUNT: AtomicU64 = AtomicU64::new(0);
/// How long the mouse and the keyboard have to be still before a step
const STILL_MS: i64 = 700;

/// When somebody last did what can bring a window forward: a click, Enter, or a switch with Alt and Tab or a Windows key. 0 once a window
/// came forward by it.
static CHOSE: AtomicI64 = AtomicI64::new(0);
/// The window the click or Enter was in, and 0 after a switch
static CHOSE_IN: AtomicI64 = AtomicI64::new(0);
/// Where on the screen the click was, both numbers in one, and `NOWHERE` after a key
static CLICKED_AT: AtomicI64 = AtomicI64::new(NOWHERE);
const NOWHERE: i64 = i64::MIN;
/// When the last clicks were that this program did not send, by the clock Windows counts its messages with
static CLICKS: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// Whether there was such a click between two moments. That clock goes on in steps of 16 ms.
fn clicked_between(from: u32, to: u32) -> bool {
    lock(&CLICKS).iter().any(|at| at.wrapping_sub(from.wrapping_sub(16)) <= to.wrapping_sub(from).wrapping_add(32))
}
/// Whether the pointer still is where this program has put it
fn pointer_is_at((x, y): (i32, i32)) -> bool {
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) }.is_err() || (at.x - x).abs() <= 2 && (at.y - y).abs() <= 2
}
/// When this helper last heard of any input
static HEARD: AtomicI64 = AtomicI64::new(0);
/// The key this program sends to see whether an app has worked off what came before. Windows gives it to no real key.
const MARK: u16 = 0xe8;
/// Marks the clicks this program sends, which are nobody's choice
const OURS: usize = 0x4543_5533;

unsafe extern "system" fn heard(h: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_INPUT {
        let (raw, head) = (HRAWINPUT(l.0 as *mut _), size_of::<RAWINPUTHEADER>() as u32);
        let mut from = RAWINPUTHEADER::default();
        let mut size = head;
        if unsafe { GetRawInputData(raw, RID_HEADER, Some((&raw mut from).cast()), &mut size, head) } != u32::MAX {
            let device = !from.hDevice.is_invalid();
            if device {
                LAST.store(now_ms(), SeqCst);
                COUNT.fetch_add(1, SeqCst);
            }
            let by_mouse = from.dwType == RIM_TYPEMOUSE.0;
            let mut switched = false;
            let chose = if by_mouse {
                // A click also counts when a program sent it, since that is how somebody at another computer clicks here
                let mut all = RAWINPUT::default();
                let mut size = size_of::<RAWINPUT>() as u32;
                let got = unsafe { GetRawInputData(raw, RID_INPUT, Some((&raw mut all).cast()), &mut size, head) } != u32::MAX;
                got && unsafe { all.data.mouse.Anonymous.Anonymous.usButtonFlags != 0 && all.data.mouse.ulExtraInformation as usize != OURS }
            } else {
                // Which key it was is not read, only whether one of these is down. Alt alone opens a menu. With Tab it switches windows, and
                // letting go of it chooses one, so the event after that counts too.
                static SWITCHES: AtomicBool = AtomicBool::new(false);
                let now = [VK_LWIN, VK_RWIN].into_iter().any(held) || held(VK_MENU) && (SWITCHES.load(SeqCst) || held(VK_TAB) || held(VK_ESCAPE));
                switched = SWITCHES.swap(now, SeqCst) || now;
                switched || device && held(VK_RETURN)
            };
            if chose {
                // Where the pointer was then. By now it can be elsewhere.
                let (then, clicked) = (unsafe { GetMessagePos() }, by_mouse);
                let at = POINT { x: i32::from(then as u16 as i16), y: i32::from((then >> 16) as u16 as i16) };
                super::stage::trace(&format!("heard a {} by {}{}", if by_mouse { "click" } else if switched { "switch" } else { "Enter" }, if device { "a device" } else { "a program" }, if clicked { format!(" at {},{}", at.x, at.y) } else { String::new() }));
                CLICKED_AT.store(if clicked { i64::from(at.x) << 32 | i64::from(at.y as u32) } else { NOWHERE }, SeqCst);
                CHOSE_IN.store(if switched { 0 } else if clicked { Win::from(unsafe { WindowFromPoint(at) }).root().0 as i64 } else { Win::foreground().root().0 as i64 }, SeqCst);
                CHOSE.store(now_ms(), SeqCst);
                if clicked {
                    let mut last = lock(&CLICKS);
                    if last.len() > 20 {
                        last.remove(0);
                    }
                    last.push(unsafe { GetMessageTime() } as u32);
                }
            }
        }
    }
    if message == WM_INPUT {
        // Last, since whoever sees this goes by what was noted above
        HEARD.store(now_ms(), SeqCst);
    }
    unsafe { DefWindowProcW(h, message, w, l) }
}
/// The window that hears of input, made once
static EAR: LazyLock<isize> = LazyLock::new(|| {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(heard), lpszClassName: w!("EasyComputerUseInput"), ..Default::default() };
        RegisterClassW(&class);
        let made = CreateWindowExW(WINDOW_EX_STYLE(0), class.lpszClassName, w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None);
        let _ = tell.send(made.as_ref().map_or(0, |win| win.0 as isize));
        if made.is_err() {
            return;
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    });
    told.recv().unwrap_or(0)
});
/// Whether this helper listens for as long as it runs
static ALWAYS: AtomicBool = AtomicBool::new(false);
/// Listens to the mouse and the keyboard, or no longer. Each movement of the mouse wakes whoever listens, so most helpers do it only
/// while they watch the front.
pub fn listen(on: bool) {
    if !on && ALWAYS.load(SeqCst) {
        return;
    }
    let (flags, target) = if on { (RIDEV_INPUTSINK, HWND(*EAR as *mut _)) } else { (RIDEV_REMOVE, HWND::default()) };
    let device = |usage| RAWINPUTDEVICE { usUsagePage: 1, usUsage: usage, dwFlags: flags, hwndTarget: target };
    if let Err(error) = unsafe { RegisterRawInputDevices(&[device(2), device(6)], size_of::<RAWINPUTDEVICE>() as u32) } {
        log_to("helper.log", &format!("a person's input cannot be heard: {}", error.message()));
    }
}
/// Starts to listen for a person's own input. What programs send carries no device, so it does not count.
pub fn begin() {
    // Nothing is known of what came before, so a step in the first moments waits as if somebody had just used it
    LAST.store(now_ms(), SeqCst);
    ALWAYS.store(true, SeqCst);
    listen(true);
}
/// Whether the window in front now, which took the place of `home`, is somebody's choice. Only known while this helper listens. Typing does
/// not count, and neither does a key a program sends itself to be let in front, as Chromium does.
///
/// A click chooses the window it is in, and one on the taskbar or in the Start menu whatever comes of it. A click or Enter in another window
/// can bring one forward as well, as on a link. But an app that something is done in comes forward by itself, so that counts only while
/// nothing has been done in it, `quiet_since` some time before.
pub fn just_chose(home: Win, now: Win, quiet_since: Option<i64>) -> bool {
    let (at, ago) = (CHOSE.load(SeqCst), now_ms() - CHOSE.load(SeqCst));
    if CHOSE_IN.load(SeqCst) == 0 {
        return ago < 1000;
    }
    let chosen = clicked(home, now);
    ago < 2500 && (chosen.is_some_and(|win| win == now.root() || super::stage::is_shell(win)) || quiet_since.is_some_and(|since| at > since + 300))
}
/// The window somebody has just clicked in, when that is another one than `home`, which had the front
pub fn clicked(home: Win, now: Win) -> Option<Win> {
    let (chose_in, at) = (Win(CHOSE_IN.load(SeqCst) as isize), CLICKED_AT.load(SeqCst));
    if now_ms() - CHOSE.load(SeqCst) >= 2500 || chose_in.is_none() || at == NOWHERE || chose_in == home.root() {
        return None;
    }
    // The other window can lie over the place already when the click is heard of. Where the one that had the front lay, it was in that one.
    let (x, y) = ((at >> 32) as i32, at as i32);
    let [l, t, w, h] = home.seen_rect();
    (now.on_top() || !((l..l + w).contains(&x) && (t..t + h).contains(&y))).then_some(chose_in)
}
/// The same, if they did it after a moment
pub fn clicked_since(home: Win, from: i64) -> Option<Win> {
    clicked(home, home).filter(|_| CHOSE.load(SeqCst) >= from)
}
/// Whether somebody has just clicked in a window
fn just_clicked_in(win: Win) -> bool {
    now_ms() - CHOSE.load(SeqCst) < 2500 && !win.is_none() && CHOSE_IN.load(SeqCst) == win.root().0 as i64
}
/// Somebody's last choice has brought a window forward, so nothing that comes after is due to it
pub fn choice_is_made() {
    CHOSE.store(0, SeqCst);
}
/// Whether this helper has heard of the last input there was. Windows can change the front window a moment before it tells of the click, and
/// a longer one when the PC is busy.
pub fn has_heard_all() -> bool {
    still_for() > 200 || !has_missed()
}
/// Whether there was input in the last second that this helper did not hear of, as when it came right before it began to listen
pub fn has_missed() -> bool {
    let still = i64::from(still_for());
    // Windows counts that time in steps of 16 ms
    still < 1000 && now_ms() - HEARD.load(SeqCst) > still + 20
}
/// How long nobody has used the mouse or the keyboard, in milliseconds, a program that sends input included
pub fn still_for() -> u32 {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if !unsafe { GetLastInputInfo(&mut last) }.as_bool() {
        return u32::MAX;
    }
    unsafe { GetTickCount() }.wrapping_sub(last.dwTime)
}
fn held(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}
/// Whether a person holds a key or mouse button down. A key can be down for a while without a sign of it. One that is down though no
/// device has sent anything for several seconds was left that way by a program. The key this program marks its own input with is nobody's.
fn any_held() -> bool {
    now_ms() - LAST.load(SeqCst) < 5000 && (1..255).any(|key| key != MARK && held(VIRTUAL_KEY(key)))
}
/// Waits until the person's hands are still, for as long as the request allows
/// Gives how much input there has been until then, so that whatever comes after it is noticed
fn wait_for_pause(limit: i64) -> Outcome<u64> {
    let end = now_ms() + limit;
    loop {
        let count = COUNT.load(SeqCst);
        if now_ms() - LAST.load(SeqCst) >= STILL_MS && !any_held() {
            return Ok(count);
        }
        if now_ms() >= end {
            return Err(fail("USER_BUSY", "Nothing was sent."));
        }
        pause(20);
    }
}

// ---------- one step at a time ----------

/// The lock Easy Browser Use takes for its own steps on the desktop
struct Turn(HANDLE);
static TURNS: AtomicU64 = AtomicU64::new(0);
/// Whether a thread of this helper has the lock now
pub fn has_turn() -> bool {
    TURNS.load(SeqCst) > 0
}
impl Drop for Turn {
    fn drop(&mut self) {
        TURNS.fetch_sub(1, SeqCst);
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}
/// Held open by the front helper for as long as it runs
static LOCK: LazyLock<Option<isize>> = LazyLock::new(|| the_lock().ok().map(|mutex| mutex.0 as isize));
/// The helper for one app with administrator rights only takes the one there is. The front helper makes it, and where Windows gives
/// administrator rights to every program, it says that this user's programs without them may take it too.
fn the_lock() -> Outcome<HANDLE> {
    let name = sys::wide(r"Local\easy-browser-use-helper-desktop");
    let name = PCWSTR(name.as_ptr());
    if only().is_some() {
        return Ok(unsafe { OpenMutexW(SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000 | 1), false, name) }?);
    }
    if sys::elevated() {
        return Ok(sys::open_to_this_user(|who| unsafe { CreateMutexW(Some(who), false, name) })?);
    }
    Ok(unsafe { CreateMutexW(None, false, name) }?)
}
fn turn(limit: i64) -> Outcome<Turn> {
    let mutex = the_lock()?;
    let got = unsafe { WaitForSingleObject(mutex, limit.clamp(0, 600_000) as u32) };
    if got != WAIT_OBJECT_0 && got != WAIT_ABANDONED {
        let _ = unsafe { CloseHandle(mutex) };
        return Err(fail("DESKTOP_BUSY", "Nothing was sent."));
    }
    TURNS.fetch_add(1, SeqCst);
    Ok(Turn(mutex))
}

// ---------- the front ----------

/// How long an app gets to answer before Windows is asked to do something with its window without waiting for it
const MOMENT_MS: i64 = 200;
/// The longest that an app may take over a piece of text
const TAKES_MS: i64 = 8000;
/// How long the front waits for the turn below. The watch over the front asks again and again, and holds up others meanwhile.
const JOIN_MS: i64 = 40;
/// Held while a thread of this program shares the input of others, so that two such threads never tie together what is apart
static JOINING: Mutex<()> = Mutex::new(());
/// Waits for the turn to share input. Whoever has it may be handing the front to or from a window of the thread that waits here, and
/// Windows then waits for that thread's answer, so it goes on answering.
///
/// It gives up after this many milliseconds. Whoever has the turn can be held by an app that shows a message and waits for its answer, and
/// that answer must not wait for the turn. So nothing may wait for it without a limit.
pub fn join_turn_within(ms: i64) -> Option<MutexGuard<'static, ()>> {
    let end = now_ms() + ms;
    loop {
        match JOINING.try_lock() {
            Ok(turn) => return Some(turn),
            Err(TryLockError::Poisoned(turn)) => return Some(turn.into_inner()),
            Err(TryLockError::WouldBlock) if now_ms() >= end => return None,
            Err(TryLockError::WouldBlock) => {
                let _ = unsafe { PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE) };
                pause(1);
            }
        }
    }
}

/// Windows lets a program change the front when it has just had a key pressed for it. So this asks for a key of its own, which then
/// reaches no other program, and sends it. Not while another key such as Control is held, since it is a different one then.
fn pressed_for_us() -> bool {
    const ID: i32 = 1;
    let mut message = MSG::default();
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE) }; // this thread gets messages from here on
    if [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(held) || unsafe { RegisterHotKey(None, ID, HOT_KEY_MODIFIERS(0), u32::from(MARK)) }.is_err() {
        return false;
    }
    let sent = send(&[key_input(MARK, 0, KEYBD_EVENT_FLAGS(0)), key_input(MARK, 0, KEYEVENTF_KEYUP)]);
    let (mut heard, end) = (false, now_ms() + 200);
    while sent && !heard && now_ms() < end {
        heard = unsafe { PeekMessageW(&mut message, None, WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool();
        pause(1);
    }
    let _ = unsafe { UnregisterHotKey(None, ID) };
    heard
}
/// Puts a window in front. Windows refuses a program in the background that merely asks, so this thread joins the input of the window
/// that has the front, which Windows takes as that one handing it over. It never joins the input of the other window as well: whoever shares
/// input shares the keyboard, and an app that is just giving its control the focus would then take the keyboard from the field a person
/// types in. They would have their window in front and type into nothing.
fn give_front(to: Win) {
    // Without the turn the input is not joined, and Windows is asked in the other ways
    let alone = join_turn_within(JOIN_MS);
    let now = Win::foreground();
    if now == to && !only_named(to) {
        return;
    }
    let me = unsafe { GetCurrentThreadId() };
    // Once the input is joined, Windows waits for that window at each step below. One that does not answer now is not joined, which is seen
    // long before Windows counts it as hanging.
    let theirs = Some(now).filter(|w| alone.is_some() && !w.is_none() && !w.hung() && w.pumping(MOMENT_MS)).map(Win::thread).filter(|t| *t != 0 && *t != me);
    unsafe {
        let joined = theirs.filter(|t| AttachThreadInput(me, *t, true).as_bool());
        // Joining forgets which keys are held, and what a person presses next with Control would come without it
        let hold_keys = || {
            let mut keys = [0u8; 256];
            if joined.is_some() && GetKeyboardState(&mut keys).is_ok() {
                for key in [VK_SHIFT, VK_LSHIFT, VK_RSHIFT, VK_CONTROL, VK_LCONTROL, VK_RCONTROL, VK_MENU, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN] {
                    keys[key.0 as usize] = keys[key.0 as usize] & 1 | if held(key) { 0x80 } else { 0 };
                }
                let _ = SetKeyboardState(&keys);
            }
        };
        hold_keys();
        // This waits for the window's app, and one that does not answer would hold up everybody. The next line brings it up as well.
        let answers = to.pumping(MOMENT_MS);
        if answers {
            let _ = BringWindowToTop(to.h());
        }
        let _ = SetForegroundWindow(to.h());
        if only_named(to) {
            let _ = SetActiveWindow(to.h());
        }
        // A Store app shares its input with nobody
        if Win::foreground() != to && pressed_for_us() {
            let _ = SetForegroundWindow(to.h());
            let end = now_ms() + 50;
            while Win::foreground() != to && now_ms() < end {
                pause(1);
            }
        }
        // This one would open a window that is minimized
        if Win::foreground() != to && answers && !to.minimized() {
            super::stage::trace("asked for the front the last way");
            SwitchToThisWindow(to.h(), true);
        }
        hold_keys();
        if let Some(thread) = joined {
            let _ = AttachThreadInput(me, thread, false);
        }
    }
}
/// Whether Windows names a window as the front one though it takes no keys, as it does with one that was minimized until another window
/// is activated. What cannot be asked counts as active.
fn only_named(win: Win) -> bool {
    let mut gui = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    Win::foreground() == win && unsafe { GetGUIThreadInfo(0, &mut gui) }.is_ok() && gui.hwndActive.is_invalid()
}
/// Tries until the window has the front, or the time is up
fn bring(to: Win, limit: i64) -> bool {
    let end = now_ms() + limit;
    while to.exists() {
        give_front(to);
        let look = now_ms() + 60;
        while Win::foreground() != to && now_ms() < look {
            pause(2);
        }
        if Win::foreground() == to {
            return true;
        }
        if now_ms() >= end {
            return false;
        }
    }
    false
}

/// Gives the front back to a window that an app took it from. When another step with the front is under way, here or in Easy Browser
/// Use, the front is that one's to give.
pub fn return_to(win: Win, limit: i64) -> bool {
    match turn(0) {
        Err(error) if error.code == "DESKTOP_BUSY" => false,
        _turn => bring(win, limit),
    }
}
/// The same with a single try, for a watch that looks again in a moment. False when the front is somebody else's to give.
pub fn return_now(win: Win) -> bool {
    match turn(0) {
        Err(error) if error.code == "DESKTOP_BUSY" => false,
        _turn => {
            give_front(win);
            true
        }
    }
}

/// The window in front and the pointer, while a step has them. On disk, so whoever comes after a helper that is gone can give them back.
fn record() -> PathBuf {
    STATE.join("front.json")
}
struct Before {
    front: Win,
    pointer: POINT,
}
impl Before {
    fn now(worked: Win) -> Outcome<Before> {
        let mut pointer = POINT::default();
        let _ = unsafe { GetCursorPos(&mut pointer) };
        let front = Win::foreground();
        let (pid, at) = (front.pid(), [pointer.x, pointer.y]);
        keep_json(&record(), &json!({ "window": front.0, "pid": pid, "began": sys::began(pid), "pointer": at, "at": now_ms(), "worked": worked.0, "helper": std::process::id() }))
            .map_err(|error| fail("INTERNAL", format!("The window in front could not be put on record ({error}), so nothing was sent.")))?;
        Ok(Before { front, pointer })
    }
    /// Gives both back. The pointer stays where it is once a person has used the mouse or the keyboard, and the front once they have
    /// gone to another window.
    fn give_back(&self, worked: Win, pointer_moved: bool, person: bool, by_person: bool) -> bool {
        if pointer_moved && !person {
            let _ = unsafe { SetCursorPos(self.pointer.x, self.pointer.y) };
        }
        // One that closed or hid itself when it lost the front, as a flyout does, would take keys nobody sees
        let to = if self.front.exists() && self.front.visible() { self.front } else { next_in_line(worked) };
        let home = to.is_none() || by_person || bring(to, 2000);
        if home {
            let _ = std::fs::remove_file(record());
        } else {
            log_to("helper.log", "the front could not be given back");
        }
        home
    }
}
/// The highest window that a person would call open, other than the one worked in. One that always stays on top is high up whether or not
/// anybody uses it, so it counts only when there is no other.
fn next_in_line(worked: Win) -> Win {
    let open = |w: &Win| *w != worked && w.root() != worked.root() && !w.minimized() && w.enabled() && crate::server::is_open_window(*w);
    let (on_top, others): (Vec<Win>, Vec<Win>) = Win::all().into_iter().filter(open).partition(|w| w.on_top());
    others.into_iter().chain(on_top).next().unwrap_or_default()
}
/// The window a helper which is gone worked in, while that one or nothing still has the front
fn left_with(from: &Value) -> Option<Win> {
    let (worked, now) = (Win(from["worked"].as_i64().unwrap_or(0) as isize), Win::foreground());
    let lately = now_ms() - from["at"].as_i64().unwrap_or(0) < 120_000;
    (lately && (now.is_none() || now.root() == worked.root())).then_some(worked)
}
/// The app with administrator rights that a helper which is gone left with the front
pub fn left_above() -> Option<u32> {
    let from = read_json(&record())?;
    let pid = left_with(&from).filter(|worked| worked.exists())?.app_pid();
    (!sys::is_ours(from["helper"].as_u64()? as u32) && sys::is_above(pid)).then_some(pid)
}
/// Gives back the front and the pointer that a helper which is gone had. Returns whether that has to be tried again, since a helper is
/// still at work on it or is just ending.
pub fn put_back_left() -> bool {
    let Some(from) = read_json(&record()) else { return false };
    let helper = from["helper"].as_u64().unwrap_or(0) as u32;
    if helper != std::process::id() && sys::is_ours(helper) {
        return true;
    }
    // Windows lets nobody without administrator rights take the front from a window that has them. The server has a helper with those
    // rights do it, which finds this record as it starts.
    if left_with(&from).is_some_and(|worked| sys::is_above(worked.app_pid())) {
        return true;
    }
    // It can have ended with a key or button down
    let stuck: Vec<INPUT> = [Button::Left, Button::Right, Button::Middle].into_iter().zip([VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]).filter(|(_, key)| held(*key)).map(|(which, _)| button_event(which, false)).collect();
    let keys = [VK_LCONTROL, VK_RCONTROL, VK_LSHIFT, VK_RSHIFT, VK_LMENU, VK_RMENU, VK_LWIN, VK_RWIN].into_iter().filter(|key| held(*key)).map(|key| key_event(key.0, false));
    send(&stuck.into_iter().chain(keys).collect::<Vec<_>>());
    if let Some(raised) = from["raised"].as_i64().map(|h| Win(h as isize)).filter(|w| w.exists()) {
        raise(raised, false);
    }
    let win = Win(from["window"].as_i64().unwrap_or(0) as isize);
    // Once another window has the front, both are where they belong. Whether anybody has used the mouse or the keyboard since says
    // nothing here, since the helper's own input counts as that too.
    if left_with(&from).is_some() && win.exists() && win.visible() && u64::from(win.pid()) == from["pid"].as_u64().unwrap_or(0) && Some(sys::began(win.pid())) == from["began"].as_u64() {
        if let (Some(x), Some(y)) = (from["pointer"][0].as_i64(), from["pointer"][1].as_i64()) {
            let _ = unsafe { SetCursorPos(x as i32, y as i32) };
        }
        let back = return_to(win, 2000);
        log_to("helper.log", if back { "gave back the front from a helper that is gone" } else { "the front could not be given back from a helper that is gone" });
    }
    let _ = std::fs::remove_file(record());
    false
}

// ---------- a window for the person ----------

/// Brings a window forward and leaves it there
fn show(p: &Value) -> Outcome {
    let win = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
    ready(win)?;
    let _turn = turn(at_most(20_000, "Nothing was done.")?)?;
    stop_pointing();
    super::stage::unmind_front(win, true); // an action done in this helper just before may still be watched
    wait_for_pause(at_most(4000, "Nothing was done.")?)?;
    acting("Nothing was done.")?;
    if win.minimized() {
        let _ = unsafe { ShowWindowAsync(win.h(), SW_RESTORE) };
        let end = now_ms() + 1500;
        while win.minimized() && now_ms() < end {
            pause(10);
        }
    }
    let top = win.popup();
    let front = bring(top, 2500) || Win::foreground().root() == win.root();
    pause(40); // whoever looks after the front sees that this was on purpose while the lock is still held
    Ok(json!({ "front": front }))
}
fn ready(win: Win) -> Outcome<()> {
    if !win.exists() {
        return Err(fail("WINDOW_GONE", "Nothing was done."));
    }
    if sys::screen_locked() {
        return Err(fail("SCREEN_LOCKED", "Nothing was done."));
    }
    if win.hung() {
        return Err(fail("APP_NOT_RESPONDING", "Nothing was done."));
    }
    if sys::is_above(win.app_pid()) {
        return Err(fail("NO_WAY", "The window belongs to a program that runs as administrator. Nothing was done."));
    }
    Ok(())
}

// ---------- real input ----------

/// Where the mouse goes: to a control, wherever it is by then, or to a point for what only a picture shows
enum Spot {
    Control(Record),
    Point(i32, i32),
}
impl Spot {
    fn what(&self) -> What<'_> {
        match self {
            Spot::Control(record) => What::Control(record),
            Spot::Point(x, y) => What::Point(*x, *y),
        }
    }
}
/// One thing to do with the mouse or the keyboard
enum Do {
    /// Characters as they are, whatever the keyboard's layout. A line break is Shift with Enter, since Enter alone sends a message in many
    /// apps. In a terminal it is Enter.
    Text(String),
    /// A key by its number, with others held meanwhile
    Key { key: u16, with: Vec<u16>, times: u32 },
    /// Something the window's own helper would do, done here while the window is in front
    Act { op: String, params: Value },
    /// Gives a control the focus, and clicks it only when it is a field that does not take it otherwise
    Focus(Record, super::uia::Element),
    Move(i32, i32),
    /// Moves there and makes sure that nothing else lies there
    Point(Spot),
    Click { which: Button, spot: Spot, with: Vec<u16>, times: u32, into: bool },
    /// From one place to another, which can be in another window
    Drag { which: Button, with: Vec<u16>, from: (Win, Spot), to: (Win, Spot) },
    /// Notches up, and to the right
    Wheel { up: i32, right: i32, spot: Option<Spot>, with: Vec<u16> },
    Wait(i64),
}
#[derive(Clone, Copy, PartialEq)]
enum Button {
    Left,
    Right,
    Middle,
}

/// Reads the steps a request asks for. Each is an object with one of: text, key (with `with` and `times`), move, point, click (with `with` and
/// `times`), drag (two ends, each with `hwnd` when it is in another window), wheel (with `with`), focus, act, wait. A place is `on`, the
/// record of a control, or `at`, a point of the screen. Controls are looked for here, before the window comes forward, since that can take a
/// moment. In front, the gate only reads the one that was found once more.
fn steps(p: &Value) -> Outcome<Vec<Do>> {
    let bad = |what: &str| fail("INVALID_ARGUMENT", format!("{what} Nothing was sent."));
    let own = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
    let point = |v: &Value| -> Outcome<(i32, i32)> {
        match (v[0].as_i64(), v[1].as_i64()) {
            (Some(x), Some(y)) => Ok((x as i32, y as i32)),
            _ => Err(bad("A place is two whole numbers.")),
        }
    };
    let known = |win: Win, v: &Value| -> Outcome<Record> {
        let record = Record::from(v);
        super::read::resolve(win, &record, super::read::until()).map(|_| record)
    };
    let spot = |win: Win, step: &Value| -> Outcome<Spot> {
        if step["on"].is_object() {
            return Ok(Spot::Control(known(win, &step["on"])?));
        }
        point(&step["at"]).map(|(x, y)| Spot::Point(x, y))
    };
    let numbers = |v: &Value| -> Vec<u16> { v.as_array().into_iter().flatten().filter_map(|n| Some(n.as_u64()? as u16)).collect() };
    let button = |v: &Value| match v.as_str() {
        Some("right") => Button::Right,
        Some("middle") => Button::Middle,
        _ => Button::Left,
    };
    let mut all = Vec::new();
    // What is typed after a control was given the focus is typed into it
    let mut into: Option<Record> = None;
    for step in p["steps"].as_array().into_iter().flatten() {
        let with = numbers(&step["with"]);
        let times = step["times"].as_u64().unwrap_or(1).clamp(1, 1000) as u32;
        if let Some(text) = step["text"].as_str() {
            if let Some(record) = &into {
                gate::may(own, What::Control(record), By::Text(text))?;
            }
            all.push(Do::Text(text.replace("\r\n", "\n").replace('\r', "\n")));
        } else if let Some(key) = step["key"].as_u64() {
            all.push(Do::Key { key: key as u16, with, times });
        } else if step["click"].is_string() {
            all.push(Do::Click { which: button(&step["click"]), spot: spot(own, step)?, with, times: times.min(3), into: false });
        } else if step["drag"].is_array() {
            let end = |v: &Value| -> Outcome<(Win, Spot)> {
                if v.is_array() {
                    return point(v).map(|(x, y)| (own, Spot::Point(x, y)));
                }
                let win = v["hwnd"].as_i64().map_or(own, |hwnd| Win(hwnd as isize));
                Ok((win, spot(win, v)?))
            };
            all.push(Do::Drag { which: button(&step["button"]), with, from: end(&step["drag"][0])?, to: end(&step["drag"][1])? });
        } else if let Some(op) = step["act"].as_str() {
            all.push(Do::Act { op: op.into(), params: step["params"].clone() });
        } else if step["focus"].is_object() {
            let record = known(own, &step["focus"])?;
            gate::may(own, What::Control(&record), By::Keys)?;
            let element = super::read::resolve(own, &record, super::read::until())?;
            into = Some(record.clone());
            all.push(Do::Focus(record, element));
        } else if step["point"] == true {
            all.push(Do::Point(spot(own, step)?));
        } else if step["point"].is_array() || step["move"].is_array() {
            let (x, y) = point(if step["point"].is_array() { &step["point"] } else { &step["move"] })?;
            all.push(if step["point"].is_array() { Do::Point(Spot::Point(x, y)) } else { Do::Move(x, y) });
        } else if step["wheel"].is_array() {
            let (right, up) = point(&step["wheel"])?;
            let there = step["on"].is_object() || !step["at"].is_null();
            all.push(Do::Wheel { up, right, spot: if there { Some(spot(own, step)?) } else { None }, with });
        } else if let Some(ms) = step["wait"].as_i64() {
            all.push(Do::Wait(ms.clamp(0, 5000)));
        } else {
            return Err(bad("A step is not one this knows."));
        }
    }
    if all.is_empty() { Err(bad("There is no step.")) } else { Ok(all) }
}

fn key_input(key: u16, unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(key), wScan: unit, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}
/// A press or release of a key as a keyboard sends it, with its scan code, which some programs read instead of the key
fn key_event(key: u16, down: bool) -> INPUT {
    let code = unsafe { MapVirtualKeyW(u32::from(key), MAPVK_VK_TO_VSC_EX) };
    let mut flags = if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
    let far = [VK_INSERT, VK_DELETE, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_RCONTROL, VK_RMENU, VK_LWIN, VK_RWIN, VK_APPS, VK_DIVIDE, VK_NUMLOCK, VK_SNAPSHOT];
    if code & 0xe000 == 0xe000 || far.contains(&VIRTUAL_KEY(key)) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    key_input(key, (code & 0xff) as u16, flags)
}
fn mouse_event(flags: MOUSE_EVENT_FLAGS, x: i32, y: i32, data: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: x, dy: y, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: OURS } } }
}
/// Moves the pointer the way a mouse does, across every display
fn move_event(x: i32, y: i32) -> INPUT {
    let metric = |which| unsafe { GetSystemMetrics(which) };
    let (left, top, width, height) = (metric(SM_XVIRTUALSCREEN), metric(SM_YVIRTUALSCREEN), metric(SM_CXVIRTUALSCREEN).max(1), metric(SM_CYVIRTUALSCREEN).max(1));
    // The middle of the pixel, so rounding never lands on the one beside it
    let scaled = |at: i32, size: i32| ((i64::from(at) * 65536 + 32768) / i64::from(size)) as i32;
    mouse_event(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, scaled(x - left, width), scaled(y - top, height), 0)
}
fn send(events: &[INPUT]) -> bool {
    events.is_empty() || unsafe { SendInput(events, size_of::<INPUT>() as i32) } as usize == events.len()
}

/// Puts a window over those that always stay on top, or back among the others, without activating it
fn raise(win: Win, up: bool) {
    // Windows waits for the window's app here. One that does not answer is only asked, so that nobody waits for it with the desktop held.
    let later = if win.pumping(MOMENT_MS) { SET_WINDOW_POS_FLAGS(0) } else { SWP_ASYNCWINDOWPOS };
    let _ = unsafe { SetWindowPos(win.h(), Some(if up { HWND_TOPMOST } else { HWND_NOTOPMOST }), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | later) };
}

impl Win {
    /// The window that takes its input now: the last dialog or menu it opened, or itself
    fn popup(self) -> Win {
        let last = Win::from(unsafe { GetLastActivePopup(self.h()) });
        // A menu that takes its clicks without ever being in front cannot be brought there
        if last.is_none() || !last.visible() || last.ex_style().contains(WS_EX_NOACTIVATE) { self } else { last }
    }
}

/// This thread sharing the input of the window in front, for the length of a step. It begins before anything is sent, since Windows
/// counts the held keys anew when two threads join, and a Control that was on its way would be lost.
struct Joined {
    win: Win,
    me: u32,
    theirs: u32,
    _alone: Option<MutexGuard<'static, ()>>,
}
impl Joined {
    fn with(win: Win) -> Option<Joined> {
        let (me, theirs) = (unsafe { GetCurrentThreadId() }, win.thread());
        if theirs == 0 || win.hung() {
            return None;
        }
        let alone = join_turn_within(super::post::TURN_MS);
        unsafe { AttachThreadInput(me, theirs, true) }.as_bool().then_some(Joined { win, me, theirs, _alone: alone })
    }
    /// Waits until the program has taken all the input sent so far out of its queue. One that loses the front before that can throw the
    /// rest away, as WPF does. A last key that nothing is bound to goes in behind the input, and how Windows counts that key for the
    /// program changes when the program takes it.
    fn wait_until_taken(&self, limit: i64) -> bool {
        let count = || unsafe { GetKeyState(i32::from(MARK)) } & 1;
        let (before, end) = (count(), now_ms() + limit);
        let sent = send(&[key_input(MARK, 0, KEYBD_EVENT_FLAGS(0)), key_input(MARK, 0, KEYEVENTF_KEYUP)]);
        let mut taken = false;
        // One that hangs takes nothing more, and everybody waits for the front meanwhile
        while sent && !taken && now_ms() < end && !self.win.hung() {
            pause(3);
            taken = count() != before;
        }
        taken
    }
}
impl Drop for Joined {
    fn drop(&mut self) {
        let _ = unsafe { AttachThreadInput(self.me, self.theirs, false) };
    }
}

/// Whether keys go to the app in a window now, and no longer to the frame around it or to nobody
fn has_keyboard(win: Win) -> bool {
    let mut gui = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(0, &mut gui) }.is_ok() && !gui.hwndFocus.is_invalid() && Win::from(gui.hwndFocus).pid() == win.app_pid()
}
// ---------- pointing ----------

/// How long the pointer and the window stay where they are after pointing, and how far looks at the window can stretch that
const POINT_MS: i64 = 10_000;
const POINT_MOST_MS: i64 = 30_000;

/// What an app shows under the pointer goes when the pointer does. So after pointing both the pointer and the front stay until the
/// next action in that window, for some seconds at most. The lock is free meanwhile, and whoever else needs the front ends it.
struct Pointing {
    win: Win,
    before: Before,
    was_minimized: bool,
    raised: bool,
    over: Vec<Win>,
    /// How much input a person had given when it began
    count: u64,
    began: i64,
    until: i64,
}
static POINTING: Mutex<Option<Pointing>> = Mutex::new(None);
impl Pointing {
    /// Whether a window is the one pointed at or a menu it opened, which can have no tie to it
    fn holds(&self, win: Win) -> bool {
        win == self.win || win.root() == self.win.root() || (win.app_pid() == self.win.app_pid() && !win.style().contains(WS_CAPTION))
    }
    fn end(self) {
        if self.raised {
            raise(self.win, false);
        }
        let person = COUNT.load(SeqCst) != self.count;
        // One that came forward meanwhile did so by itself or for a person, and keeps the front
        let elsewhere = Win::foreground();
        let left = !elsewhere.is_none() && elsewhere != self.before.front && !self.holds(elsewhere);
        go_home(self.win, &self.before, &self.over, self.was_minimized, true, person, left);
    }
}
/// Gives the front and the pointer back when somebody was pointing. Needs the lock.
fn stop_pointing() {
    let pointing = lock(&POINTING).take();
    if let Some(pointing) = pointing {
        pointing.end();
    }
}
fn keep_pointing() -> bool {
    let mut pointing = lock(&POINTING);
    pointing.as_mut().map(|now| now.until = (now_ms() + POINT_MS).min(now.began + POINT_MOST_MS)).is_some()
}
/// Ends it when its time is up, and at once when a person uses the mouse or the keyboard
fn watch_pointing(began: i64) {
    std::thread::spawn(move || {
        loop {
            pause(15);
            match &*lock(&POINTING) {
                Some(now) if now.began == began => {
                    if now_ms() < now.until && COUNT.load(SeqCst) == now.count {
                        continue;
                    }
                }
                _ => return,
            }
            // Whoever has the lock ends it on the way, or is done in a moment
            if let Ok(_turn) = turn(200) {
                let mine = lock(&POINTING).take_if(|now| now.began == began);
                if let Some(now) = mine {
                    now.end();
                }
            }
        }
    });
}
/// Gives back the front and the pointer after a step, with the window behind what lay over it before. Returns whether that worked.
fn go_home(win: Win, before: &Before, over: &[Win], was_minimized: bool, moved: bool, person: bool, by_person: bool) -> bool {
    if before.front == win {
        if moved && !person {
            let _ = unsafe { SetCursorPos(before.pointer.x, before.pointer.y) };
        }
        let _ = std::fs::remove_file(record());
        // Windows had named it as the front one though it was minimized
        if was_minimized && !person {
            let _ = unsafe { ShowWindowAsync(win.h(), SW_SHOWMINNOACTIVE) };
        }
        return true;
    }
    let home = before.give_back(win, moved, person, by_person);
    if home && Win::foreground() != win {
        if was_minimized {
            let _ = unsafe { ShowWindowAsync(win.h(), SW_SHOWMINNOACTIVE) };
        } else if let Some(lowest) = Win::all().into_iter().rfind(|w| over.contains(w)) {
            let _ = unsafe { SetWindowPos(win.h(), Some(lowest.h()), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
        }
    }
    home
}

/// Does the steps in a window with the real mouse and keyboard, and gives the front and the pointer back
fn input(p: &Value) -> Outcome {
    let win = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
    let todo = steps(p)?;
    let clicks: Vec<(i32, i32)> = p["steps"].as_array().into_iter().flatten().filter(|step| step["click"].is_string()).filter_map(|step| Some((step["at"][0].as_i64()? as i32, step["at"][1].as_i64()? as i32))).collect();
    if let Some((x, y)) = clicks.first() {
        super::post::single_again(*x, *y);
    }
    ready(win)?;
    let _turn = turn(at_most(20_000, "Nothing was sent.")?)?;
    super::stage::unmind_front(win, false);
    let count = wait_for_pause(at_most(p["patience"].as_i64().unwrap_or(10_000), "Nothing was sent.")?)?;
    let began = now_ms();
    // The step after pointing goes on from there, and gives back what the pointing took
    let pointed = lock(&POINTING).take_if(|now| now.count == count && now.holds(win));
    stop_pointing();
    let after_pointing = pointed.is_some();
    let mut raised = false;
    let (win, mut before, was_minimized, over) = match pointed {
        Some(now) => {
            raised = now.raised;
            (now.win, now.before, now.was_minimized, now.over)
        }
        None => {
            let over = Win::all().into_iter().take_while(|w| *w != win).filter(|w| w.visible() && !w.on_top()).collect();
            (win, Before::now(win)?, win.minimized() || p["minimize"] == true, over)
        }
    };
    if win.minimized() {
        let _ = unsafe { ShowWindowAsync(win.h(), SW_RESTORE) };
        let end = now_ms() + 1500;
        while win.minimized() && now_ms() < end {
            pause(10);
        }
    }
    // One that was minimized can still be named as the front window, and takes no keys until it is brought forward like any other
    let was_named = was_minimized && before.front == win;
    let there = if was_named { bring(win.popup(), 1500) && !only_named(Win::foreground()) } else { before.front == win || after_pointing && Win::foreground().root() == win.root() || bring(win.popup(), 1500) };
    let to_front = now_ms() - began;
    let mut session = Session { win, count, sent: 0, pressed: false, moved: after_pointing, at: None, pressed_at: 0, presses: Vec::new(), slipped: false, down: Vec::new(), raised, joined: None, took_some: false, answer: None, home: before.front, taker: None, meant: None };
    let mut result = if there { Ok(()) } else { Err(fail("NO_FRONT", "Windows did not let the window come forward. Nothing was sent.")) };
    if there && !after_pointing && (before.front != win || was_named) {
        // It gives its field the focus while it answers for having the front
        win.pumping(1500.min(time_left()));
        pause(20);
        // A page that was covered drops the wheel, works off keys late and begins no drag until it is drawn again
        if win.class().starts_with("Chrome_WidgetWin_") && super::read::has_page(win) && !super::stage::is_drawn_in_front(win, 2500.min(time_left())) {
            result = Err(fail("NOT_VISIBLE", "The app did not draw its window in time. Nothing was sent."));
        }
        if win.class().starts_with("Chrome_WidgetWin_") {
            pause(100); // what it tells of its controls follows the drawing
        }
    }
    session.joined = if there { Joined::with(Win::foreground()) } else { None };
    // What a Store app has taken cannot be asked, since it shares its input with nobody. Its window has the front a moment before the app
    // in it has the keyboard, and keys sent in between are lost.
    let apart = there && session.joined.is_none();
    if apart {
        let has_it = |limit: i64| {
            let end = now_ms() + limit.min(time_left());
            while !has_keyboard(win) && now_ms() < end {
                pause(5);
            }
            has_keyboard(win)
        };
        // Now and then only the frame around it takes the front. Coming forward once more gives the app the keyboard.
        if !has_it(200) && before.front != win && COUNT.load(SeqCst) == count {
            give_front(before.front);
            pause(20);
            let again = bring(win.popup(), 1500);
            let has = has_it(500);
            super::stage::trace(&format!("the app in {} had not taken the keyboard. Brought forward again: {again}, has it now: {has}", win.0));
        }
        pause(30);
    }
    let (mut done, ready) = (0, result.is_ok());
    for step in todo.iter().filter(|_| ready) {
        result = session.run(step);
        if result.is_err() {
            break;
        }
        done += 1;
    }
    session.let_go();
    if let Some((x, y)) = clicks.last() {
        super::post::clicked_at(*x, *y);
    }
    // The key that asks whether the app has taken it all could close what the pointing opened, and the pointer waits in no queue
    let points = p["keep"] == true && result.is_ok();
    let taken = points || session.sent > 0 && session.taken(2500);
    let mut own = json!({});
    // One that hangs shows nothing of what it got, and everybody waits for the front meanwhile
    if let Some(taker) = session.taker.take().filter(|_| !win.hung()) {
        // Keys can do anything to what was typed before them, so a text counts when it is the last of the steps. Where text was sent, a caret
        // that moved says nothing of it.
        let texts = todo.iter().filter(|step| matches!(step, Do::Text(_))).count();
        let typed = if let (1, Some(Do::Text(text))) = (texts, todo.last()) { Some(text.clone()) } else { None };
        let mut keys = todo.iter().filter_map(|step| if let Do::Key { key, with, .. } = step { Some((*key, with.clone())) } else { None });
        let key = keys.next().filter(|_| texts == 0 && keys.next().is_none());
        // A field that no step names could hold a secret
        let secret = !todo.iter().any(|step| matches!(step, Do::Focus(record, _) if !record.secret));
        own = bounded("The app", 5000.min(time_left()), move || Ok(arrived(win, &taker, typed.as_deref(), key, secret))).unwrap_or_default();
    }
    if apart && session.sent > 0 {
        // It loses what it has not worked off when the front goes back
        for part in win.children().into_iter().filter(|part| part.pid() != win.pid()).take(3) {
            part.pumping(500.min(time_left()));
        }
        pause(120);
    }
    session.joined = None;
    if result.is_ok() {
        pause(p["settle"].as_i64().unwrap_or(20).clamp(0, 2000));
    }
    let person = COUNT.load(SeqCst) != session.count;
    if points && !person {
        let (now, away) = (now_ms(), now_ms() - began);
        *lock(&POINTING) = Some(Pointing { win, before, was_minimized, raised: session.raised, over, count: session.count, began: now, until: now + POINT_MS });
        watch_pointing(now);
        pause(40); // whoever looks after the front sees that this was on purpose while the lock is still held
        return Ok(json!({ "state": "done", "input": { "sent": session.sent, "steps": done, "of": todo.len(), "taken": true, "toFrontMs": to_front, "awayMs": away, "pointing": POINT_MS / 1000 } }));
    }
    if session.raised {
        raise(win, false);
    }
    let ended_in = Win::foreground();
    // Somebody clicked in a third window meanwhile, and this one can have come in front of it again right after
    if CHOSE.load(SeqCst) >= began - 200 && let Some(theirs) = clicked(before.front, win).filter(|theirs| theirs.root() != win.root() && theirs.visible() && !theirs.minimized() && !super::stage::is_shell(*theirs)) {
        before.front = theirs;
    }
    let away = now_ms() - began;
    let home = if p["stay"] == true {
        if session.moved && !person {
            let _ = unsafe { SetCursorPos(before.pointer.x, before.pointer.y) };
        }
        let _ = std::fs::remove_file(record());
        before.front == win
    } else {
        // Another window of the same app is somewhere else too
        go_home(win, &before, &over, was_minimized, session.moved, person, ended_in.root() != win.root() && (person || just_clicked_in(ended_in)))
    };
    // Somebody's click between our button's going down and coming up takes the button, the pointer or the front away from what was meant. The
    // app has taken the input all the same, so this is the only sign of it. Between the clicks of a double-click counts too.
    let disturbed = session.slipped || session.presses.first().zip(session.presses.last()).is_some_and(|((from, _), (_, to))| clicked_between(*from, *to));
    let facts = json!({ "sent": session.sent, "disturbed": disturbed, "steps": done, "of": todo.len(), "home": home, "taken": taken, "toFrontMs": to_front, "awayMs": away, "person": person });
    match result {
        Ok(()) => {
            let acted = session.answer.is_some();
            let mut answer = session.answer.unwrap_or_else(|| json!({ "state": "done" }));
            answer["input"] = facts;
            for (key, value) in own.as_object().into_iter().flatten() {
                answer[key] = value.clone();
            }
            if !taken && !acted {
                (answer["state"], answer["why"]) = (json!("unsure"), json!("The app had not taken all of the input yet when this ended."));
            }
            if !home && p["stay"] != true {
                answer["tookFront"] = json!("kept");
            }
            Ok(answer)
        }
        // Moving the pointer changed nothing
        Err(error) if !session.pressed => {
            not_acted();
            Err(error.with("input", facts))
        }
        Err(error) => Err(error.with("input", facts).with("outcomeUnknown", true)),
    }
}

/// What can be known of whatever took the keys, while the window still has the front: whether it changed, or the focus went elsewhere
fn arrived(win: Win, taker: &super::act::Own, typed: Option<&str>, key: Option<(u16, Vec<u16>)>, secret: bool) -> Value {
    let end = now_ms() + 350;
    loop {
        let holds = |all: &[u16], key: VIRTUAL_KEY| all.contains(&key.0);
        let caret = key.as_ref().is_some_and(|(key, with)| taker.caret_says(*key, super::post::Held { control: holds(with, VK_CONTROL), shift: holds(with, VK_SHIFT), alt: holds(with, VK_MENU) }));
        let changed = taker.moved(typed.is_some());
        let own = changed || caret;
        let elsewhere = !own && super::act::Own::in_front(win).is_ok_and(|now| now.rid() != taker.rid());
        if own || elsewhere || now_ms() >= end {
            let mut facts = json!({ "own": own, "focusMoved": elsewhere });
            if own {
                let here = || super::act::Own::in_front(win).is_ok_and(|now| now.rid() == taker.rid());
                let text = typed.filter(|_| !super::way::in_terminal(win));
                if let Some((there, of)) = text.and_then(|text| taker.part_of(text, std::time::Duration::from_secs(3), here)) {
                    facts["arrived"] = json!([there, of]);
                }
                taker.left(secret);
                // Where only the caret went, the field holds what it held
                if changed {
                    taker.tell(win, &mut facts);
                }
            }
            return facts;
        }
        pause(40);
    }
}

struct Session {
    win: Win,
    /// How much input a person had given when it began
    count: u64,
    sent: usize,
    /// A key or a button was sent, not only a movement
    pressed: bool,
    moved: bool,
    /// Where it was put last
    at: Option<(i32, i32)>,
    /// When a button went down, and the times from there until it came up again
    pressed_at: u32,
    presses: Vec<(u32, u32)>,
    /// By the time a button came up, the pointer or the front was no longer where the click was meant
    slipped: bool,
    /// Keys and buttons this holds down now
    down: Vec<Held>,
    /// The window was put over those that always stay on top
    raised: bool,
    joined: Option<Joined>,
    /// The program has shown that it takes what is sent
    took_some: bool,
    /// What came of an action that was done in the front
    answer: Option<Value>,
    /// The window that had the front before
    home: Win,
    /// What had the focus when the first key was sent
    taker: Option<super::act::Own>,
    /// The control that keys and text are meant for, once it was given the keyboard
    meant: Option<super::uia::Element>,
}
/// Gives the front back the moment a person uses the mouse or the keyboard while an action runs in a window that has the front for it.
/// Each bit of real input looks for a person by itself, and an action cannot, though it can take seconds.
struct Yield(std::sync::Arc<AtomicBool>);
impl Yield {
    fn to(home: Win, win: Win, count: u64) -> Yield {
        let over = std::sync::Arc::new(AtomicBool::new(home.is_none() || home == win));
        let seen = over.clone();
        std::thread::spawn(move || {
            while !seen.load(SeqCst) {
                if COUNT.load(SeqCst) != count {
                    if home.exists() && Win::foreground().root() == win.root() {
                        give_front(home);
                    }
                    return;
                }
                pause(5);
            }
        });
        Yield(over)
    }
}
impl Drop for Yield {
    fn drop(&mut self) {
        self.0.store(true, SeqCst);
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Key(u16),
    Button(Button),
}
impl Held {
    fn event(self, down: bool) -> INPUT {
        match self {
            Held::Key(key) => key_event(key, down),
            Held::Button(which) => button_event(which, down),
        }
    }
}
impl Session {
    /// Right before each bit of input: time left, nobody at the keyboard, and still the right program in front
    fn check(&self) -> Outcome<()> {
        let undone = if self.sent == 0 { "Nothing was sent." } else { "Part of it was sent." };
        at_most(1, undone)?;
        if COUNT.load(SeqCst) != self.count {
            return Err(fail("USER_BUSY", undone));
        }
        let front = Win::foreground();
        // Many programs have all their windows in one process, so the same program is not enough
        if front != self.win && front.root() != self.win.root() {
            let last = if self.sent == 0 { "" } else { " The last of it can have gone there." };
            return Err(fail("NO_FRONT", format!("Another window came to the front. {undone}{last}")));
        }
        Ok(())
    }
    /// The mouse works whatever lies under the pointer, which can be a window that always stays on top. Then the one meant goes over it
    /// for this step. Whether it lies there then is for the gate to say.
    fn clear_way(&mut self, (x, y): (i32, i32)) {
        let [l, t, w, h] = self.win.rect();
        if gate::lies_there(self.win, (x, y)).is_none() || !((l..l + w).contains(&x) && (t..t + h).contains(&y)) || self.win.on_top() {
            return;
        }
        // On record first, so it does not stay on top should this helper end now
        if let Some(mut from) = read_json(&record()) {
            from["raised"] = json!(self.win.0);
            let _ = keep_json(&record(), &from);
        }
        self.raised = true;
        raise(self.win, true);
        let end = now_ms() + 300;
        while gate::lies_there(self.win, (x, y)).is_some() && now_ms() < end {
            pause(10);
        }
    }
    /// Takes the pointer to a place, over whatever always stays on top there, and gives the point it went to
    fn go(&mut self, spot: &Spot, into: bool) -> Outcome<(i32, i32)> {
        // Where it is can be asked before anything else is moved. What lies over it is asked with the act.
        let (x, y) = match spot {
            Spot::Point(x, y) => (*x, *y),
            Spot::Control(_) => match gate::may(self.win, spot.what(), By::Mouse { into }) {
                Ok(at) => at,
                Err(error) if error.code == "COVERED" => gate::may(self.win, spot.what(), if into { By::PointerInto } else { By::Pointer })?,
                Err(error) => return Err(error),
            },
        };
        self.moved = true;
        // An app hears of the pointer only when it moves, and it can be there already
        self.slide(&[move_event(x + 1, y), move_event(x, y)])?;
        self.clear_way((x, y));
        pause(30);
        Ok((x, y))
    }
    /// Moves the pointer, which does nothing to an app that it could not undo, so it needs no pass
    fn slide(&mut self, events: &[INPUT]) -> Outcome<()> {
        self.check()?;
        self.sent += events.len();
        if send(events) { Ok(()) } else { Err(fail("INPUT_REFUSED", "Windows did not take all of the input.")) }
    }
    /// Does something with the mouse where a control is or at a point, once the pointer is there and the gate agrees. A control that moved
    /// meanwhile is followed.
    fn there(&mut self, spot: &Spot, into: bool, mut act: impl FnMut(&mut Session, &Pass) -> Outcome<()>) -> Outcome<()> {
        for _ in 0..4 {
            let at = self.go(spot, into)?;
            self.at = Some(at);
            let done = gate::through(self.win, spot.what(), By::Mouse { into }, |pass| if pass.at() == at { act(self, pass).map(|()| true) } else { Ok(false) })?;
            if done {
                return Ok(());
            }
        }
        Err(fail("NOT_IN_VIEW", "It kept moving, so nothing was pressed."))
    }
    /// Whether the program has taken everything sent so far
    fn taken(&self, limit: i64) -> bool {
        self.joined.as_ref().is_some_and(|joined| joined.wait_until_taken(limit.min(time_left())))
    }
    /// Waits until the app answers. False once Windows counts it as hanging, or after as long as a piece of text may take.
    fn answers(&self) -> bool {
        let end = now_ms() + TAKES_MS.min(time_left());
        while !self.win.pumping(200) {
            // What became of a window that is gone is for the next look at the front to say
            if !self.win.exists() {
                return true;
            }
            if self.win.hung() || now_ms() >= end {
                return false;
            }
        }
        true
    }
    /// Everything that a program takes as something done goes out here, and only with a pass
    fn send(&mut self, _: &Pass, events: &[INPUT]) -> Outcome<()> {
        self.check()?;
        self.sent += events.len();
        self.pressed = true;
        if send(events) { Ok(()) } else { Err(fail("INPUT_REFUSED", "Windows did not take all of the input.")) }
    }
    fn run(&mut self, step: &Do) -> Outcome<()> {
        match step {
            Do::Wait(ms) => pause(*ms),
            Do::Act { op, params } => {
                self.check()?;
                // A key held during the action shares the app's keyboard state as well, and waits for this to be over
                self.joined = None;
                let watch = Yield::to(self.home, self.win, self.count);
                let done = match op.as_str() {
                    #[cfg(debug_assertions)]
                    "test.wait" => {
                        pause(params["ms"].as_i64().unwrap_or(0));
                        Ok(json!({ "state": "done" }))
                    }
                    _ => super::ui::handle(op, params),
                };
                drop(watch);
                match done {
                    Ok(answer) => self.answer = Some(answer),
                    // It went behind another window meanwhile
                    Err(error) if error.data["inFront"] == true => return Err(fail("NO_FRONT", "Another window came to the front. Nothing was sent.")),
                    Err(error) => {
                        self.pressed |= super::desktop::has_acted();
                        return Err(error);
                    }
                }
            }
            Do::Focus(record, e) => {
                self.check()?;
                // A row that was chosen is something done, whatever becomes of the rest
                self.pressed |= super::act::choose_row(self.win, record, e)?;
                // Somebody at work in the field already has the caret, or what is chosen, where it belongs
                let had = super::read::has_keyboard(self.win, e).unwrap_or(false);
                let has = gate::through(self.win, What::Control(record), By::Keys, |_| Ok(e.take_focus()))?;
                gate::free(self.win)?;
                if !has {
                    if !e.is_field() {
                        return Err(fail("NO_FOCUS", "Nothing was sent."));
                    }
                    self.run(&Do::Click { which: Button::Left, spot: Spot::Control(record.clone()), with: Vec::new(), times: 1, into: true })?;
                    pause(60);
                }
                if !["option", "row", "treeitem"].contains(&e.kind()) {
                    // Some hand the keyboard on to the next one, at once or a moment later
                    pause(super::way::SETTLED_MS);
                    // The search box of Notepad says that it has the keyboard while the text has it, when it was asked behind other windows. In
                    // front it takes it, and otherwise a click brings it there, as a person's does.
                    // It can take a moment after the window came forward.
                    for _ in 0..6 {
                        if super::read::has_keyboard(self.win, e)? {
                            break;
                        }
                        e.ask_anew();
                        pause(super::way::SETTLED_MS);
                    }
                    if e.is_field() && !super::read::has_keyboard(self.win, e)? {
                        match self.run(&Do::Click { which: Button::Left, spot: Spot::Control(record.clone()), with: Vec::new(), times: 1, into: true }) {
                            Ok(()) => pause(super::way::SETTLED_MS),
                            // Where a click would hit something else, the field stays without the keyboard, and that is what the answer says
                            Err(error) if error.data["refused"] == true => {}
                            Err(error) => return Err(error),
                        }
                    }
                    if !super::read::has_keyboard(self.win, e)? {
                        return Err(fail("NO_FOCUS", "The control does not keep the keyboard, so nothing was sent."));
                    }
                    self.meant = Some(e.clone());
                }
                // A box can choose all it holds when it is given the focus, and what is typed next would then take its place
                match e.hwnd().filter(|own| super::post::is_edit(*own)) {
                    _ if had => {}
                    Some(edit) => drop(super::post::end_of_edit(edit)),
                    None if e.is_field() => e.caret_to_end(),
                    None => {}
                }
            }
            Do::Text(text) => {
                let meant = self.meant.clone();
                let what = meant.as_ref().map_or(What::Focus, What::Held);
                gate::may(self.win, what, By::Text(text))?;
                self.mind_taker();
                let mut some = false;
                // A field for a code or a date hands the keyboard on once it is full, so its first letters go one by one
                let single = meant.as_ref().filter(|e| !e.takes_lines()).map_or(0, |_| super::way::HANDS_ON);
                // In small pieces, each sent once the one before was taken. Keys that still wait in a program's queue go to whichever of
                // its windows has the front by the time it gets to them, so there are never more than a few.
                let mut answers = true;
                let terminal = super::way::in_terminal(self.win);
                if let Some(part) = self.taker.as_ref().and_then(super::act::Own::rich_text) {
                    pause(60); // a key sent before has its effect first
                    self.check()?;
                    gate::through(self.win, What::Part(part), By::Text(text), |pass| super::post::into_edit(pass, text))?;
                    self.sent += text.len();
                    self.pressed = true;
                    return Ok(());
                }
                let drawn = self.taker.as_ref().filter(|_| !terminal).and_then(super::act::Own::drawn_field);
                let with = if terminal { Vec::new() } else { vec![VK_SHIFT.0] };
                for (nth, line) in text.split('\n').enumerate() {
                    if nth > 0 {
                        self.run(&Do::Key { key: VK_RETURN.0, with: with.clone(), times: 1 })?;
                    }
                    let units: Vec<u16> = line.encode_utf16().collect();
                    let mut last = 0;
                    let (first, more) = units.split_at(if nth == 0 { single.min(units.len()) } else { 0 });
                    for piece in pieces(first, 1).into_iter().chain(pieces(more, if drawn.is_some() { 1 } else { 8 })) {
                        let mut events: Vec<INPUT> = Vec::new();
                        for unit in piece {
                            // PowerShell can make three of two same letters without a key of their own. A key that goes up between them parts them.
                            // MARK, which no program reacts to, does not, so it is the release of a key that hardly any keyboard has, without a press.
                            if terminal && *unit == last && unsafe { VkKeyScanW(*unit) } == -1 {
                                events.push(key_event(VK_F24.0, false));
                            }
                            last = *unit;
                            events.extend([key_input(0, *unit, KEYEVENTF_UNICODE), key_input(0, *unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]);
                        }
                        // A page takes the letter and hands the keyboard on a moment after its queue is empty
                        let alone = drawn.as_ref().or(meant.as_ref().filter(|e| piece.len() == 1 && !first.is_empty() && e.framework() == "Chrome"));
                        let before = alone.and_then(super::way::value_now);
                        // Asking an app that hangs takes its whole time, and everybody waits for the front meanwhile
                        if some && !self.answers() {
                            return Err(fail("APP_NOT_RESPONDING", "Part of it was sent."));
                        }
                        gate::through(self.win, what, By::Keys, |pass| self.send(pass, &events)).map_err(|error| if some { super::way::part_sent(error) } else { error })?;
                        some = true;
                        if let Some(e) = alone {
                            super::way::until_taken(e, &before);
                        }
                        if !answers {
                            pause(8);
                        } else if !self.taken(if self.took_some { TAKES_MS } else { 1500 }) {
                            // A program that never counts the mark is typed into all the same. One that did before has come to a halt.
                            if self.took_some {
                                return Err(fail("APP_NOT_RESPONDING", "Part of it was sent."));
                            }
                            answers = false;
                        }
                        self.took_some |= answers;
                        self.check()?;
                    }
                }
            }
            Do::Key { key, with, times } => {
                self.mind_taker();
                let meant = self.meant.clone();
                for n in 0..*times {
                    // The first of several can move the keyboard on, as Tab does
                    let what = meant.as_ref().filter(|_| n == 0).map_or(What::Focus, What::Held);
                    if n > 0 {
                        pause(12);
                    }
                    let mut events: Vec<INPUT> = with.iter().map(|k| key_event(*k, true)).collect();
                    events.extend([key_event(*key, true), key_event(*key, false)]);
                    events.extend(with.iter().rev().map(|k| key_event(*k, false)));
                    gate::through(self.win, what, By::Keys, |pass| self.send(pass, &events))?;
                }
            }
            Do::Move(x, y) => {
                self.moved = true;
                self.slide(&[move_event(*x, *y)])?;
            }
            Do::Point(spot) => self.there(spot, false, |_, _| Ok(()))?,
            Do::Click { which, spot, with, times, into } => self.there(spot, *into, |session, pass| {
                for key in with {
                    session.press(pass, Held::Key(*key))?;
                }
                for n in 0..*times {
                    if n > 0 {
                        pause(40);
                    }
                    session.press(pass, Held::Button(*which))?;
                    pause(25);
                    if cfg!(debug_assertions) {
                        pause(var("ECU_HOLD_PRESS_MS").and_then(|ms| ms.parse().ok()).unwrap_or(0)); // for a test that clicks in this very moment
                    }
                    session.release(Held::Button(*which));
                }
                for key in with.iter().rev() {
                    session.release(Held::Key(*key));
                }
                Ok(())
            })?,
            Do::Drag { which, with, from, to } => self.drag(*which, with, from, to)?,
            Do::Wheel { up, right, spot, with } => {
                let turn = |session: &mut Session, pass: &Pass| {
                    for key in with {
                        session.press(pass, Held::Key(*key))?;
                    }
                    // One notch at a time, as a wheel sends them
                    for (notches, flag) in [(up, MOUSEEVENTF_WHEEL), (right, MOUSEEVENTF_HWHEEL)] {
                        for _ in 0..notches.abs().min(100) {
                            session.send(pass, &[mouse_event(flag, 0, 0, WHEEL_DELTA as i32 * notches.signum())])?;
                            pause(8);
                        }
                    }
                    for key in with.iter().rev() {
                        session.release(Held::Key(*key));
                    }
                    Ok(())
                };
                let mut at = POINT::default();
                unsafe { GetCursorPos(&mut at) }?;
                self.there(spot.as_ref().unwrap_or(&Spot::Point(at.x, at.y)), false, turn)?;
            }
        }
        Ok(())
    }
    /// Remembers what has the focus before the first key, since only that can say whether the keys arrived
    fn mind_taker(&mut self) {
        if self.taker.is_none() {
            let win = self.win;
            self.taker = bounded("The app", 1000.min(time_left()), move || super::act::Own::in_front(win)).ok();
        }
    }
    /// Drags from one place to another. Both ends are asked for before the button goes down, and the far one again right before it is let go,
    /// since what is let go of falls on whatever lies there. Many boards make room once a card is taken, so the pointer follows a place that
    /// moves. One that keeps moving, or cannot be found any more, has the drag taken back. Neither window is raised for this, which could cover
    /// the other end.
    fn drag(&mut self, which: Button, with: &[u16], from: &(Win, Spot), to: &(Win, Spot)) -> Outcome<()> {
        let mouse = By::Mouse { into: false };
        let mut end = gate::may(to.0, to.1.what(), mouse)?;
        let start = gate::may(from.0, from.1.what(), mouse)?;
        let lay = to.0.rect();
        self.moved = true;
        self.slide(&[move_event(start.0, start.1)])?;
        self.at = Some(start);
        pause(40);
        gate::through(from.0, from.1.what(), mouse, |pass| {
            for key in with {
                self.press(pass, Held::Key(*key))?;
            }
            self.press(pass, Held::Button(which))
        })?;
        pause(60);
        // On the way in small moves, since many programs begin a drag only after the pointer has gone some pixels
        const MOVES: i32 = 12;
        const SAME_MS: i64 = 250;
        for n in 1..=MOVES {
            self.slide(&[move_event(start.0 + (end.0 - start.0) * n / MOVES, start.1 + (end.1 - start.1) * n / MOVES)])?;
            pause(12);
        }
        let mut meant = Err(fail("NOT_IN_VIEW", "The place to drop it kept moving, so it was taken back."));
        // A page tells of a new place some time after it has moved, so the place has to stay the same for a while
        let (mut since, limit) = (now_ms(), now_ms() + 2500);
        while now_ms() < limit {
            pause(60);
            // A point stays where it is on the screen, and means another place once its window has moved
            let now = if matches!(to.1, Spot::Point(..)) && to.0.rect() != lay { Err(fail("NOT_IN_VIEW", "The window with the place to drop it moved, so it was taken back.")) } else { gate::may(to.0, to.1.what(), mouse) };
            match now {
                Ok(at) if at == end && now_ms() - since >= SAME_MS => meant = Ok(()),
                Ok(at) if at == end => continue,
                Ok(at) => {
                    since = now_ms();
                    self.slide(&[move_event((end.0 + at.0) / 2, (end.1 + at.1) / 2), move_event(at.0, at.1)])?;
                    end = at;
                    continue;
                }
                Err(error) => meant = Err(error),
            }
            break;
        }
        if let Err(error) = meant {
            // Escape ends a drag that Windows runs. Any other ends where it began.
            send(&[key_event(VK_ESCAPE.0, true), key_event(VK_ESCAPE.0, false)]);
            pause(40);
            send(&[move_event(start.0, start.1)]);
            return Err(error);
        }
        self.at = Some(end);
        self.release(Held::Button(which));
        for key in with.iter().rev() {
            self.release(Held::Key(*key));
        }
        Ok(())
    }
    /// Holds a key or button down
    fn press(&mut self, pass: &Pass, what: Held) -> Outcome<()> {
        self.check()?;
        if let Held::Button(_) = what {
            if self.at.is_some_and(|at| !pointer_is_at(at)) {
                return Err(fail("USER_BUSY", if self.pressed { "Part of it was sent." } else { "The pointer was moved away. Nothing was pressed." }));
            }
            self.pressed_at = unsafe { GetTickCount() };
        }
        self.down.push(what);
        self.send(pass, &[what.event(true)])
    }
    /// Lets go of it, whatever else is going on, since one that stays down is held for everybody. This needs no pass.
    fn release(&mut self, what: Held) {
        self.sent += 1;
        if let Held::Button(_) = what {
            // A menu or list that the button opened can have the front, which is the app's own
            let front = Win::foreground();
            let ours = front.is_none() || front.root() == self.win.root() || front.app_pid() == self.win.app_pid() && !front.style().contains(WS_CAPTION);
            self.slipped |= !ours || self.at.is_some_and(|at| !pointer_is_at(at));
            self.presses.push((self.pressed_at, unsafe { GetTickCount() }));
        }
        if send(&[what.event(false)]) {
            self.down.retain(|h| *h != what);
        }
    }
    /// Lets go of what a step that ended early still holds, so no key or button stays down
    fn let_go(&mut self) {
        let events: Vec<INPUT> = self.down.drain(..).rev().map(|held| held.event(false)).collect();
        for _ in 0..3 {
            if send(&events) {
                return;
            }
            pause(20);
        }
        log_to("helper.log", "a key or button could not be let go of");
    }
}
/// Text in pieces of about this many units, never with the two halves of one character apart
fn pieces(units: &[u16], most: usize) -> Vec<&[u16]> {
    let (mut all, mut rest) = (Vec::new(), units);
    while !rest.is_empty() {
        let mut at = most.min(rest.len());
        if at < rest.len() && (0xd800..0xdc00).contains(&rest[at - 1]) {
            at += 1;
        }
        let (piece, more) = rest.split_at(at);
        all.push(piece);
        rest = more;
    }
    all
}
/// The button a person calls left or right, also where Windows has the two swapped
fn button_event(which: Button, down: bool) -> INPUT {
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let flags = match (which, swapped) {
        (Button::Left, false) | (Button::Right, true) => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
        (Button::Right, false) | (Button::Left, true) => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        (Button::Middle, _) => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
    };
    mouse_event(if down { flags.0 } else { flags.1 }, 0, 0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_cut_between_characters() {
        let units: Vec<u16> = "abc🙂d🙂".encode_utf16().collect();
        assert_eq!(pieces(&units, 4).iter().map(|p| String::from_utf16(p).unwrap()).collect::<Vec<_>>(), ["abc🙂", "d🙂"]);
        assert!(pieces(&[], 4).is_empty());
    }

    #[test]
    fn steps_are_read_whole_or_refused_before_anything_is_sent() {
        let count = |v: Value| steps(&json!({ "steps": v })).map(|all| all.len()).map_err(|e| e.code);
        assert_eq!(count(json!([{ "text": "a" }])), Ok(1));
        assert_eq!(count(json!([{ "click": "left", "at": [1, 2], "times": 2 }, { "key": 13 }, { "text": "a\nb" }])), Ok(3));
        assert_eq!(count(json!([{ "click": "left" }])), Err("INVALID_ARGUMENT".into()));
        assert_eq!(count(json!([{ "jump": 1 }])), Err("INVALID_ARGUMENT".into()));
        assert_eq!(count(json!([])), Err("INVALID_ARGUMENT".into()));
    }
}
