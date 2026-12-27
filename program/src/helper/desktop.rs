//! The helper's frame: requests, each on a thread and with a deadline of its own, and the ways to call into another program
//! without being held by it.
use super::{clipboard, dialog, front, manage, open, picture, stage};
use crate::common::*;
#[allow(unused_imports)] // the parts that work in windows take them from here
pub use crate::win::{Win, lock};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    io::{BufRead, Write},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering::SeqCst},
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::{Duration, Instant},
};
use windows::Win32::{System::Com::*, UI::WindowsAndMessaging::DisableProcessWindowsGhosting};

/// A request that did not work: a code, what happened, and data for the server
#[derive(Debug, Clone)]
pub struct Failure {
    pub code: String,
    pub message: String,
    pub data: Value,
}
pub type Outcome<T = Value> = Result<T, Failure>;
pub fn fail(code: &str, message: impl Into<String>) -> Failure {
    Failure { code: code.into(), message: message.into(), data: Value::Null }
}
impl Failure {
    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Failure {
        if !self.data.is_object() {
            self.data = json!({});
        }
        self.data[key] = value.into();
        self
    }
}
impl From<windows::core::Error> for Failure {
    fn from(error: windows::core::Error) -> Self {
        super::uia::refused(&error).with("hresult", error.code().0)
    }
}

pub fn pause(ms: i64) {
    std::thread::sleep(Duration::from_millis(ms.max(0) as u64));
}

// ---------- one request ----------

/// What a request's threads share: its deadline, and whether it has begun to change something
struct Request {
    id: Value,
    due: i64,
    acted: AtomicBool,
    /// What it wrote into fields, for the other helpers
    wrote: Mutex<Vec<Value>>,
}
thread_local!(static MINE: RefCell<Option<Arc<Request>>> = const { RefCell::new(None) });
thread_local! {
    /// The steps with a limit of their own that this thread works in. Each says once nobody waits for it any more.
    static GIVEN_UP: RefCell<Vec<Arc<AtomicBool>>> = const { RefCell::new(Vec::new()) };
}

/// Has the server tell the helpers that work in the same app what was written into a field
pub fn tell_what_was_written(what: Value) {
    if let Some(request) = mine() {
        lock(&request.wrote).push(what);
    }
}
fn mine() -> Option<Arc<Request>> {
    MINE.with_borrow(Clone::clone)
}

/// What is left of the time of the request this thread works for. None is left in a step that ran over its own limit: the agent has heard
/// of that already, so nothing may begin there any more.
pub fn time_left() -> i64 {
    if GIVEN_UP.with_borrow(|steps| steps.iter().any(|over| over.load(SeqCst))) {
        return 0;
    }
    mine().map_or(i64::MAX, |r| (r.due - now_ms()).max(0))
}
/// A wait or a bounded call gets at most what the request has left. With nothing left it does not start, and not_done says
/// what that leaves undone.
pub fn at_most(cap: i64, not_done: &str) -> Outcome<i64> {
    match time_left() {
        0 => Err(fail("EXPIRED", not_done)),
        left => Ok(cap.min(left)),
    }
}
/// Right before the first thing a request changes. Whatever ends the request from here on, its outcome is unknown rather than
/// not started.
pub fn acting(not_done: &str) -> Outcome<()> {
    let Some(request) = mine() else { return Ok(()) };
    // Said before the look at the time, so whoever stops waiting in this very moment either hears of it or has stopped it
    let before = request.acted.swap(true, SeqCst);
    at_most(1, not_done).map(drop).inspect_err(|_| {
        if !before {
            request.acted.store(false, SeqCst);
        }
    })
}
/// The request turned out to have changed nothing, so it can say so
pub fn not_acted() {
    if let Some(request) = mine() {
        request.acted.store(false, SeqCst);
    }
}
pub fn has_acted() -> bool {
    mine().is_some_and(|r| r.acted.load(SeqCst))
}
/// A word to the server about the request this thread works for, before its answer
pub fn tell(mut news: Value) {
    if let Some(request) = mine() {
        news["type"] = json!("event");
        news["id"] = request.id.clone();
        emit(&news);
    }
}

// ---------- calls into another program ----------

