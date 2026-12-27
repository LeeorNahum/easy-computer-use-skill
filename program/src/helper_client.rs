//! Runs the desktop helpers as child processes: one for each app agents work in, started when it is first needed and ended when it
//! has had nothing to do for a while, and one for the front window and real input. Each works on many requests at once, so an app
//! that hangs costs its own helper only.
use crate::{common::*, ipc::*, server::ToolError, sys};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    process::Stdio,
    rc::{Rc, Weak},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::{Notify, mpsc, oneshot, watch},
    task::spawn_local,
    time::timeout,
};

/// The helper's own deadline ends this long before the call's, so it has time to put focus back and answer
const GRACE_MS: i64 = 2500;
/// A desktop step is not started with less time than this left
const MIN_START_MS: i64 = 500;

/// Whose helper it is
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum For {
    /// The app with this process id, which began at this time
    App(u32, u64),
    /// The front window, the mouse and the keyboard
    Front,
    /// Starting apps, and the clipboard
    Shell,
    /// An app that runs with administrator rights, with the same process id and beginning. This helper has those rights too, works
    /// in that app only, also with the real mouse and keyboard, and ends soon after.
    Admin(u32, u64),
}
impl For {
    fn app(self) -> Option<(u32, u64)> {
        match self {
            For::App(pid, began) | For::Admin(pid, began) => Some((pid, began)),
            For::Front | For::Shell => None,
        }
    }
    fn word(self) -> String {
        match self {
            For::App(pid, _) => format!("app {pid}"),
            For::Front => "front".into(),
            For::Shell => "shell".into(),
            For::Admin(pid, _) => format!("admin {pid}"),
        }
    }
}

type OnEvent = Rc<dyn Fn(Value)>;

/// All the helpers there are now
#[derive(Default)]
pub struct Helpers {
    all: RefCell<HashMap<For, Rc<Helper>>>,
    stopped: Cell<bool>,
    /// How often one was started only to put a window back, by app
    put_back: RefCell<HashMap<(u32, u64), u32>>,
    wrote: Rc<Wrote>,
    /// One with administrator rights has ended
    pub ended: Rc<Notify>,
}
impl Helpers {
    /// Starts a helper with administrator rights for each app a gone one left a window of out of sight, since only such a one can put it
    /// back, which it does as it starts. Not again and again, since Windows can ask somebody for permission each time.
    pub fn put_back_above(&self) {
        for (pid, began) in crate::helper::left_above() {
            let mut tries = self.put_back.borrow_mut();
            let tried = tries.entry((pid, began)).or_default();
            if self.stopped.get() || *tried >= 3 {
                continue;
            }
            *tried += 1;
            crate::log!("a window of {pid}, which runs as administrator, was left out of sight and is put back");
            let helper = self.of(For::Admin(pid, began));
            spawn_local(async move {
                let _asked = Asked::one(&helper.asked);
                drop(helper.start().await);
            });
        }
    }
    /// Whether this system has desktop helpers at all
    pub fn supported() -> bool {
        match var("ECU_HELPER_LAUNCH") {
            Some(file) => file != "none",
            None => cfg!(windows),
        }
    }
    /// The helper for this work. Its process starts with its first request.
    pub fn of(&self, whose: For) -> Rc<Helper> {
        let helper = self.all.borrow_mut().entry(whose).or_insert_with(|| Helper::new(whose, self.stopped.get(), self.ended.clone(), self.wrote.clone())).clone();
        helper.used.set(now_ms());
        helper
    }
    pub fn state(&self) -> Value {
        self.all.borrow().values().map(|h| h.state()).collect()
    }
    /// Ends the helpers of apps that are gone, and those nothing has asked for a while
    pub async fn tidy(&self) {
        let idle = var_ms("ECU_HELPER_IDLE_MS", 120_000).as_millis() as i64;
        let idle_for = |h: &Helper| if matches!(h.whose, For::Admin(..)) { idle.min(20_000) } else { idle };
        let gone = |h: &Helper| matches!(h.whose, For::App(pid, began) if sys::began(pid) != began);
        let idle = |h: &Helper| h.asked.get() == 0 && now_ms() - h.used.get() > idle_for(h);
        let done: Vec<Rc<Helper>> = self.all.borrow().values().filter(|h| h.asked.get() == 0 && gone(h)).cloned().collect();
        self.all.borrow_mut().retain(|_, h| !done.iter().any(|d| Rc::ptr_eq(d, h)));
        for helper in done {
            helper.stop().await;
        }
        // A call can hold on to one while the front helper is at work for it. So only the process ends, and whoever asks again gets a new one.
        let resting: Vec<Rc<Helper>> = self.all.borrow().values().filter(|h| h.running() && idle(h)).cloned().collect();
        for helper in resting {
            // It can have got work while another one was ending
            if idle(&helper) {
                helper.rest().await;
            }
        }
        self.all.borrow_mut().retain(|_, h| h.running() || !idle(h) || Rc::strong_count(h) > 1);
    }
    pub async fn stop(&self) {
        self.stopped.set(true);
        let all: Vec<Rc<Helper>> = self.all.borrow_mut().drain().map(|(_, h)| h).collect();
        let ends: Vec<_> = all.into_iter().map(|h| spawn_local(async move { h.stop().await })).collect();
        for end in ends {
            let _ = end.await;
        }
    }
}

