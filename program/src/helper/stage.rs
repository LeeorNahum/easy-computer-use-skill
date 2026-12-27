//! The invisible step. Chromium, which T3 Code and many other apps draw with, takes no clicks or keys in a window that is covered, and
//! draws no page in one that opened behind another. So for one step the window is made fully transparent, lets the pointer
//! through, and goes on top without being activated. Its look, place and order are on record on disk before anything changes,
//! and exactly those go back. When a helper is gone in the middle of it, the server puts the window back from that record.
//!
//! It is gentle: a window that shows already is never hidden, minimized or shown anew, since Windows then gives the front to another.
use super::{desktop::*, front};
use crate::{common::*, sys};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, AtomicIsize, Ordering::SeqCst},
    },
};
use windows::core::PCWSTR;
use windows::Win32::{
    Foundation::*,
    System::Threading::{CreateMutexW, GetCurrentThread, ReleaseMutex, SetThreadPriority, THREAD_PRIORITY_HIGHEST, WaitForSingleObject},
    UI::{Accessibility::NotifyWinEvent, WindowsAndMessaging::*},
};

/// How long a window may stay out of sight. After that it goes back whatever the step is doing.
const LIMIT_MS: i64 = 6000;
const UNSEEN: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0);
/// The child window Chromium gives a page. It hides it while the page counts as covered.
const PAGE_CLASS: &str = "Chrome_RenderWidgetHostHWND";
const CHROMIUM_CLASS: &str = "Chrome_WidgetWin_";

/// A window as it was before a step changed it
#[derive(Clone)]
struct Was {
    win: Win,
    /// Its process and when that began, since Windows gives a closed window's handle to another
    process: (u32, u64),
    /// Its extended style, when it was put out of sight
    look: Option<u32>,
    /// Whether it was minimized, and to what it would have come back
    minimized: Option<WINDOWPLACEMENT>,
    /// The windows that lay over it
    above: Vec<Win>,
    /// Its own windows that stay on top by themselves
    on_top: Vec<Win>,
    /// Whether it took input, which it does not while a dialog of its own waits
    enabled: bool,
    /// The window in front then, and when that was
    front: Win,
    at: i64,
}
struct Staged {
    was: Was,
    /// How many steps need it out of sight
    steps: u32,
    /// The app was told that the window is active, so that it takes keys
    attended: bool,
    /// It was told so before, and lost the front since
    again: bool,
    /// Somebody has brought the app forward since, so its window stays there
    chosen: bool,
    until: i64,
}
/// Every change to a window and its way back runs under this lock. A helper works in one app, so nobody else waits for it.
static STAGED: LazyLock<Mutex<HashMap<Win, Staged>>> = LazyLock::new(Mutex::default);

fn process_of(win: Win) -> (u32, u64) {
    let pid = win.pid();
    (pid, sys::began(pid))
}
fn record(win: Win) -> PathBuf {
    STATE.join(format!("window-{}.json", win.0))
}
fn placement(win: Win) -> Option<WINDOWPLACEMENT> {
    let mut at = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe { GetWindowPlacement(win.h(), &mut at) }.ok().map(|()| at)
}

impl Was {
    fn of(win: Win) -> Was {
        let above = Win::all().into_iter().take_while(|w| *w != win).filter(|w| w.visible()).collect();
        Was { win, process: process_of(win), look: None, minimized: win.minimized().then(|| placement(win)).flatten(), above, on_top: owned_on_top(win), enabled: win.enabled(), front: Win::foreground(), at: now_ms() }
    }
    fn write(&self) -> Outcome<()> {
        let minimized = self.minimized.map(|p| {
            let r = p.rcNormalPosition;
            json!({ "flags": p.flags.0, "min": [p.ptMinPosition.x, p.ptMinPosition.y], "max": [p.ptMaxPosition.x, p.ptMaxPosition.y], "normal": [r.left, r.top, r.right, r.bottom] })
        });
        let v = json!({ "window": self.win.0, "pid": self.process.0, "began": self.process.1, "look": self.look, "minimized": minimized, "above": self.above.iter().map(|w| w.0).collect::<Vec<_>>(), "onTop": self.on_top.iter().map(|w| w.0).collect::<Vec<_>>(), "enabled": self.enabled, "front": self.front.0, "at": self.at, "helper": std::process::id() });
        keep_json(&record(self.win), &v).map_err(|error| fail("INTERNAL", format!("The window could not be put on record ({error}), so it was left as it is.")))
    }
    fn read(from: &Value) -> Option<Was> {
        let numbers = |v: &Value| -> Vec<i32> { v.as_array().into_iter().flatten().filter_map(|n| Some(n.as_i64()? as i32)).collect() };
        let minimized = from["minimized"].as_object().and_then(|p| {
            let (min, max, normal) = (numbers(&p["min"]), numbers(&p["max"]), numbers(&p["normal"]));
            let ([a, b], [c, d], [l, t, r, m]) = (min[..].try_into().ok()?, max[..].try_into().ok()?, normal[..].try_into().ok()?);
            Some(WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                flags: WINDOWPLACEMENT_FLAGS(p["flags"].as_u64()? as u32),
                showCmd: SW_SHOWMINNOACTIVE.0 as u32,
                ptMinPosition: POINT { x: a, y: b },
                ptMaxPosition: POINT { x: c, y: d },
                rcNormalPosition: RECT { left: l, top: t, right: r, bottom: m },
            })
        });
        Some(Was {
            win: Win(from["window"].as_i64()? as isize),
            process: (from["pid"].as_u64()? as u32, from["began"].as_u64()?),
            look: from["look"].as_u64().map(|n| n as u32),
            minimized,
            above: from["above"].as_array().into_iter().flatten().filter_map(|w| Some(Win(w.as_i64()? as isize))).collect(),
            on_top: from["onTop"].as_array().into_iter().flatten().filter_map(|w| Some(Win(w.as_i64()? as isize))).collect(),
            enabled: from["enabled"] != false,
            front: Win(from["front"].as_i64().unwrap_or(0) as isize),
            at: from["at"].as_i64().unwrap_or(0),
        })
    }
    /// Whether the handle still names the window that was changed
    fn same_window(&self) -> bool {
        self.win.exists() && process_of(self.win) == self.process
    }
}