/// Starts work on a thread that belongs to the same request
fn side<T: Send + 'static>(work: impl FnOnce() -> Outcome<T> + Send + 'static) -> (Worker, Receiver<Outcome<T>>) {
    let (send, done) = channel();
    let request = mine();
    let given_up = Arc::new(AtomicBool::new(false));
    let mut steps = GIVEN_UP.with_borrow(Clone::clone);
    steps.push(given_up.clone());
    let thread = std::thread::spawn(move || {
        MINE.set(request);
        GIVEN_UP.set(steps);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| in_apartment(work)));
        let _ = send.send(result.unwrap_or_else(|_| Err(fail("INTERNAL", "A step stopped unexpectedly."))));
    });
    (Worker { thread, given_up }, done)
}
/// Work under way on a thread of its own
struct Worker {
    thread: std::thread::JoinHandle<()>,
    given_up: Arc<AtomicBool>,
}

/// Runs work with a time limit, so a call into a program that hangs can never hold the request. One that overruns is left on
/// its own thread.
pub fn bounded<T: Send + 'static>(what: &str, limit: i64, work: impl FnOnce() -> Outcome<T> + Send + 'static) -> Outcome<T> {
    let (worker, done) = side(work);
    match done.recv_timeout(Duration::from_millis(limit.clamp(1, 600_000) as u64)) {
        Ok(result) => result,
        Err(RecvTimeoutError::Disconnected) => Err(fail("INTERNAL", format!("{what} failed"))),
        Err(RecvTimeoutError::Timeout) => {
            left_behind(worker, false);
            Err(fail("TIMEOUT", format!("{what} did not answer within {limit} ms")))
        }
    }
}