/// Counts one request for as long as it lives
struct Asked(Rc<Cell<u32>>);
impl Asked {
    fn one(all: &Rc<Cell<u32>>) -> Asked {
        all.set(all.get() + 1);
        Asked(all.clone())
    }
}
impl Drop for Asked {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

struct Waiting {
    /// The process it went to
    child: u64,
    on_event: Option<OnEvent>,
    done: oneshot::Sender<Value>,
}

/// One running helper process
struct Child {
    /// Which of this helper's processes it is, and its process id once it has said that
    nth: u64,
    pid: Cell<u32>,
    input: mpsc::UnboundedSender<Value>,
    /// None while it starts, then whether it became ready
    ready: watch::Receiver<Option<Result<(), String>>>,
    gone: watch::Receiver<bool>,
    /// It takes no new requests, and ends once those it has are answered
    retiring: Cell<bool>,
}

/// How a process tells those who wait for it
struct News {
    ready: watch::Sender<Option<Result<(), String>>>,
    gone: watch::Sender<bool>,
}
async fn write_lines(mut lines: mpsc::UnboundedReceiver<Value>, mut to: impl tokio::io::AsyncWrite + Unpin) {
    while let Some(message) = lines.recv().await {
        if to.write_all(format!("{message}\n").as_bytes()).await.is_err() || to.flush().await.is_err() {
            return;
        }
    }
}

/// What the helpers wrote into fields, each with the app. The helper of the app and the one for the front have to know it of each other, as
/// `helper/read.rs` says, and no other hears it. Only the latest are kept.
#[derive(Default)]
struct Wrote {
    all: RefCell<std::collections::VecDeque<((u32, u64), Value)>>,
    dropped: Cell<usize>,
}
impl Wrote {
    const MOST: usize = 500;
    fn add(&self, app: (u32, u64), news: &Value) {
        let mut all = self.all.borrow_mut();
        all.extend(news.as_array().into_iter().flatten().map(|one| (app, one.clone())));
        while all.len() > Self::MOST {
            all.pop_front();
            self.dropped.set(self.dropped.get() + 1);
        }
    }
    /// All that a helper may hear from a place on, and the place after them
    fn since(&self, place: usize, whose: For) -> (Vec<Value>, usize) {
        let all = self.all.borrow();
        (all.iter().skip(place.saturating_sub(self.dropped.get())).filter(|(app, _)| whose.app().map_or(whose == For::Front, |own| own == *app)).map(|(_, one)| one.clone()).collect(), self.dropped.get() + all.len())
    }
}

pub struct Helper {
    me: Weak<Helper>,
    whose: For,
    child: RefCell<Option<Rc<Child>>>,
    waiting: RefCell<HashMap<String, Waiting>>,
    next: Cell<u64>,
    used: Cell<i64>,
    /// How many requests there are, those that still wait for the process to start included. That can take a minute, when somebody has to
    /// allow it first.
    asked: Rc<Cell<u32>>,
    exits: RefCell<Vec<i64>>,
    last_error: RefCell<Option<String>>,
    stopped: Cell<bool>,
    ended: Rc<Notify>,
    wrote: Rc<Wrote>,
    /// Which process of this helper heard what was written, and up to where
    heard: Cell<(u64, usize)>,
}

impl Helper {
    fn new(whose: For, stopped: bool, ended: Rc<Notify>, wrote: Rc<Wrote>) -> Rc<Helper> {
        Rc::new_cyclic(|me| Helper {
            me: me.clone(),
            whose,
            child: RefCell::default(),
            waiting: RefCell::default(),
            next: Cell::new(1),
            used: Cell::new(now_ms()),
            asked: Rc::default(),
            exits: RefCell::default(),
            last_error: RefCell::default(),
            stopped: Cell::new(stopped),
            ended: ended.clone(),
            wrote: wrote.clone(),
            heard: Cell::default(),
        })
    }