/// Each change of style waits for the window's own thread, so one that changes nothing is left out
fn set_look(win: Win, look: u32) {
    if win.ex_style().0 != look {
        unsafe { SetWindowLongPtrW(win.h(), GWL_EXSTYLE, look as isize) };
    }
}
fn order(win: Win, after: HWND) {
    let _ = unsafe { SetWindowPos(win.h(), Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER) };
}

/// The windows with a title bar that belong to a window and always stay on top, such as a dialog. Menus and tool tips do so by nature.
fn owned_on_top(win: Win) -> Vec<Win> {
    Win::all().into_iter().filter(|w| *w != win && w.on_top() && w.style().contains(WS_CAPTION) && w.root() == win.root()).collect()
}
/// A dialog that opens while its window is on top becomes one that always stays on top, over everything a person does. This puts it right
/// over its window again.
fn lower_dialogs(was: &Was) {
    for dialog in owned_on_top(was.win).into_iter().rev().filter(|w| !was.on_top.contains(w)) {
        trace(&format!("{} no longer stays on top", dialog.class()));
        order(dialog, HWND_NOTOPMOST);
        if Win::foreground().root() != was.win.root()
            && let Some(lowest) = Win::all().into_iter().rfind(|w| was.above.contains(w) && !w.on_top())
        {
            order(dialog, lowest.h());
        }
    }
}
/// Windows that went back a moment ago, whose dialog can still be on its way
static LATELY: LazyLock<Mutex<HashMap<Win, (i64, Was)>>> = LazyLock::new(Mutex::default);
const LATELY_MS: i64 = 5000;
/// Whether a dialog that has opened since waits in front of a window. Minimized, the window would take the dialog with it, and nobody could
/// answer it.
fn waits_for_dialog(was: &Was) -> bool {
    was.enabled && !was.win.enabled() && Win::all().into_iter().any(|w| w != was.win && w.visible() && w.enabled() && w.root() == was.win.root())
}

/// Puts a window on top and out of sight
fn hide(was: &Was) -> Outcome<()> {
    let win = was.win;
    set_look(win, was.look.unwrap_or_default() | UNSEEN.0);
    unsafe { SetLayeredWindowAttributes(win.h(), COLORREF(0), 0, LWA_ALPHA) }?;
    if was.minimized.is_some() {
        let _ = unsafe { ShowWindow(win.h(), SW_SHOWNOACTIVATE) };
    }
    order(win, HWND_TOPMOST);
    trace(&format!("puts {} out of sight, on top {}", win.0, win.on_top()));
    Ok(())
}