/// How work ended that a dialog can hold
pub enum Ended<T, S> {
    Returned(T),
    /// Something else showed first that it has taken effect. The work goes on by itself until Windows lets go of it.
    Seen(S),
}
/// Runs an action that Windows may not return from until the dialog it opened is closed. It ends when the action returns, or as
/// soon as `look`, asked every few milliseconds, sees what it was for.
/// `by_automation` says that the work asks the app through UI Automation, which answers nobody until the dialog is closed.
pub fn until_seen<T: Send + 'static, S>(what: &str, limit: i64, by_automation: bool, work: impl FnOnce() -> Outcome<T> + Send + 'static, mut look: impl FnMut() -> Option<S>) -> Outcome<Ended<T, S>> {
    let (worker, done) = side(work);
    let end = Instant::now() + Duration::from_millis(limit.clamp(1, 600_000) as u64);
    loop {
        match done.recv_timeout(Duration::from_millis(15)) {
            Ok(result) => return result.map(Ended::Returned),
            Err(RecvTimeoutError::Disconnected) => return Err(fail("INTERNAL", format!("{what} failed"))),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if let Some(seen) = look() {
            if by_automation {
                held_on(worker);
            }
            return Ok(Ended::Seen(seen)); // the thread is held by the dialog, which is no fault of anyone's
        }
        if Instant::now() >= end {
            left_behind(worker, true);
            return Err(fail("TIMEOUT", format!("{what} did not answer within {limit} ms")));
        }
    }
}

/// Asks an app something that it answers only once a message it shows is closed, and lets go of the question when `held` says that it shows
/// one. None then. The thread that asked stays with the app, so this helper is replaced.
pub fn unless_held<T: Send + 'static>(limit: i64, ask: impl FnOnce() -> T + Send + 'static, mut held: impl FnMut() -> bool) -> Option<T> {
    let (worker, done) = side(|| Ok(ask()));
    let end = Instant::now() + Duration::from_millis(limit.clamp(1, 600_000) as u64);
    loop {
        match done.recv_timeout(Duration::from_millis(15)) {
            Ok(answer) => return answer.ok(),
            Err(RecvTimeoutError::Disconnected) => return None,
            Err(RecvTimeoutError::Timeout) if held() || Instant::now() >= end => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    left_behind(worker, true);
    None
}
/// The same for something that is done already when the app shows its message, as when choosing a row brings one: this helper is replaced if
/// the app still has the thread a moment later
fn held_on(worker: Worker) {
    let end = Instant::now() + Duration::from_millis(100);
    while !worker.thread.is_finished() {
        if Instant::now() >= end {
            return left_behind(worker, true);
        }
        pause(5);
    }
}

pub fn in_apartment<T>(work: impl FnOnce() -> T) -> T {
    let joined = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = work();
    if joined {
        unsafe { CoUninitialize() };
    }
    result
}

// ---------- when this helper is worn out ----------

/// How many threads wait for a program that does not answer
static STUCK: AtomicU32 = AtomicU32::new(0);
const MANY_STUCK: u32 = 4;

/// Asks to be replaced
pub fn retire() {
    static RETIRING: AtomicBool = AtomicBool::new(false);
    if !RETIRING.swap(true, SeqCst) {
        emit(&json!({ "type": "retiring" }));
    }
}
/// A thread nobody waits for any more. One that was changing something could still do it much later, and many that read take up
/// room, so then this helper asks to be replaced. The server sends it nothing new, starts another for what comes next, and ends
/// this one, and with it such a thread, once the requests it has are answered.
fn left_behind(worker: Worker, acting: bool) {
    worker.given_up.store(true, SeqCst);
    // One that has the lock of the desktop would keep it from everybody, Easy Browser Use too
    let acting = acting || has_acted() || front::has_turn();
    let stuck = STUCK.fetch_add(1, SeqCst) + 1;
    if acting || stuck >= MANY_STUCK {
        retire();
    }
    std::thread::spawn(move || {
        let _ = worker.thread.join();
        STUCK.fetch_sub(1, SeqCst);
    });
}

// ---------- requests ----------

/// Where a helper with administrator rights writes, in place of its output
static PIPE_OUT: OnceLock<Mutex<std::fs::File>> = OnceLock::new();
pub fn emit(message: &Value) {
    let line = format!("{message}\n");
    if let Some(pipe) = PIPE_OUT.get() {
        let _ = lock(pipe).write_all(line.as_bytes());
        return;
    }
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(line.as_bytes());
    let _ = out.flush();
}
/// The one app a helper with administrator rights works in
static ONLY: OnceLock<u32> = OnceLock::new();
/// The app this helper was given administrator rights for, when it is such a one
pub fn only() -> Option<u32> {
    ONLY.get().copied()
}
/// The pipes such a helper was given, when this program made them
fn pipes(name: &str, parent: Option<u32>) -> Option<(std::fs::File, std::fs::File)> {
    use std::os::windows::io::AsRawHandle;
    let open = |end: &str, read: bool| {
        let pipe = std::fs::OpenOptions::new().read(read).write(!read).open(format!("{name}-{end}")).ok()?;
        let mut server = 0;
        unsafe { windows::Win32::System::Pipes::GetNamedPipeServerProcessId(windows::Win32::Foundation::HANDLE(pipe.as_raw_handle()), &mut server) }.ok()?;
        (Some(server) == parent && crate::sys::program_of(server).is_some_and(|p| same_path(&p, &ME))).then_some(pipe)
    };
    Some((open("in", true)?, open("out", false)?))
}

/// Each part answers the requests that carry its name
fn dispatch(op: &str, p: &Value) -> Outcome {
    if let Some(only) = ONLY.get() {
        let win = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
        if win.app_pid() != *only {
            return Err(fail("NO_WAY", "That window is not of the app this helper was given administrator rights for. Nothing was done."));
        }
    }
    match op.split('.').next().unwrap_or("") {
        "ui" => super::ui::handle(op, p),
        "ping" => Ok(json!({ "version": *VERSION, "pid": std::process::id(), "now": now_ms() })),
        "front" => front::handle(op, p),
        "stage" => {
            stage::unmind_front(Win(p["hwnd"].as_i64().unwrap_or(0) as isize), p["stays"] == true);
            Ok(json!({}))
        }
        "picture" => picture::handle(op, p),
        "manage" => manage::handle(op, p),
        "open" => open::handle(op, p),
        "clipboard" => clipboard::handle(op, p),
        "dialog" => dialog::handle(op, p),
        #[cfg(debug_assertions)]
        "test" => trial(op, p),
        _ => Err(fail("INVALID_ARGUMENT", format!("Unknown op '{op}'"))),
    }
}

/// What the frame's own tests ask for: a step that takes its time or never ends, one a dialog holds, and one that breaks
#[cfg(debug_assertions)]
fn trial(op: &str, p: &Value) -> Outcome {
    let (ms, limit) = (p["ms"].as_i64().unwrap_or(0), p["limit"].as_i64().unwrap_or(600_000));
    if p["acts"] == true {
        acting("Nothing was done.")?;
    }
    match op {
        "test.wait" => {
            pause(ms);
            Ok(json!({ "waited": ms, "left": time_left() }))
        }
        "test.bounded" => bounded("The step", at_most(limit, "Nothing was done.")?, move || {
            pause(ms);
            Ok(json!({ "waited": ms }))
        }),
        // Finds what to act on only after its own limit, with time left in the request
        "test.late" => bounded("The step", at_most(limit, "Nothing was done.")?, move || {
            pause(ms);
            acting("Nothing was done.")?;
            tell(json!({ "event": "acted" }));
            Ok(json!({}))
        }),
        // How long the two ways to a process's parent take, in microseconds
        "test.parent" => {
            let time = |ask: fn(u32) -> Option<u32>| (0..p["times"].as_u64().unwrap_or(20)).map(|_| { let began = Instant::now(); let _ = ask(std::process::id()); began.elapsed().as_micros() as u64 }).collect::<Vec<_>>();
            Ok(json!({ "asked": time(crate::sys::parent_asked), "listed": time(crate::sys::parent_listed) }))
        }
        "test.held" => {
            let began = now_ms();
            let after = p["seen"].as_i64().unwrap_or(100);
            let ended = until_seen("The press", at_most(limit, "Nothing was done.")?, false, move || Ok(pause(ms)), || (now_ms() - began >= after).then_some("a dialog"))?;
            Ok(json!({ "seen": matches!(ended, Ended::Seen(_)) }))
        }
        // Holds a window out of sight, and can end in the middle of it
        "test.unseen" => {
            let win = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
            let began = now_ms();
            stage::unseen(win, || {
                let ready = now_ms() - began;
                tell(json!({ "event": "unseen", "ready": ready }));
                pause(ms);
                if p["exit"] == true {
                    std::process::exit(9);
                }
                Ok(json!({ "ready": ready }))
            })
        }
        // Everything about a window that a step could leave changed, and its place among those that show
        "test.window" => {
            let win = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
            let place = Win::all().into_iter().filter(|w| w.visible() && !w.cloaked() && w.alpha() != Some(0) && w.on_top() == win.on_top()).position(|w| w == win);
            // Those that show in the same band, by whether they lie over it
            let band: Vec<Win> = Win::all().into_iter().filter(|w| w.visible() && !w.cloaked() && !w.text().is_empty() && w.on_top() == win.on_top()).collect();
            let at = band.iter().position(|w| *w == win).unwrap_or(band.len());
            let handles = |some: &[Win]| some.iter().map(|w| w.0).collect::<Vec<_>>();
            Ok(json!({ "above": handles(&band[..at]), "below": handles(band.get(at + 1..).unwrap_or(&[])), "look": win.ex_style().0, "alpha": win.alpha(), "place": place, "rect": win.rect(), "enabled": win.enabled(), "minimized": win.minimized(), "maximized": win.maximized(), "front": Win::foreground() == win, "title": win.text(), "class": win.class(), "page": win.children().into_iter().find(|c| c.class() == "Chrome_RenderWidgetHostHWND").map(|c| c.rect()) }))
        }
        // The windows Easy Browser Use keeps for agents, which nothing here lists or touches
        "test.browser" => Ok(json!(Win::all().into_iter().filter(|w| w.class() == "Chrome_WidgetWin_1" && w.text().starts_with("Easy Browser Use ")).map(|w| w.is_easy_browser_use()).collect::<Vec<_>>())),
        "test.began" => Ok(json!(crate::sys::began(p["pid"].as_u64().unwrap_or(0) as u32))),
        "test.children" => {
            let win = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
            let of = |w: Win| unsafe { windows::Win32::UI::WindowsAndMessaging::GetParent(w.h()) }.map_or(Win(0), Win::from);
            Ok(json!(win.children().into_iter().map(|w| json!([w.0, w.class(), w.control_id(), w.text(), w.visible(), of(w).class()])).collect::<Vec<_>>()))
        }
        "test.find" => {
            let title = p["title"].as_str().unwrap_or("?");
            Ok(json!(Win::all().into_iter().filter(|w| w.visible() && w.text().starts_with(title)).map(|w| json!({ "hwnd": w.0, "pid": w.pid(), "title": w.text(), "class": w.class(), "rect": w.rect() })).collect::<Vec<_>>()))
        }
        // Puts a window over all others, or back among them, without activating it
        "test.over" => {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let win = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
            let to = if p["on"] == true { HWND_TOPMOST } else { HWND_NOTOPMOST };
            let _ = unsafe { SetWindowPos(win.h(), Some(to), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
            Ok(json!({}))
        }
        "test.place" => {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let side = |n: usize| p["rect"][n].as_i64().unwrap_or(0) as i32;
            unsafe { SetWindowPos(Win(p["hwnd"].as_i64().unwrap_or(0) as isize).h(), None, side(0), side(1), side(2), side(3), SWP_NOZORDER | SWP_NOACTIVATE) }?;
            Ok(json!({}))
        }
        "test.close" => {
            use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};
            unsafe { PostMessageW(Some(Win(p["hwnd"].as_i64().unwrap_or(0) as isize).h()), WM_CLOSE, WPARAM(0), LPARAM(0)) }?;
            Ok(json!({}))
        }
        "test.show" => {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let win = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
            let _ = unsafe { ShowWindowAsync(win.h(), SHOW_WINDOW_CMD(p["how"].as_i64().unwrap_or(4) as i32)) };
            Ok(json!({}))
        }
        // Posts one thing to exactly the window named, at a place on the screen, to learn which windows take what
        "test.post" => {
            use windows::Win32::{Foundation::*, Graphics::Gdi::ScreenToClient, UI::WindowsAndMessaging::*};
            let win = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
            let to = match p["to"].as_str() {
                Some(class) => win.children().into_iter().find(|c| c.class() == class).ok_or_else(|| fail("NO_WINDOW", class))?,
                None => win,
            };
            let mut at = POINT { x: p["at"][0].as_i64().unwrap_or(0) as i32, y: p["at"][1].as_i64().unwrap_or(0) as i32 };
            let screen = LPARAM(((at.y as isize) << 16) | (at.x as isize & 0xffff));
            let _ = unsafe { ScreenToClient(to.h(), &mut at) };
            let here = LPARAM(((at.y as isize) << 16) | (at.x as isize & 0xffff));
            let post = |message: u32, w: usize, l: LPARAM| unsafe { PostMessageW(Some(to.h()), message, WPARAM(w), l) };
            let n = p["n"].as_i64().unwrap_or(0);
            match p["do"].as_str().unwrap_or("") {
                "left" | "right" => {
                    let (down, up, button) = if p["do"] == "left" { (WM_LBUTTONDOWN, WM_LBUTTONUP, 1) } else { (WM_RBUTTONDOWN, WM_RBUTTONUP, 2) };
                    post(WM_MOUSEMOVE, 0, here)?;
                    pause(40);
                    post(down, button, here)?;
                    pause(30);
                    post(up, 0, here)?;
                }
                "wheel" => post(WM_MOUSEWHEEL, ((n as i32 as u32) << 16) as usize, screen)?,
                "chars" => {
                    for unit in p["text"].as_str().unwrap_or("").encode_utf16() {
                        post(WM_CHAR, unit as usize, LPARAM(1))?;
                    }
                }
                "key" => {
                    post(WM_KEYDOWN, n as usize, LPARAM(1))?;
                    pause(20);
                    post(WM_KEYUP, n as usize, LPARAM(0xC000_0001))?;
                }
                _ => return Err(fail("INVALID_ARGUMENT", "do")),
            }
            Ok(json!({}))
        }
        "test.fault" => panic!("asked to"),
        "test.exit" => std::process::exit(9),
        _ => Err(fail("INVALID_ARGUMENT", format!("Unknown op '{op}'"))),
    }
}

/// Works on one request and answers it once, by its deadline at the latest
fn handle(message: &Value) {
    let started = Instant::now();
    let limit = message["params"]["timeoutMs"].as_i64().unwrap_or(15_000).clamp(1, 600_000);
    let request = Arc::new(Request { id: message["id"].clone(), due: now_ms() + limit, acted: AtomicBool::new(false), wrote: Mutex::default() });
    MINE.set(Some(request.clone()));
    let (op, params) = (message["op"].as_str().unwrap_or("").to_string(), message["params"].clone());
    let (worker, done) = side(move || dispatch(&op, &params));
    let result = done.recv_timeout(Duration::from_millis(limit as u64 + 50)).unwrap_or_else(|_| { // a limit inside says more, so it goes first
        left_behind(worker, false);
        Err(fail("TIMEOUT", format!("It did not finish within {} s.", limit as f64 / 1000.0)))
    });
    let mut reply = match result {
        Ok(result) => json!({ "ok": true, "result": result }),
        Err(mut error) => {
            // An action that began and did not end as it should may have taken effect, whatever went wrong after that
            if request.acted.load(SeqCst) && error.data["outcomeUnknown"].is_null() {
                error = error.with("outcomeUnknown", true);
            }
            json!({ "ok": false, "error": { "code": error.code, "message": error.message, "data": error.data } })
        }
    };
    let wrote = std::mem::take(&mut *lock(&request.wrote));
    if !wrote.is_empty() {
        reply["wrote"] = json!(wrote);
    }
    reply["type"] = json!("response");
    reply["id"] = message["id"].clone();
    reply["ms"] = json!(started.elapsed().as_millis() as u64);
    emit(&reply);
}

/// Puts back what this helper changed on the desktop, then ends
fn leave(code: i32) -> ! {
    // A window whose program hangs stays on record, and the server puts it back. For one with administrator rights it has to start
    // another helper like this one first, so there is more time here.
    let (done, wait) = channel();
    std::thread::spawn(move || {
        stage::put_back_own();
        let _ = done.send(());
    });
    let _ = wait.recv_timeout(Duration::from_millis(if only().is_some() { 4000 } else { 800 }));
    std::process::exit(code);
}

pub fn run(args: &[String]) -> i32 {
    stage::begin();
    crate::win::see_real_pixels();
    // Keeps the process's shared COM apartment alive, so an element read on one thread can be used on another
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // Windows would put a window of its own over one of this program's that hangs, and the server could not tell whose has the front
    unsafe { DisableProcessWindowsGhosting() };
    let given = |name: &str| args.iter().position(|a| a == name).and_then(|at| args.get(at + 1));
    let parent: Option<u32> = given("--parent").and_then(|pid| pid.parse().ok());
    let mut input: Box<dyn std::io::Read> = Box::new(std::io::stdin());
    if let Some(name) = given("--pipe") {
        let Some((from, to)) = pipes(name, parent) else { return 3 };
        let _ = PIPE_OUT.set(Mutex::new(to));
        input = Box::new(from);
        let Some(only) = given("--only").and_then(|pid| pid.parse().ok()) else { return 3 };
        let _ = ONLY.set(only);
        crate::helper::put_back(); // what one like this left changed, nobody else can put back
    }
    if let Some(parent) = parent {
        std::thread::spawn(move || {
            crate::sys::wait_for_end(parent);
            leave(0);
        });
    }
    std::panic::set_hook(Box::new(|fault| log_to("helper.log", &format!("fault: {fault}"))));
    if args.iter().any(|a| a == "front" || a == "admin") {
        front::begin();
    }
    if args.iter().any(|a| a == "shell") {
        open::take_the_users_variables();
    }
    emit(&json!({ "type": "ready", "version": *VERSION, "pid": std::process::id() }));
    // A closed input ends the helper at once, even in the middle of a request: its owner is gone, and a new one starts its own
    for line in std::io::BufReader::new(input).split(b'\n') {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_slice::<Value>(&line) else { continue };
        match message["type"].as_str() {
            Some("exit") => break,
            Some("request") => {
                // In the order it comes, before a later request can overtake this one
                super::read::told(&message["params"]["wrote"]);
                drop(std::thread::spawn(move || handle(&message)));
            }
            _ => {}
        }
    }
    leave(0)
}