    pub fn running(&self) -> bool {
        self.child.borrow().is_some()
    }
    pub fn pid(&self) -> Option<u32> {
        self.child.borrow().as_ref().map(|c| c.pid.get())
    }
    pub fn state(&self) -> Value {
        let recent = self.exits.borrow().iter().filter(|at| now_ms() - **at < 3_600_000).count();
        json!({ "for": self.whose.word(), "running": self.running(), "pid": self.pid(), "restartsLastHour": recent, "lastError": *self.last_error.borrow() })
    }

    /// The program to run: this one, or the one ECU_HELPER_LAUNCH names for tests, where "none" plays a system without one
    fn command(&self) -> Result<Command, String> {
        if let Some(file) = var("ECU_HELPER_LAUNCH") {
            let spec = read_json(std::path::Path::new(&file)).ok_or("ECU_HELPER_LAUNCH names no readable file")?;
            let mut command = Command::new(spec["command"].as_str().ok_or("ECU_HELPER_LAUNCH names no command")?);
            command.args(spec["args"].as_array().into_iter().flatten().filter_map(Value::as_str));
            return Ok(command);
        }
        if !Helpers::supported() {
            return Err("this system has no desktop helper".into());
        }
        let mut command = Command::new(server_program());
        command.args(["helper", "--parent", &std::process::id().to_string(), "--for", &self.whose.word()]);
        Ok(command)
    }

    /// Waits until the helper is ready, starting it when it is not running
    async fn start(&self) -> Result<Rc<Child>, String> {
        if self.stopped.get() {
            return Err("the server is stopping".into());
        }
        let running = self.child.borrow().clone();
        let child = match running {
            Some(child) => child,
            None => self.launch().inspect_err(|error| *self.last_error.borrow_mut() = Some(error.clone()))?,
        };
        let mut ready = child.ready.clone();
        // Somebody can have to allow the one with administrator rights first
        let limit = if matches!(self.whose, For::Admin(..)) { 60_000 } else { 15_000 };
        let outcome = timeout(ms(limit), ready.wait_for(Option::is_some)).await;
        match outcome {
            Ok(Ok(state)) => state.clone().unwrap().map(|()| child.clone()),
            Ok(Err(_)) => Err(self.last_error.borrow().clone().unwrap_or_else(|| "the helper exited".into())),
            Err(_) => Err(format!("the helper did not say ready within {} s", limit / 1000)),
        }
    }

    fn launch(&self) -> Result<Rc<Child>, String> {
        ensure_state();
        #[cfg(windows)]
        if let For::Admin(pid, _) = self.whose {
            return self.launch_elevated(pid);
        }
        let mut command = self.command()?;
        command.current_dir(&*STATE).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        sys::hide_window(command.as_std_mut());
        let mut process = command.spawn().map_err(|error| format!("the helper could not start ({error})"))?;
        let mut stderr = BufReader::new(process.stderr.take().unwrap()).lines();
        let (stdin, stdout) = (process.stdin.take().unwrap(), process.stdout.take().unwrap());
        let (child, news, lines) = self.child_of(process.id().unwrap_or(0));
        spawn_local(write_lines(lines, stdin));
        spawn_local(async move {
            while let Ok(Some(line)) = stderr.next_line().await {
                log_to("helper.log", &line);
            }
        });
        let (me, mine) = (self.me.upgrade().unwrap(), child.clone());
        spawn_local(async move {
            me.listen(&mine, stdout, &news).await;
            let code = process.wait().await.ok().and_then(|s| s.code());
            me.over(&mine, &news, format!("the helper exited with code {}", code.unwrap_or(-1)));
        });
        Ok(child)
    }