/// How long after an action an app can still take the front because of it, as with a dialog that comes a little later
const FRONT_MS: i64 = 1500;
/// An app that can take the front by itself, as Chromium does now and then when it comes back from being minimized
struct Minded {
    /// Until when it is watched, unless a window of it is still out of sight then
    until: i64,
    /// Where the front belongs
    home: Win,
    /// The windows of the app that something is done in
    worked: Vec<Win>,
    /// How many actions are under way in it, and when the last one ended
    acts: u32,
    ended: i64,
    /// Its windows that somebody brings forward on purpose
    granted: Vec<Grant>,
    /// When the front was last taken back from it
    returned: i64,
}
#[derive(Clone, Copy)]
struct Grant {
    win: Win,
    /// It is to stay in front. One that comes only for the real mouse or keyboard is taken back by whoever brought it.
    stays: bool,
    /// It was in front since
    seen: bool,
    at: i64,
}
/// Those for an app that nothing watches yet. An action that begins right after has to know of them.
static GRANTS: Mutex<Vec<Grant>> = Mutex::new(Vec::new());
/// The longest that bringing a window forward can take, with the wait for a person's pause and for others who have the front
const GRANT_MS: i64 = 25_000;
impl Minded {
    /// Whether a window is one that something is done in, or belongs to such a one, as its dialog does. That can be of another process.
    fn works_in(&self, win: Win) -> bool {
        self.worked.iter().any(|w| w.root() == win.root())
    }
    /// Whether the app has taken the front from the window it belongs to. Within one app only a window that is worked in counts, since the
    /// person at the other one may have opened a third.
    fn taken(&self, now: Win, pid: u32) -> bool {
        if now.is_none() || now.root() == self.home.root() || !self.has_home() {
            return false;
        }
        self.works_in(now) || (now.pid() == pid && self.home.pid() != pid)
    }
    /// Whether the window the front belongs to still shows. When a person closes or minimizes theirs, the next one is Windows' choice.
    fn has_home(&self) -> bool {
        self.home.exists() && self.home.visible() && !self.home.minimized()
    }
    /// Whether nothing is left to watch for. An action that never ended is not waited for without end.
    fn is_over(&self) -> bool {
        now_ms() > self.until + if self.acts == 0 { 0 } else { 60_000 }
    }
    /// Since when nothing is done in the app
    fn quiet_since(&self) -> Option<i64> {
        (self.acts == 0).then_some(self.ended)
    }
}
/// Whether a window is a menu, a list or a tip that some app has opened for a moment. In WPF such a one belongs to no other window as far as
/// Windows says, and still the front never belongs to it, since it is gone soon.
fn is_passing(win: Win) -> bool {
    let look = win.ex_style();
    win.class() == "#32768" || !win.style().contains(WS_CAPTION) && !look.contains(WS_EX_APPWINDOW) && (look.contains(WS_EX_TOOLWINDOW) || look.contains(WS_EX_NOACTIVATE))
}
/// Whether the front can belong to a window. The watch asks this again and again while a menu or the Start menu is open, and finding out whose
/// a window is takes long, so the last answer is kept.
fn can_be_home(win: Win) -> bool {
    static LAST: Mutex<(Win, bool)> = Mutex::new((Win(0), false));
    let mut last = lock(&LAST);
    if last.0 != win {
        *last = (win, !is_passing(win) && !is_shell(win));
    }
    last.1
}
/// Whether a window is one of Windows' own for going to others: the taskbar, the Start menu, the search or the switcher
pub fn is_shell(win: Win) -> bool {
    let program = win.program().to_lowercase();
    match program.trim_end_matches(".exe") {
        "explorer" => !["CabinetWClass", "ExploreWClass", "Progman", "WorkerW", "#32770"].contains(&win.class().as_str()),
        other => ["startmenuexperiencehost", "searchhost", "searchapp", "shellexperiencehost", "shellhost"].contains(&other),
    }
}
static MINDED: LazyLock<Mutex<HashMap<u32, Minded>>> = LazyLock::new(Mutex::default);
/// Whether the thread that watches runs. Changed only while the watch is locked.
static WATCHES: AtomicBool = AtomicBool::new(false);
/// Gives the front back the moment the app of a window takes it because of what is done there from now on. Agents work in a window
/// wherever it is, so nothing is gained by its coming forward.
///
/// The action is under way until what this returns is dropped. What it set off in the app can take a moment more, so the watch does too.
#[must_use]
pub fn mind_front(win: Win) -> Minding {
    Minding(watch_front(win, true))
}
/// An action under way in an app. It goes by the process, since an action can close the window it worked in.
pub struct Minding(u32);
impl Drop for Minding {
    fn drop(&mut self) {
        if let Some(minded) = lock(&MINDED).get_mut(&self.0) {
            minded.acts = minded.acts.saturating_sub(1);
            minded.ended = minded.ended.max(now_ms());
            // Another agent's action can still be under way in the same app
            if minded.acts == 0 {
                minded.until = now_ms() + FRONT_MS;
            }
        }
    }
}
/// Gives the process that is watched
fn watch_front(win: Win, acts: bool) -> u32 {
    let pid = win.pid();
    let mut all = lock(&MINDED);
    let until = now_ms() + LIMIT_MS;
    trace(&format!("watches {} for {}, the front is with {}", pid, win.0, Win::foreground().pid()));
    let minded = all.entry(pid).or_insert_with(|| Minded { until, home: Win::foreground(), worked: Vec::new(), acts: 0, ended: 0, returned: 0, granted: lock(&GRANTS).extract_if(.., |grant| grant.win.pid() == pid).filter(|grant| now_ms() - grant.at < GRANT_MS).collect() });
    minded.until = minded.until.max(until);
    minded.acts += u32::from(acts);
    // Whoever brought it forward is done with that, since nothing else is done in a window meanwhile
    minded.granted.retain(|grant| grant.win.root() != win.root());
    if !minded.worked.contains(&win) {
        minded.worked.push(win);
    }
    if !WATCHES.swap(true, SeqCst) {
        front::listen(true);
        std::thread::spawn(|| {
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
            while look_after() {
                pause(1);
            }
        });
    }
    pid
}
/// The same for a window that has just opened, whose app may already have the front
pub fn mind_new(win: Win, home: Win) {
    watch_front(win, false);
    if let Some(minded) = lock(&MINDED).get_mut(&win.pid()) {
        let until = now_ms() + 3000;
        // All that while it comes forward by itself
        (minded.home, minded.until, minded.ended) = (home, until, until);
    }
}
/// One look at who has the front. Says whether anything is left to watch.
///
/// The watch is locked throughout, so whoever ends it knows that it does nothing more. Nothing here waits for the lock of the windows
/// out of sight meanwhile, since whoever holds that one asks for this one.
fn look_after() -> bool {
    let (mut returned, mut chosen) = (None, None);
    let over: Vec<u32> = {
        let mut all = lock(&MINDED);
        if all.is_empty() {
            return stop_watching();
        }
        for (pid, minded) in all.iter_mut() {
            let now = Win::foreground();
            if cfg!(debug_assertions) {
                static SEEN: AtomicIsize = AtomicIsize::new(0);
                if SEEN.swap(now.0, SeqCst) != now.0 {
                    trace(&format!("sees {} in front, whose home is {}", now.0, minded.home.0));
                }
            }
            if !now.is_none() {
                minded.granted.retain(|grant| now.root() == grant.win.root() || !grant.seen && now_ms() - grant.at < GRANT_MS);
                if let Some(grant) = minded.granted.iter_mut().find(|grant| now.root() == grant.win.root()) {
                    grant.seen = true;
                    if grant.stays {
                        minded.home = now;
                    }
                    continue;
                }
            }
            if minded.taken(now, *pid) {
                if !front::has_heard_all() {
                    continue;
                }
                // Input nobody heard of can have been a click. Then a window that nothing is done in counts as somebody's choice.
                if front::just_chose(minded.home, now, minded.quiet_since()) || front::has_missed() && !minded.works_in(now) {
                    front::choice_is_made();
                    minded.home = now;
                    chosen = Some(now);
                    continue;
                }
                // Somebody clicked in a third window, and this one took the front in the same moment
                if let Some(win) = front::clicked(minded.home, now).filter(|win| win.exists() && win.visible() && !win.minimized()) {
                    minded.home = win;
                }
                let from = now_ms();
                if front::return_now(minded.home) {
                    minded.returned = from;
                    returned = Some(*pid);
                } else if now.is_chrome() {
                    // Easy Browser Use has the lock and brings one of its tabs forward for somebody
                    minded.home = now;
                    chosen = Some(now);
                }
            } else if now.root() == minded.home.root()
                && now_ms() - minded.returned < 500
                && let Some(win) = front::clicked_since(minded.home, minded.returned).filter(|win| win.exists() && win.visible() && !win.minimized() && !is_shell(*win))
            {
                // Somebody clicked in another window while the front was on its way back to this one, and that undid their click
                trace(&format!("{} was clicked while the front went back to {}", win.0, minded.home.0));
                front::choice_is_made();
                if front::return_now(win) {
                    (minded.home, minded.returned) = (win, 0);
                }
            } else if !now.is_none() && now != minded.home && can_be_home(now) && (!minded.works_in(now) || !minded.has_home()) {
                minded.home = now; // somebody went elsewhere, which is where it belongs from now on
                front::choice_is_made();
            }
        }
        all.iter().filter(|(_, m)| m.is_over()).map(|(pid, _)| *pid).collect()
    };
    if returned.is_none() && chosen.is_none() && over.is_empty() {
        return true;
    }
    if let Some(win) = chosen {
        trace(&format!("{} of {} was brought forward by somebody", win.0, win.pid()));
    } else if let Some(pid) = returned {
        trace(&format!("{pid} took the front, which goes back to {}", lock(&MINDED).get(&pid).map_or(0, |m| m.home.0)));
    }
    let mut staged = lock(&STAGED);
    for (win, staged) in staged.iter_mut() {
        // Losing the front told its window that it is not active, so it is told anew before the next key
        if Some(win.pid()) == returned && std::mem::take(&mut staged.attended) {
            staged.again = true;
        }
        staged.chosen |= chosen.is_some_and(|now| now.root() == win.root());
    }
    let mut all = lock(&MINDED);
    for pid in over {
        if all.get(&pid).is_some_and(Minded::is_over) && !staged.keys().any(|win| win.pid() == pid) {
            trace(&format!("watches {pid} no longer"));
            all.remove(&pid);
        }
    }
    if all.is_empty() { stop_watching() } else { true }
}
fn stop_watching() -> bool {
    front::listen(false);
    WATCHES.store(false, SeqCst);
    false
}
/// Somebody is about to bring this window forward on purpose, to stay there or for one step. The other windows of its app stay watched, since
/// somebody else can be at work in them.
pub fn unmind_front(win: Win, stays: bool) {
    for (other, staged) in lock(&STAGED).iter_mut() {
        staged.chosen |= other.root() == win.root();
    }
    // The window of a Store app belongs to a process of Windows, and what it shows to the app's own
    let pids = [win.pid(), win.app_pid()];
    let (grant, mut all) = (Grant { win, stays, seen: false, at: now_ms() }, lock(&MINDED));
    let mut known = false;
    for (_, minded) in all.iter_mut().filter(|(pid, _)| pids.contains(pid)) {
        minded.granted.retain(|other| other.win.root() != win.root());
        minded.granted.push(grant);
        known = true;
    }
    if !known {
        let mut waiting = lock(&GRANTS);
        waiting.retain(|other| other.win.root() != win.root() && now_ms() - other.at < GRANT_MS);
        waiting.push(grant);
    }
}
/// Tells a test what the watch saw and did, in the file it names
pub fn trace(what: &str) {
    if cfg!(debug_assertions) && let Some(file) = var("ECU_TRACE") {
        use std::io::Write;
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(file).and_then(|mut out| writeln!(out, "{} {what}", now_ms()));
    }
}

/// Where a test ends this process, to show what is left when that happens on the way back
fn stop_here(at: &str) {
    if cfg!(debug_assertions) && var("ECU_STOP").as_deref() == Some(at) {
        std::process::exit(9);
    }
}
/// Puts a window back and says whether it is as it was
fn restore(was: &Was, chosen: bool) -> bool {
    let win = was.win;
    let Some(look) = was.look else { return true };
    let topmost = look & WS_EX_TOPMOST.0 != 0;
    // The front goes back first when the app has taken it by itself. When another step holds the front, that is tried again later, and
    // the window goes back all the same.
    let home = lock(&MINDED).get(&was.process.0).map_or(was.front, |m| m.home);
    let granted = lock(&MINDED).get(&was.process.0).is_some_and(|m| m.granted.iter().any(|grant| grant.win.root() == win.root()));
    let taken = || !chosen && !granted && Minded { until: 0, home, worked: vec![win], acts: 0, ended: 0, returned: 0, granted: Vec::new() }.taken(Win::foreground(), was.process.0);
    if taken() {
        let back = front::return_to(home, 600);
        trace(&format!("{} has the front at the end of its step, given back: {back}", was.process.0));
    }
    let front = chosen && Win::foreground() == win;
    if !topmost {
        order(win, HWND_NOTOPMOST);
    }
    if let (Some(at), false) = (&was.minimized, front || waits_for_dialog(was)) {
        // One marked as never active has no place in the taskbar, and Windows would lay its title bar on the desktop instead
        set_look(win, win.ex_style().0 & !WS_EX_NOACTIVATE.0 | look & WS_EX_NOACTIVATE.0);
        stop_here("while minimizing");
        let _ = unsafe { ShowWindow(win.h(), SW_SHOWMINNOACTIVE) };
        let same = |now: WINDOWPLACEMENT| now.rcNormalPosition == at.rcNormalPosition && now.flags.contains(WPF_RESTORETOMAXIMIZED) == at.flags.contains(WPF_RESTORETOMAXIMIZED);
        if !placement(win).is_some_and(same) {
            let at = WINDOWPLACEMENT { showCmd: SW_SHOWMINNOACTIVE.0 as u32, ..*at };
            let _ = unsafe { SetWindowPlacement(win.h(), &at) };
        }
    } else if !front {
        // Whatever lay over it still does, wherever that is by now
        let lowest = Win::all().into_iter().rfind(|w| was.above.contains(w) && w.on_top() == topmost);
        if let Some(lowest) = lowest {
            order(win, lowest.h());
        }
    }
    if !topmost {
        lower_dialogs(was);
    }
    stop_here("before it shows");
    // It shows again only once it is back in its place
    unsafe {
        let _ = SetLayeredWindowAttributes(win.h(), COLORREF(0), 255, LWA_ALPHA);
    }
    set_look(win, look & !WS_EX_TOPMOST.0 | win.ex_style().0 & WS_EX_TOPMOST.0);
    let back = as_it_was(was, chosen);
    if !back || taken() {
        trace(&format!("{} is not as it was yet: minimized {}, has the front {}", was.process.0, win.minimized(), taken()));
    }
    back && (!taken() || now_ms() - was.at > 30_000)
}
/// Whether a window has the front and shows. Windows goes on naming one as the front window after it was minimized, until another takes
/// its place.
fn shown_in_front(win: Win) -> bool {
    Win::foreground() == win && !win.minimized()
}
/// Whether a window is as it was before the step: its marks, that it shows, and that it is minimized, unless somebody has it in front now
fn as_it_was(was: &Was, chosen: bool) -> bool {
    let (win, Some(look)) = (was.win, was.look) else { return true };
    let same_look = (win.ex_style().0 ^ look) & (UNSEEN.0 | WS_EX_TOPMOST.0) == 0 && (look & WS_EX_LAYERED.0 != 0 || win.alpha().is_none_or(|alpha| alpha == 255));
    same_look && (was.minimized.is_none() || win.minimized() || chosen && Win::foreground() == win || waits_for_dialog(was))
}