    /// A process of this helper, before it is known to be ready, the ways it tells of itself, and what is to be written to it
    fn child_of(&self, pid: u32) -> (Rc<Child>, News, mpsc::UnboundedReceiver<Value>) {
        let (input, lines) = mpsc::unbounded_channel::<Value>();
        let (set_ready, ready) = watch::channel(None);
        let (set_gone, gone) = watch::channel(false);
        let nth = self.next.replace(self.next.get() + 1);
        let child = Rc::new(Child { nth, pid: Cell::new(pid), input, ready, gone, retiring: Cell::new(false) });
        *self.child.borrow_mut() = Some(child.clone());
        (child, News { ready: set_ready, gone: set_gone }, lines)
    }

    /// Starts one with administrator rights. Windows lets nobody hand such a process its input and output, so it takes them from two
    /// pipes of its own, whose names only its command line holds, and each side makes sure that the other is this program.
    #[cfg(windows)]
    fn launch_elevated(&self, pid: u32) -> Result<Rc<Child>, String> {
        let name = format!(r"\\.\pipe\{NAME}-admin-{}", random_hex(16));
        let pipe = |end: &str| private_pipe(&format!("{name}-{end}")).map_err(|error| format!("the helper's pipe could not be made ({error})"));
        let (to, from) = (pipe("in")?, pipe("out")?);
        // Windows starts it without this process's variables, so a folder of its own, as tests have, goes with the command
        let folder = var("ECU_STATE_DIR").map(|folder| format!(" --state \"{folder}\"")).unwrap_or_default();
        let started = sys::start_elevated(&server_program(), &format!("helper --for admin --only {pid} --pipe {name} --parent {}{folder}", std::process::id()));
        let (child, news, lines) = self.child_of(0);
        let (me, mine) = (self.me.upgrade().unwrap(), child.clone());
        spawn_local(async move {
            let connected = async {
                match started.await {
                    Ok(Ok(())) => {}
                    Ok(Err(why)) => return Err(format!("Windows did not give the helper administrator rights ({})", why.trim_end_matches('.'))),
                    Err(_) => return Err("the helper could not be started".into()),
                }
                let both = async { to.connect().await.is_ok() && from.connect().await.is_ok() };
                if timeout(ms(15_000), both).await != Ok(true) {
                    return Err("the helper did not connect".into());
                }
                let (Some(one), Some(other)) = (pipe_client(&to), pipe_client(&from)) else { return Err("the helper's pipe broke".into()) };
                if one != other || !sys::program_of(one).is_some_and(|p| same_path(&p, &server_program())) {
                    return Err("another program answered on the helper's pipe".into());
                }
                mine.pid.set(one);
                Ok(())
            };
            if let Err(why) = connected.await {
                return me.over(&mine, &news, why);
            }
            let writer = spawn_local(write_lines(lines, to));
            me.listen(&mine, from, &news).await;
            writer.abort();
            me.over(&mine, &news, "the helper ended".into());
        });
        Ok(child)
    }

    /// Hears a process out until its output ends
    async fn listen(&self, mine: &Rc<Child>, output: impl tokio::io::AsyncRead + Unpin, news: &News) {
        let mut output = BufReader::with_capacity(64 * 1024, output);
        let mut line = Vec::new();
        loop {
            line.clear();
            match output.read_until(b'\n', &mut line).await {
                Ok(n) if n > 0 => {}
                _ => return,
            }
            let Ok(message) = serde_json::from_slice::<Value>(&line) else { continue };
            match message["type"].as_str().unwrap_or("") {
                "ready" => {
                    crate::log!("helper ready {} for {}", mine.pid.get(), self.whose.word());
                    *self.last_error.borrow_mut() = None;
                    let _ = news.ready.send(Some(Ok(())));
                }
                "event" => {
                    let on_event = self.waiting.borrow().get(message["id"].as_str().unwrap_or("")).and_then(|w| w.on_event.clone());
                    if let Some(on_event) = on_event {
                        on_event(message);
                    }
                }
                "retiring" => {
                    crate::log!("helper {} for {} is worn out", mine.pid.get(), self.whose.word());
                    mine.retiring.set(true);
                    self.forget(mine);
                    self.let_go(mine);
                }
                "response" => {
                    let call = self.waiting.borrow_mut().remove(message["id"].as_str().unwrap_or(""));
                    if let Some(call) = call {
                        let _ = call.done.send(message);
                    }
                    self.let_go(mine);
                }
                _ => {}
            }
        }
    }
    /// The process has ended, or never came
    fn over(&self, child: &Rc<Child>, news: &News, why: String) {
        self.on_exit(child, &why);
        let _ = news.ready.send(Some(Err(why)));
        let _ = news.gone.send(true);
    }

    /// The next request starts a new process
    fn forget(&self, child: &Rc<Child>) {
        if self.child.borrow().as_ref().is_some_and(|c| Rc::ptr_eq(c, child)) {
            *self.child.borrow_mut() = None;
        }
    }
    /// Ends a worn out process once it has nothing left to answer
    fn let_go(&self, child: &Rc<Child>) {
        if child.retiring.get() && !self.waiting.borrow().values().any(|w| w.child == child.nth) {
            let _ = child.input.send(json!({ "type": "exit" }));
        }
    }

    fn on_exit(&self, child: &Rc<Child>, why: &str) {
        crate::log!("helper {} for {}: {why}", child.pid.get(), self.whose.word());
        self.forget(child);
        // What it had changed on the desktop is on record, and goes back now rather than when the next helper starts
        crate::helper::put_back();
        if matches!(self.whose, For::Admin(..)) {
            self.ended.notify_one();
        }
        let lost: Vec<Waiting> = {
            let mut waiting = self.waiting.borrow_mut();
            let ids: Vec<String> = waiting.iter().filter(|(_, w)| w.child == child.nth).map(|(id, _)| id.clone()).collect();
            ids.iter().filter_map(|id| waiting.remove(id)).collect()
        };
        for call in lost {
            let _ = call.done.send(json!({ "ok": false, "error": { "code": "HELPER_UNAVAILABLE", "message": "The desktop helper exited during the request, so whether it acted is unknown.", "data": { "outcomeUnknown": true } } }));
        }
        if !self.stopped.get() && !child.retiring.get() {
            *self.last_error.borrow_mut() = Some(why.to_string());
            let mut exits = self.exits.borrow_mut();
            exits.retain(|at| now_ms() - at < 3_600_000);
            exits.push(now_ms());
        }
    }

    /// Ends a helper that overran and waits until it is gone, so nothing it was doing can still happen after its caller
    /// hears back
    async fn abandon(&self, child: &Child) {
        // One with administrator rights cannot be ended from here. It goes when it is told to, or when its pipe closes.
        let _ = child.input.send(json!({ "type": "exit" }));
        sys::end_process(child.pid.get());
        let mut gone = child.gone.clone();
        if timeout(ms(2000), gone.wait_for(|g| *g)).await.is_err() {
            crate::log!("the helper {} did not exit after it was ended", child.pid.get());
        }
    }