/// Puts a window back once no step needs it. One that is not seen as it was stays on record and is tried again.
fn put_back(all: &mut HashMap<Win, Staged>, win: Win, why: &str) {
    let Some(staged) = all.get_mut(&win) else { return };
    trace(&format!("puts {} back, {why}, with {} steps in it", win.0, staged.steps));
    if staged.was.same_window() && !restore(&staged.was, staged.chosen) {
        if staged.until != i64::MAX {
            log_to("helper.log", &format!("a window could not be put back yet ({})", win.0));
        }
        staged.until = i64::MAX;
        return;
    }
    if let Some(staged) = all.remove(&win)
        && staged.was.look.is_some_and(|look| look & WS_EX_TOPMOST.0 == 0)
    {
        lock(&LATELY).insert(win, (now_ms() + LATELY_MS, staged.was));
    }
    let _ = std::fs::remove_file(record(win));
}

/// Puts back what a step left, however the step ends
struct Held(Win, #[expect(dead_code, reason = "dropped last, which ends the watch")] Minding);
impl Drop for Held {
    fn drop(&mut self) {
        let mut all = lock(&STAGED);
        let Some(staged) = all.get_mut(&self.0) else { return };
        staged.steps -= 1;
        if staged.steps == 0 {
            if std::mem::take(&mut staged.attended) {
                if staged.was.minimized.is_some() {
                    tell_active(self.0, false);
                } else {
                    lock(&LINGERS).insert(self.0, now_ms() + LINGER_MS);
                }
            }
            put_back(&mut all, self.0, "its step is over");
        }
    }
}

/// How long a covered page still takes itself for active after a key was sent to one of its controls. Told otherwise at once, it would
/// close the menu that the key opened before anybody could read it.
const LINGER_MS: i64 = 15_000;
static LINGERS: LazyLock<Mutex<HashMap<Win, i64>>> = LazyLock::new(Mutex::default);
/// Pages that were told so before. One of them drops keys until it is told again that it is active.
static TOLD: LazyLock<Mutex<HashSet<Win>>> = LazyLock::new(Mutex::default);
/// Tells those whose time is up, or all of them, that they are not active. One that somebody has in front by now is. One that a step
/// works in is left for later, so `staged` is held meanwhile and no step begins.
fn end_lingering(all: bool, staged: &HashMap<Win, Staged>) {
    let due: Vec<Win> = lock(&LINGERS).extract_if(|win, until| all || (now_ms() > *until && !staged.contains_key(win))).map(|(win, _)| win).collect();
    for win in due {
        if win.exists() && Win::foreground() != win {
            trace("told that it is no longer active");
            tell_active(win, false);
        }
    }
}

/// Tells an app that its window became the active one with the focus, or no longer is, without making it so
fn tell_active(win: Win, active: bool) {
    let send = |message: u32, w: u32| drop(unsafe { SendMessageTimeoutW(win.h(), message, WPARAM(w as usize), LPARAM(0), SMTO_ABORTIFHUNG, 1000, None) });
    if active {
        send(WM_ACTIVATE, WA_ACTIVE);
        send(WM_SETFOCUS, 0);
        pause(40);
    } else {
        send(WM_KILLFOCUS, 0);
        send(WM_ACTIVATE, WA_INACTIVE);
    }
}
/// Whether another window of the same thread has the front, as when a person is at a second window of the same Edge. Told that it is active,
/// a Chromium window then really takes the front, since its thread may, and loses the keys when the front goes back.
pub fn is_beside_front(win: Win) -> bool {
    let now = Win::foreground();
    win.class().starts_with(CHROMIUM_CLASS) && !now.is_none() && now.root() != win.root() && now.thread() == win.thread()
}
/// Before keys are posted. A Chromium window that was minimized takes the mouse and drops every key, since no part of it has the focus.
/// It is told that it is active for the rest of the step, and no longer, so that no page looks attended when nobody is there.
pub fn ready_for_keys(win: Win) -> Outcome<()> {
    if is_beside_front(win) {
        return Err(fail("NO_FRONT", "Another window of the same app came to the front. Part of it can have arrived."));
    }
    if from_minimized(win) || lock(&TOLD).contains(&win) || lock(&STAGED).get(&win).is_some_and(|staged| staged.again) {
        attend(win);
    }
    Ok(())
}
/// The same for any Chromium window out of sight. Without it, a page whose control is given the focus takes the front for a moment and
/// can then drop the key.
pub fn attend(win: Win) {
    let mut all = lock(&STAGED);
    let Some(staged) = all.get_mut(&win) else { return };
    if !win.class().starts_with(CHROMIUM_CLASS) || std::mem::replace(&mut staged.attended, true) {
        return;
    }
    // The end of this step sets a new time
    lock(&LINGERS).remove(&win);
    lock(&TOLD).insert(win);
    drop(all);
    trace("told that it is active");
    tell_active(win, true);
}

/// Why the invisible step is not for this window, when it is not
fn unfit(win: Win) -> Option<Failure> {
    let no = |why: &str| Some(fail("NO_WAY", format!("{why} Nothing was done.")));
    if sys::screen_locked() {
        return Some(fail("SCREEN_LOCKED", "Nothing was done."));
    }
    if win.is_chrome() {
        return no("Chrome's own windows are not worked this way.");
    }
    if win.hung() {
        return Some(fail("APP_NOT_RESPONDING", "Nothing was done."));
    }
    // One that is transparent by itself would lose its look
    if win.ex_style().contains(WS_EX_LAYERED) && !lock(&STAGED).contains_key(&win) {
        return no("The window manages its own transparency.");
    }
    None
}

/// Runs a step while the window is on top and out of sight, and puts it back however the step ends. The window in front is worked as
/// it is.
pub fn unseen<T>(win: Win, work: impl FnOnce() -> Outcome<T>) -> Outcome<T> {
    if shown_in_front(win) && !lock(&STAGED).contains_key(&win) {
        return work();
    }
    if let Some(why) = unfit(win) {
        return Err(why);
    }
    at_most(1, "Nothing was done.")?;
    let held = {
        let mut all = lock(&STAGED);
        if !all.contains_key(&win) {
            let _turn = WindowTurn::take(win);
            // An earlier helper can have ended with it out of sight. How it was before that is what it goes back to.
            put_back_from(&record(win));
            let was = Was { look: Some(win.ex_style().0), ..Was::of(win) };
            was.write()?;
            all.insert(win, Staged { was, steps: 0, attended: false, again: false, chosen: false, until: 0 });
        }
        let staged = all.get_mut(&win).unwrap();
        staged.steps += 1;
        staged.until = now_ms() + LIMIT_MS;
        let (was, first) = (staged.was.clone(), staged.steps == 1);
        let held = Held(win, mind_front(win));
        watch();
        let hidden = if first { hide(&was) } else { Ok(()) };
        drop(all);
        if let Err(error) = hidden {
            drop(held); // it goes back as it was
            // WPF takes the look off its windows again. It needs no showing either: its controls answer while it is minimized.
            return if win.class().starts_with(CHROMIUM_CLASS) { Err(error) } else { work() };
        }
        held
    };
    wait_until_drawn(win)?;
    if let Some(staged) = lock(&STAGED).get_mut(&win) {
        staged.until = now_ms() + LIMIT_MS;
    }
    if cfg!(debug_assertions) {
        pause(var("ECU_HOLD_STEP_MS").and_then(|ms| ms.parse().ok()).unwrap_or(0)); // for a test that ends everything in the middle of a step
    }
    let result = work();
    drop(held);
    result
}

/// Whether an app shows its content to nobody as the window stands, so that reading it or acting in it needs the invisible step: it
/// is minimized, or Chromium counts its page as covered
///
/// For messages the page has to count as showing now, and a covered one is counted that way for a moment longer than it is.
pub fn needs_unseen(win: Win, for_messages: bool) -> bool {
    if shown_in_front(win) {
        return false;
    }
    if for_messages && win.class().starts_with(CHROMIUM_CLASS) {
        return true;
    }
    let undrawn = || {
        let pages: Vec<Win> = win.children().into_iter().filter(|c| c.class() == PAGE_CLASS).collect();
        !pages.iter().any(|p| p.visible())
    };
    win.minimized() || (win.class().starts_with(CHROMIUM_CLASS) && undrawn())
}

/// Whether a window is out of sight for a step now
pub fn out_of_sight(win: Win) -> bool {
    lock(&STAGED).contains_key(&win)
}
/// Whether a window is out of sight for a step now and is minimized otherwise
pub fn from_minimized(win: Win) -> bool {
    lock(&STAGED).get(&win).is_some_and(|staged| staged.was.minimized.is_some())
}

/// Whether a Chromium window draws a page now
pub fn draws_page(win: Win) -> bool {
    win.class().starts_with(CHROMIUM_CLASS) && win.children().into_iter().any(|part| part.class() == PAGE_CLASS && part.visible())
}

/// Chromium works out which of its windows are covered only when Windows tells of certain changes, and a new place in the order is not
/// among them. So it is told that the window's state changed, which has it look again and changes nothing. While somebody drags
/// another window it passes that over, but not the word that a drag has ended.
fn nudge(win: Win, again: bool) {
    let event = if again { EVENT_SYSTEM_CAPTUREEND } else { EVENT_OBJECT_STATECHANGE };
    unsafe { NotifyWinEvent(event, win.h(), OBJID_WINDOW.0, CHILDID_SELF as i32) };
}

/// Waits until a Chromium window that has come to the front draws its page. Until it notices that it shows, the page draws no frame, and it
/// works off what the pointer does only with a frame: a drag would begin when the button is up again.
pub fn is_drawn_in_front(win: Win, limit: i64) -> bool {
    let end = now_ms() + limit;
    let mut round = 0;
    while !draws_page(win) {
        if now_ms() > end {
            return false;
        }
        if round % 10 == 0 {
            nudge(win, round / 10 % 2 == 1);
        }
        round += 1;
        pause(15);
    }
    if round > 0 {
        trace(&format!("{} draws its page after {} ms in front", win.0, now_ms() - (end - limit)));
    }
    true
}
/// How long a page may take to be drawn before its window is shown anew
const SHOW_AGAIN_MS: i64 = 1000;
/// Now and then Chromium goes on taking a window for minimized after it was shown, and no word of a change wakes it. Being minimized and
/// shown once more does. All of that is out of sight, like the step itself.
fn show_again(win: Win) {
    let all = lock(&STAGED);
    if all.get(&win).is_some_and(|staged| staged.was.minimized.is_some() && !staged.chosen) {
        trace("shown once more, since its page is not drawn");
        let _ = unsafe { ShowWindow(win.h(), SW_SHOWMINNOACTIVE) };
        let _ = unsafe { ShowWindow(win.h(), SW_SHOWNOACTIVATE) };
        order(win, HWND_TOPMOST);
    }
}

/// Chromium takes nothing until it has noticed that its window shows and draws the page, which takes a moment, and longer on a busy
/// computer
fn wait_until_drawn(win: Win) -> Outcome<()> {
    if !win.class().starts_with(CHROMIUM_CLASS) {
        pause(30);
        return Ok(());
    }
    let end = now_ms() + 3500.min(time_left() / 2);
    let (mut round, mut next) = (0, now_ms() + SHOW_AGAIN_MS);
    while !win.children().into_iter().any(|c| c.class() == PAGE_CLASS && c.visible()) {
        if now_ms() > end {
            let over: Vec<String> = Win::all().into_iter().take_while(|w| *w != win).filter(|w| w.visible() && !w.cloaked()).map(|w| format!("{} {:?} alpha {:?}", w.class(), w.rect(), w.alpha())).collect();
            trace(&format!("not drawn: on top {}, alpha {:?}, minimized {}, out of sight {}, under {over:?}", win.on_top(), win.alpha(), win.minimized(), lock(&STAGED).len()));
            return Err(fail("NOT_VISIBLE", "The app did not draw its window in time. Nothing was done."));
        }
        if now_ms() > next {
            next = now_ms() + SHOW_AGAIN_MS;
            show_again(win);
        }
        if round % 10 == 0 {
            nudge(win, round / 10 % 2 == 1);
        }
        round += 1;
        pause(15);
    }
    pause(50);
    Ok(())
}

/// Puts back a window whose step takes too long, and tries again with one that did not go back at first
fn watch() {
    static WATCHING: LazyLock<()> = LazyLock::new(|| {
        std::thread::spawn(|| {
            loop {
                pause(200);
                let mut all = lock(&STAGED);
                let due: Vec<(Win, bool)> = all.iter().filter(|(_, s)| now_ms() > s.until || s.until == i64::MAX).map(|(w, s)| (*w, s.until == i64::MAX)).collect();
                for (win, again) in due {
                    if !again {
                        log_to("helper.log", &format!("a step took too long, so its window goes back ({})", win.0));
                    }
                    put_back(&mut all, win, if again { "tried again" } else { "its step took too long" });
                }
                let mut lately = lock(&LATELY);
                lately.retain(|win, (until, _)| now_ms() < *until && win.exists());
                for (win, (_, was)) in lately.iter().filter(|(win, _)| !all.contains_key(win)) {
                    if win.exists() {
                        lower_dialogs(was);
                    }
                }
                drop(lately);
                end_lingering(false, &all);
            }
        });
    });
    LazyLock::force(&WATCHING);
}

/// Puts back every window this helper changed, before it ends
pub fn put_back_own() {
    let mut all = lock(&STAGED);
    let every: Vec<Win> = all.keys().copied().collect();
    for win in every {
        put_back(&mut all, win, "the helper ends");
    }
    end_lingering(true, &all);
}

/// Held while a window is put on record for a step, and while one that a gone helper left is put back, so that neither does the other's work
/// over again. Windows lets go of it when its process ends.
struct WindowTurn(HANDLE);
impl WindowTurn {
    fn take(win: Win) -> Option<WindowTurn> {
        let name = sys::wide(&format!(r"Local\{NAME}-window-{}", win.0));
        let mutex = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }.ok()?;
        let got = unsafe { WaitForSingleObject(mutex, 3000) };
        if got == WAIT_OBJECT_0 || got == WAIT_ABANDONED {
            return Some(WindowTurn(mutex));
        }
        let _ = unsafe { CloseHandle(mutex) };
        None
    }
}
impl Drop for WindowTurn {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

/// Puts back windows whose helper is gone. Returns whether any is still not as it was, and has to be tried again.
pub fn put_back_left() -> bool {
    let mut again = false;
    for entry in std::fs::read_dir(&*STATE).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(win) = name.strip_prefix("window-").and_then(|name| name.strip_suffix(".json")?.parse().ok()).map(Win) else { continue };
        let _turn = WindowTurn::take(win);
        again |= put_back_from(&entry.path());
    }
    again
}
/// The same for one record. It is read only now, since its window can have been put back and taken for another step meanwhile.
fn put_back_from(file: &std::path::Path) -> bool {
    let Some(from) = read_json(file) else { return false };
    let helper = from["helper"].as_u64().unwrap_or(0) as u32;
    // Its helper is at work on it, and that can be this one. Windows gives a process the number of one that is gone, which had its record
    // from before this process began.
    let mine = helper == std::process::id() && from["at"].as_i64().unwrap_or(0) >= *BEGAN;
    if mine || helper != std::process::id() && sys::is_ours(helper) {
        return false;
    }
    let Some(was) = Was::read(&from).filter(Was::same_window) else {
        let _ = std::fs::remove_file(file);
        return false;
    };
    // One that was put on record and not changed yet is as it was. Any one thing that differs says that it was changed, since a
    // helper can end at any point of the way back.
    // Whose choice the front is was not on record, so any input since counts as somebody's
    let chosen = was.front != was.win && i64::from(front::still_for()) < now_ms() - was.at;
    let changed = !as_it_was(&was, chosen);
    if changed {
        trace(&format!("puts {} back, left by helper {helper}, which is gone", was.win.0));
    }
    if changed && !restore(&was, chosen) {
        return true;
    }
    let _ = std::fs::remove_file(file);
    if changed {
        log_to("helper.log", &format!("put back a window an earlier helper left changed ({})", was.win.0));
    }
    false
}
/// When this process began, near enough
static BEGAN: LazyLock<i64> = LazyLock::new(now_ms);
/// Has to run before the first window is put on record
pub fn begin() {
    LazyLock::force(&BEGAN);
}