    /// Requests run side by side. The call's deadline bounds what the helper is given, and limit_ms bounds the request itself. A
    /// request whose call has too little time left is not sent at all.
    pub async fn request(&self, op: &str, params: Value, limit_ms: i64) -> Result<Value, ToolError> {
        match self.request_with(op, params.clone(), limit_ms, None).await {
            // The helper could not reach the app any more and is replaced, and nothing was done yet
            Err(error) if error.data["anew"] == true => self.request_with(op, params, limit_ms, None).await,
            answer => answer,
        }
    }
    /// The same, hearing each word the helper has about this request before its answer
    pub async fn request_with(&self, op: &str, mut params: Value, limit_ms: i64, on_event: Option<OnEvent>) -> Result<Value, ToolError> {
        self.used.set(now_ms());
        let _asked = Asked::one(&self.asked);
        let start_by = || (ms_left().saturating_sub(GRACE_MS + MIN_START_MS)).max(0);
        let not_ready = || ToolError::new("EXPIRED", "The desktop helper was not ready in time, so this step was not started.");
        let child = timeout(ms(start_by()), self.start()).await.map_err(|_| not_ready())?.map_err(|error| ToolError::new("HELPER_UNAVAILABLE", format!("{error}, so this step was not started.")))?;
        // What the helper gets is worked out now, after the wait for its start
        let budget = limit_ms.min(ms_left().saturating_sub(GRACE_MS));
        if budget < MIN_START_MS.min(limit_ms) {
            return Err(not_ready());
        }
        let id = format!("h{}", self.next.replace(self.next.get() + 1));
        let (done, answer) = oneshot::channel();
        self.waiting.borrow_mut().insert(id.clone(), Waiting { child: child.nth, on_event, done });
        params["timeoutMs"] = json!(budget);
        // The app the request is for. Its window can be closed by the time of the answer.
        let into = params["hwnd"].as_i64().map(|hwnd| crate::win::Win(hwnd as isize).app_pid()).filter(|pid| *pid != 0).map(|pid| (pid, sys::began(pid)));
        let (heard, place) = self.heard.get();
        let (wrote, place) = self.wrote.since(if heard == child.nth { place } else { 0 }, self.whose);
        if !wrote.is_empty() {
            params["wrote"] = json!(wrote);
        }
        self.heard.set((child.nth, place));
        if child.input.send(json!({ "type": "request", "id": id, "op": op, "params": params })).is_err() {
            self.waiting.borrow_mut().remove(&id);
            return Err(ToolError::new("HELPER_UNAVAILABLE", "The desktop helper had just ended, so this step was not started."));
        }
        let answer = match timeout(ms(budget + GRACE_MS - 500), answer).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(_)) => return Err(ToolError::new("HELPER_UNAVAILABLE", "The desktop helper went away, so whether it acted is unknown.").with(json!({ "outcomeUnknown": true }))),
            Err(_) => {
                self.waiting.borrow_mut().remove(&id);
                // It answers every request by its deadline, so one that does not has come to a halt, and could still act. It is ended first.
                self.abandon(&child).await;
                return Err(ToolError::new("TIMEOUT", format!("The desktop helper did not finish {op} within {} s and was stopped, so whether it acted is unknown.", budget / 1000)).with(json!({ "outcomeUnknown": true })));
            }
        };
        self.used.set(now_ms());
        if let Some(app) = self.whose.app().or(into) && answer["wrote"].is_array() {
            self.wrote.add(app, &answer["wrote"]);
        }
        // How each step went and by which way, for whoever looks into it later. A read is told only when it was slow, since waits read often.
        let took = answer["ms"].as_i64().unwrap_or(0);
        if op != "ui.read" || took > 1000 {
            let end = answer["error"]["code"].as_str().or(answer["result"]["way"].as_str()).unwrap_or("ok");
            crate::log!("  {op} {end} {took} ms");
        }
        if answer["ok"] == true {
            return Ok(answer["result"].clone());
        }
        let error = &answer["error"];
        Err(ToolError::new(error["code"].as_str().unwrap_or("HELPER_UNAVAILABLE"), error["message"].as_str().unwrap_or("")).with(error["data"].clone()))
    }

    /// Closes the helper's input, on which it puts back what it changed on the desktop and exits, and ends it when it
    /// does not. It takes no more requests.
    pub async fn stop(&self) {
        self.stopped.set(true);
        self.end(1000).await;
    }
    /// The same for a helper that nobody has asked for a while. The next request starts a new process.
    async fn rest(&self) {
        if let Some(child) = &*self.child.borrow() {
            child.retiring.set(true);
        }
        self.end(5000).await;
    }
    async fn end(&self, limit: i64) {
        let child = self.child.borrow_mut().take();
        if let Some(child) = child {
            let _ = child.input.send(json!({ "type": "exit" }));
            let mut gone = child.gone.clone();
            if timeout(ms(limit), gone.wait_for(|g| *g)).await.is_err() {
                self.abandon(&child).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_written_is_heard_in_its_app_and_at_the_front_only() {
        let wrote = Wrote::default();
        let (one, other) = ((10, 1), (20, 2));
        wrote.add(one, &json!([["a", "", "x"], ["b", "", "y"]]));
        wrote.add(other, &json!([["c", "", "z"]]));
        let heard = |place, whose| wrote.since(place, whose).0.iter().map(|entry| entry[0].as_str().unwrap().to_string()).collect::<String>();
        assert_eq!(heard(0, For::App(10, 1)), "ab");
        assert_eq!(heard(1, For::App(10, 1)), "b", "each thing once");
        assert_eq!(heard(0, For::App(10, 9)), "", "another program with the same number later on");
        assert_eq!(heard(0, For::Front), "abc");
        assert_eq!(heard(0, For::Shell), "");
        assert_eq!(heard(0, For::Admin(30, 3)), "");
        for _ in 0..Wrote::MOST {
            wrote.add(other, &json!([["d", "", ""]]));
        }
        assert_eq!(heard(0, For::App(10, 1)), "", "the oldest go first");
        assert_eq!(wrote.since(0, For::Front).1, Wrote::MOST + 3);
        assert_eq!(heard(Wrote::MOST + 2, For::App(20, 2)), "d", "a place stays right after some were dropped");
    }
}
