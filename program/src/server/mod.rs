//! The one server per user. Adapters (one per agent session) reach it over a pipe. It knows the open windows and gives each its id,
//! knows which agent opened which, runs the helpers that work in them, and keeps two agents from acting in one window at the
//! same time. Listening on the pipe is the lock: a second server that cannot listen exits at once.
//!
//! Everything runs on one thread, so state changes only at an await. What can wait for another program runs in a helper.
mod acting;
mod reading;
mod refs;
mod desk;
mod tools;
mod windows;

use crate::{call, common::*, helper_client::{For, Helpers}, install, ipc::*, log, render, sys, text, update};
use serde_json::{Map, Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashSet},
    rc::{Rc, Weak},
};
use tokio::{
    sync::watch,
    task::spawn_local,
    time::{sleep, timeout},
};
pub use windows::{Window, is_open as is_open_window};
use windows::Windows;

/// A failed call: a code the agent's text is chosen by, what happened, and data for that text
#[derive(Debug, Clone)]
pub struct ToolError {
    pub code: String,
    pub detail: String,
    pub data: Value,
}
impl ToolError {
    pub fn new(code: impl Into<String>, detail: impl Into<String>) -> ToolError {
        ToolError { code: code.into(), detail: detail.into(), data: Value::Null }
    }
    pub fn with(mut self, data: Value) -> ToolError {
        self.data = data;
        self
    }
    pub fn set(&mut self, key: &str, value: Value) {
        if !self.data.is_object() {
            self.data = json!({});
        }
        self.data[key] = value;
    }
}
pub type Answer = Result<Value, ToolError>;

/// Whether a dotted word is a request to a helper rather than a phrase
#[cfg(test)]
pub fn is_op(word: &str) -> bool {
    ["ui.", "test."].iter().any(|op| word.starts_with(op)) || ["manage.restore", "manage.minimize"].contains(&word)
}

struct Session {
    harness: Value,
    /// Its adapters. Commands an agent runs side by side share one session, also with the adapter its harness started.
    adapters: u32,
    /// The process that started its adapter and when that began, which for Claude Code is that agent's own
    started_by: Option<(u32, u64)>,
    last_seen: i64,
}
/// The install's hold on the server: while it swaps the installed files or removes them, new tool calls are refused at
/// once with SERVER_PAUSED, and what already runs finishes. Only one install holds it at a time. When the running
/// work does not finish within the time the install gives, the server serves again and the install changes nothing.
/// An install whose link closes lets go too, so one that dies never leaves the server refusing calls.
struct Hold {
    link: u64,
    ready: bool,
    finishing: bool,
}

pub struct Server {
    me: Weak<Server>,
    token: String,
    started_at: i64,
    pub helpers: Helpers,
    /// What is to be written of the windows and sessions next, and who writes it now
    unsaved: RefCell<Option<Value>>,
    saving: tokio::sync::Mutex<()>,
    pub windows: Windows,
    reading: acting::Reading,
    sessions: RefCell<BTreeMap<String, Session>>,
    /// Which agent has heard of which password or permission prompt
    prompts_told: RefCell<HashSet<(String, windows::Win)>>,

    calls: Cell<u32>,
    adapters: Cell<u32>,
    last_activity: Cell<i64>,
    hold: RefCell<Option<Hold>>,
    listening: watch::Sender<bool>,
}

/// Counts something running, for as long as it is held
struct Counted<'a>(&'a Cell<u32>);
impl<'a> Counted<'a> {
    fn new(count: &'a Cell<u32>) -> Counted<'a> {
        count.set(count.get() + 1);
        Counted(count)
    }
}
impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.set(self.0.get() - 1);
    }
}

/// How long a session's name stays with the windows it opened after its last adapter closed
fn grace_ms() -> i64 {
    var_ms("ECU_GRACE_MS", 24 * 3_600_000).as_millis() as i64
}

pub async fn run() {
    let mut listener = match Listener::bind(&PIPE) {
        Ok(listener) => listener,
        Err(error) if in_use(&error) => return log!("another server is already listening, so this one exits"),
        Err(error) => return log!("could not listen on {}: {error}", *PIPE),
    };
    let server = Server::new();
    let state = json!({ "pid": std::process::id(), "pipe": *PIPE, "token": server.token, "version": *VERSION, "startedAt": iso(server.started_at) });
    if let Err(error) = write_json(&SERVER_JSON, &state) {
        return log!("could not write server.json: {error}");
    }
    log!("listening {} pid {} version {}", *PIPE, std::process::id(), *VERSION);
    if *IS_INSTALLED {
        update::schedule(server.clone());
    }
    server.start_sweeps();
    let mut listening = server.listening.subscribe();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(stream) => {
                    let server = server.clone();
                    spawn_local(async move { server.client(stream).await });
                }
                Err(error) => { log!("accepting a connection failed: {error}"); sleep(ms(200)).await; }
            },
            _ = listening.wait_for(|on| !*on) => break,
        }
    }
    drop(listener);
    // The process ends in `shutdown`, once what is under way has been answered
    std::future::pending::<()>().await;
}

impl Server {
    fn new() -> Rc<Server> {
        let file = STATE.join("windows.json");
        let saved = read_json(&file).unwrap_or(Value::Null);
        // An agent can still hold a number an earlier server gave, and it must never come to mean something else. When what was kept
        // cannot be read, they go on from the seconds since this was written, which is above all that were ever given.
        let after = if saved.is_null() && file.exists() { (now_ms() / 1000 - 1_798_000_000).max(1) as u64 } else { 0 };
        let sessions = saved["sessions"].as_object().into_iter().flatten().map(|(id, s)| (id.clone(), Session { harness: s["harness"].clone(), adapters: 0, started_by: None, last_seen: s["lastSeen"].as_i64().unwrap_or_else(now_ms) })).collect();
        Rc::new_cyclic(|me: &Weak<Server>| Server {
            me: me.clone(),
            token: random_hex(32),
            started_at: now_ms(),
            helpers: Helpers::default(),
            unsaved: RefCell::default(),
            saving: tokio::sync::Mutex::default(),
            windows: Windows::read(&saved, after),
            reading: acting::Reading::after(saved["lastNumber"].as_u64().unwrap_or(after)),
            sessions: RefCell::new(sessions),
            prompts_told: RefCell::default(),
            calls: Cell::new(0),
            adapters: Cell::new(0),
            last_activity: Cell::new(now_ms()),
            hold: RefCell::default(),
            listening: watch::channel(true).0,
        })
    }
    fn rc(&self) -> Rc<Server> {
        self.me.upgrade().expect("the server lives as long as its process")
    }

    /// The windows and sessions as they are now go on disk with the next `saved`
    fn save(&self) {
        let mut state = self.windows.write();
        state["lastNumber"] = json!(self.reading.last());
        state["sessions"] = self.sessions.borrow().iter().map(|(id, s)| (id.clone(), json!({ "harness": s.harness, "lastSeen": s.last_seen }))).collect::<Map<_, _>>().into();
        *self.unsaved.borrow_mut() = Some(state);
    }
    /// Returns once what was to be saved is written. A call waits for this before it answers, so a server that is ended right after
    /// keeps the ids of the windows it named. The writing is done beside the server's one thread, so a slow disk holds up no other agent.
    async fn saved(&self) {
        let _one = self.saving.lock().await;
        let Some(state) = self.unsaved.take() else { return };
        let written = tokio::task::spawn_blocking(move || keep_json(&STATE.join("windows.json"), &state)).await;
        if let Ok(Err(error)) = written {
            log!("could not save state: {error}");
        }
    }

    /// The helper of the app a window belongs to
    pub fn helper_of(&self, window: &Window) -> Rc<crate::helper_client::Helper> {
        let pid = window.app_pid();
        // Windows keeps everything a normal program sends from an app that runs as administrator
        let whose = if sys::is_above(pid) { For::Admin(pid, sys::began(pid)) } else { For::App(pid, sys::began(pid)) };
        self.helpers.of(whose)
    }
    /// The helper that owns the front window and the real mouse and keyboard, for a step after which the front goes back
    pub async fn front_helper(&self, window: &Window) -> Rc<crate::helper_client::Helper> {
        self.front_helper_for(window, false).await
    }
    /// The same, for a window that is to stay in front if `stays`
    pub async fn front_helper_for(&self, window: &Window, stays: bool) -> Rc<crate::helper_client::Helper> {
        // Its own helper stops giving the front back first, and so does the one that opens apps, which keeps a new window behind for a while
        for helper in [self.helper_of(window), self.helpers.of(For::Shell)] {
            if helper.running() {
                let _ = helper.request("stage.unmind", json!({ "hwnd": window.win.0, "stays": stays }), 1000).await;
            }
        }
        let front = self.helpers.of(For::Front);
        if !sys::is_above(window.app_pid()) {
            return front;
        }
        let _ = front.request("front.ready", json!({}), 5000).await;
        self.helper_of(window)
    }

    /// The harness of an agent that opened a window, and whether that agent is still there
    pub fn agent(&self, session: &str) -> Option<(String, bool)> {
        let sessions = self.sessions.borrow();
        let s = sessions.get(session)?;
        Some((s.harness.as_str().unwrap_or("unknown").to_string(), s.adapters > 0))
    }

    fn start_sweeps(&self) {
        let every = |slow: i64| ms(if *FAST { 200 } else { slow });
        let me = self.rc();
        spawn_local(async move {
            loop {
                sleep(every(15_000)).await;
                me.helpers.tidy().await;
                if *IS_INSTALLED {
                    install::tidy();
                }
                let before = me.sessions.borrow().len();
                me.sessions.borrow_mut().retain(|_, s| s.adapters > 0 || now_ms() - s.last_seen <= grace_ms());
                let gone = me.windows.forget_closed();
                me.reading.keep_only(|id| me.windows.knows(id));
                if gone || me.sessions.borrow().len() != before {
                    me.save();
                }
                me.saved().await;
            }
        });
        // A window left out of sight goes back soon after its helper ended, or once this server finds it
        let me = self.rc();
        spawn_local(async move {
            loop {
                me.helpers.put_back_above();
                let _ = tokio::time::timeout(every(15_000), me.helpers.ended.notified()).await;
                // Its process is gone a moment after its pipe
                sleep(ms(300)).await;
            }
        });
        // Everything runs on this one thread, so whatever holds it up holds up every agent, and new sessions find the pipe busy
        spawn_local(async {
            loop {
                let began = std::time::Instant::now();
                sleep(ms(500)).await;
                let late = began.elapsed().as_millis() as i64 - 500;
                if late > 1000 {
                    log!("the server was held up for {late} ms");
                }
            }
        });
        // With no agent connected for a while, nothing needs the server, so it leaves
        let me = self.rc();
        let idle_exit = var_ms("ECU_IDLE_EXIT_MS", 10 * 60_000).as_millis() as i64;
        spawn_local(async move {
            loop {
                sleep(every(60_000)).await;
                let connected = me.adapters.get() > 0 || me.hold.borrow().is_some() || !me.is_idle();
                if !connected && now_ms() - me.last_activity.get() > idle_exit {
                    log!("idle, exiting");
                    me.shutdown().await;
                }
            }
        });
    }

    // ---------- one call ----------

    fn error_reply(&self, id: &Value, error: &ToolError) -> Value {
        json!({
            "type": "result", "id": id, "ok": false, "data": error.data,
            "error": { "code": error.code, "detail": error.detail, "text": render::error_text(&error.code, &error.detail, &error.data) },
        })
    }

    async fn call(&self, session: &str, message: &Value) -> Value {
        let id = &message["id"];
        let tool = message["tool"].as_str().unwrap_or("");
        if self.hold.borrow().is_some() {
            log!("call {session} {tool} refused during maintenance");
            return self.error_reply(id, &ToolError::new("SERVER_PAUSED", ""));
        }
        let started = now_ms();
        let _running = Counted::new(&self.calls);
        // One left out can come as null, and a window by its number alone
        let mut args = if message["args"].is_object() { message["args"].clone() } else { json!({}) };
        args.as_object_mut().unwrap().retain(|_, value| !value.is_null());
        if args["window"].is_number() {
            args["window"] = json!(format!("w{}", args["window"]));
        }
        let result = match message["deadline"].as_i64() {
            None => Err(ToolError::new("INVALID_ARGUMENT", "The call came without a deadline.")),
            Some(at) => with_deadline(at - RESERVE_MS, self.run_tool(session, tool, &args)).await,
        };
        // With every answer, since any of them can name a window for the first time
        self.save();
        self.saved().await;
        let took = now_ms() - started;
        match result {
            Ok(mut data) => {
                let how = data["how"].as_str().map(|h| format!(" how {h}")).unwrap_or_default();
                log!("call {session} {tool} ok {took} ms{how}");
                let prompt = self.prompt_said(session, false);
                if let Some(said) = &prompt {
                    data["securityPrompt"] = json!(said);
                }
                let said = render::result(tool, &data);
                let mut content = vec![json!({ "type": "text", "text": prompt.map_or(said.clone(), |prompt| format!("{said}\n{prompt}")) })];
                if let Some(image) = data.as_object_mut().and_then(|d| d.remove("image")).filter(Value::is_string) {
                    content.push(json!({ "type": "image", "data": image, "mimeType": "image/png" }));
                }
                json!({ "type": "result", "id": id, "ok": true, "content": content, "data": data })
            }
            Err(mut error) => {
                // What an agent typed can be a password, so it reaches neither the log nor an error
                let quiet = unsaid(&error.detail, Some(tool), &args);
                log!("call {session} {tool} {} {took} ms {}", error.code, quiet.chars().take(600).collect::<String>());
                error.detail = quiet;
                // One that is open can be why nothing worked, whoever it is for
                if let Some(said) = self.prompt_said(session, true) {
                    error.detail = format!("{} {said}", error.detail).trim().to_string();
                }
                if !error.data.is_null() {
                    error.data = serde_json::from_str(&unsaid(&error.data.to_string(), Some(tool), &args)).unwrap_or(Value::Null);
                }
                self.error_reply(id, &error)
            }
        }
    }

    /// Names a password or permission prompt of Windows that is open, once to each agent, and again with every error, which it can be the
    /// reason for. One on a screen of its own is named each time, since nothing works until it is closed. It is never answered here:
    /// whoever it is for may want to, and an agent cancels it like any dialog where Windows lets it.
    fn prompt_said(&self, session: &str, again: bool) -> Option<String> {
        Some(match windows::security_prompt()? {
            windows::Prompt::Window(win, workable) => {
                let mut told = self.prompts_told.borrow_mut();
                told.retain(|(_, one)| one.exists());
                if !told.insert((session.to_string(), win)) && !again {
                    return None;
                }
                let (window, title) = (self.windows.of(win).name(), win.text());
                text::phrase(if workable { "prompt.window" } else { "prompt.above" }, &[("window", &window), ("title", &title)])
            }
            windows::Prompt::Apart => text::phrase("prompt.apart", &[]),
        })
    }

    async fn run_tool(&self, session: &str, tool: &str, args: &Value) -> Answer {
        let Some(spec) = text::tool(tool) else {
            let tools: Vec<&str> = text::tools().iter().filter_map(|t| t["name"].as_str()).collect();
            let call = format!("\"{}\" call", server_program().display());
            return Err(ToolError::new("UNKNOWN_TOOL", text::phrase("error.unknown_tool", &[("tool", tool), ("tools", &tools.join(", ")), ("call", &call)])));
        };
        if let Some(problem) = call::problem(tool, args) {
            return Err(ToolError::new("INVALID_ARGUMENT", problem));
        }
        for key in text::required(spec) {
            if args[key].is_null() || args[key] == "" {
                return Err(ToolError::new("INVALID_ARGUMENT", format!("{tool} needs {key}.")));
            }
        }
        if args["ref"] == "" {
            return Err(ToolError::new("INVALID_ARGUMENT", "ref is empty. Take one from read_window or find."));
        }
        self.tool(session, tool, args).await
    }

    // ---------- the pipe ----------

    async fn client(self: Rc<Self>, stream: impl Stream + 'static) {
        let (conn, mut lines) = Conn::start(stream);
        let Ok(Some(hello)) = timeout(ms(5000), lines.next()).await else { return conn.end() };
        self.last_activity.set(now_ms());
        if hello["type"] != "hello" || hello["token"] != self.token.as_str() {
            return conn.end();
        }
        match hello["role"].as_str().unwrap_or("") {
            "adapter" => self.adapter(&conn, &mut lines, &hello).await,
            "control" => {
                conn.send(&json!({ "type": "welcome", "server": *VERSION, "app": if *IS_INSTALLED { APP.clone() } else { ME.clone() }, "pid": std::process::id() }));
                while let Some(message) = lines.next().await {
                    if message["type"] == "control" {
                        let (me, conn) = (self.clone(), conn.clone());
                        spawn_local(async move { me.control(&conn, message).await });
                    }
                }
                let mut hold = self.hold.borrow_mut();
                if hold.as_ref().is_some_and(|h| h.link == conn.id && !h.finishing) {
                    *hold = None;
                    log!("the install closed its link, serving again");
                }
            }
            _ => {}
        }
        self.last_activity.set(now_ms());
        conn.end();
    }

    /// The session of an adapter that does not say which agent it is, as those from before an update do not, by the Claude Code process
    /// that started it. Only when it is the one session of that process, so never beside a name that is known.
    fn unnamed_session_of(&self, process: (u32, u64)) -> Option<String> {
        let sessions = self.sessions.borrow();
        let mut its = sessions.iter().filter(|(_, s)| s.adapters > 0 && s.started_by == Some(process));
        let (id, s) = its.next().filter(|_| its.next().is_none())?;
        (id.starts_with("s-") && s.harness.as_str().is_some_and(|h| h.starts_with("claude"))).then(|| id.clone())
    }

    async fn adapter(self: &Rc<Self>, conn: &Rc<Conn>, lines: &mut Lines, hello: &Value) {
        let client = &hello["client"];
        // With when it began, since Windows gives the number of a process that ended to a later one
        let process = |pid: u32| Some((pid, sys::began(pid))).filter(|(_, began)| *began != 0);
        let started_by = if client["harness"] == "command line" { None } else { client["pid"].as_u64().and_then(|pid| process(sys::started_by(pid as u32, "server.log")?)) };
        let unnamed = client["claude"].as_u64().and_then(|pid| self.unnamed_session_of(process(pid as u32)?));
        let session = unnamed.unwrap_or_else(|| hello["session"].as_str().unwrap_or("").to_string());
        let (harness, adapters, started_by) = match (self.sessions.borrow().get(&session), &client["harness"]) {
            // A command leaves what is known of the agent's adapter
            (Some(s), harness) if harness.is_null() || harness == "command line" => (s.harness.clone(), s.adapters, s.started_by),
            (s, harness) => (harness.clone(), s.map_or(0, |s| s.adapters), started_by),
        };
        self.sessions.borrow_mut().insert(session.clone(), Session { harness, adapters: adapters + 1, started_by, last_seen: now_ms() });
        self.adapters.set(self.adapters.get() + 1);
        self.save();
        self.saved().await;
        conn.send(&json!({ "type": "welcome", "server": *VERSION, "session": session }));
        log!("adapter connected {session} {}", hello["client"]);
        while let Some(message) = lines.next().await {
            self.last_activity.set(now_ms());
            if message["type"] == "call" {
                let (me, conn, session) = (self.clone(), conn.clone(), session.clone());
                spawn_local(async move {
                    let id = message["id"].clone();
                    let server = me.clone();
                    // A fault in one call is answered as one, and the server goes on
                    let reply = spawn_local(async move { server.call(&session, &message).await }).await;
                    conn.send(&reply.unwrap_or_else(|_| me.error_reply(&id, &ToolError::new("INTERNAL", "The server stopped working on this call partway, so what it did is unknown."))));
                });
            }
        }
        self.adapters.set(self.adapters.get() - 1);
        if let Some(s) = self.sessions.borrow_mut().get_mut(&session) {
            (s.adapters, s.last_seen) = (s.adapters - 1, now_ms());
        }
        self.save();
        self.saved().await;
        log!("adapter disconnected {session}");
    }

    // ---------- the install's requests ----------

    /// Whether no tool call is under way
    pub fn is_idle(&self) -> bool {
        self.calls.get() == 0
    }

    async fn until(&self, limit: i64, check: impl Fn() -> bool) -> bool {
        let end = now_ms() + limit;
        while !check() && now_ms() < end {
            sleep(ms(100)).await;
        }
        check()
    }

    async fn control(&self, conn: &Rc<Conn>, message: Value) {
        let answer = |mut fields: Value| {
            fields["type"] = json!("control-result");
            fields["id"] = message["id"].clone();
            if fields["ok"].is_null() {
                fields["ok"] = json!(true);
            }
            conn.send(&fields);
        };
        let holds = |ready: bool| self.hold.borrow().as_ref().is_some_and(|h| h.link == conn.id && (!ready || h.ready));
        match message["op"].as_str().unwrap_or("") {
            "maintenance" => {
                if self.hold.borrow().is_some() {
                    return answer(json!({ "ok": false, "error": "Another install or uninstall is under way.", "busy": true, "waitFor": "setup" }));
                }
                *self.hold.borrow_mut() = Some(Hold { link: conn.id, ready: false, finishing: false });
                log!("pausing new calls for an install");
                self.until(message["waitMs"].as_i64().unwrap_or(0).clamp(0, 600_000), || self.is_idle() || !holds(false)).await;
                if !holds(false) {
                    return; // the install let go while the work ran
                }
                if !self.is_idle() {
                    *self.hold.borrow_mut() = None;
                    log!("the running calls did not finish in time, so the server serves again");
                    return answer(json!({ "ok": false, "error": "Desktop calls were still running.", "busy": true, "waitFor": "calls" }));
                }
                self.hold.borrow_mut().as_mut().unwrap().ready = true;
                answer(json!({}));
            }
            "resume" => {
                if self.hold.borrow().as_ref().is_some_and(|h| h.link == conn.id && !h.finishing) {
                    *self.hold.borrow_mut() = None;
                    log!("the install let go, serving again");
                }
                answer(json!({}));
            }
            op @ ("restart" | "uninstall") => {
                if !holds(true) {
                    return answer(json!({ "ok": false, "error": format!("{op} needs maintenance first") }));
                }
                self.hold.borrow_mut().as_mut().unwrap().finishing = true;
                log!("stopping for an {}", if op == "restart" { "install" } else { "uninstall" });
                // The next server takes the pipe once this one stops listening
                let _ = self.listening.send(false);
                answer(json!({}));
                sleep(ms(200)).await;
                self.shutdown().await;
            }
            op => answer(json!({ "ok": false, "error": format!("unknown op {op}") })),
        }
    }

    async fn shutdown(&self) {
        let _ = self.listening.send(false);
        self.helpers.stop().await;
        if read_json(&SERVER_JSON).is_some_and(|s| s["pid"] == std::process::id()) {
            let _ = std::fs::remove_file(&*SERVER_JSON);
        }
        std::process::exit(0);
    }
}

/// A message without the words a call was given to type into a window
fn unsaid(text: &str, tool: Option<&str>, args: &Value) -> String {
    // In run_steps each step has arguments of its own
    let every = args["steps"].as_array().into_iter().flatten().map(|step| if step["args"].is_object() { (step["tool"].as_str(), &step["args"]) } else { (step["tool"].as_str(), step) });
    let values = every.chain([(tool, args)]).flat_map(|(tool, args)| {
        // Only press_key types its text. Elsewhere it is the words of a control.
        let typed = if tool == Some("press_key") { &args["text"] } else { &Value::Null };
        args["fields"].as_array().into_iter().flatten().map(|f| &f["value"]).chain([typed])
    });
    values.filter_map(Value::as_str).filter(|v| !v.trim().is_empty()).fold(text.to_string(), |text, value| {
        // The way it stands in JSON too, where a quote or a backslash in it is written differently
        let inner = json!(value).to_string();
        hide(&hide(&text, value), &inner[1..inner.len() - 1])
    })
}
fn hide(text: &str, value: &str) -> String {
    if value.chars().count() > 2 { text.replace(value, "(hidden)") } else { hide_word(text, value) }
}
/// One or two typed characters are in many words, so they are taken out only where they stand alone
fn hide_word(text: &str, short: &str) -> String {
    let joins = |a: Option<char>, b: Option<char>| a.is_some_and(char::is_alphanumeric) && b.is_some_and(char::is_alphanumeric);
    let (mut out, mut from) = (String::new(), 0);
    for (at, _) in text.match_indices(short) {
        let end = at + short.len();
        if joins(text[..at].chars().next_back(), short.chars().next()) || joins(text[end..].chars().next(), short.chars().next_back()) {
            continue;
        }
        out.push_str(&text[from..at]);
        out.push_str("(hidden)");
        from = end;
    }
    out + &text[from..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_words_stay_out_of_messages() {
        let args = |v: &str| json!({ "fields": [{ "ref": "e1", "value": v }] });
        assert_eq!(unsaid("The window said: 'ab is too short', about", Some("fill"), &args("ab")), "The window said: '(hidden) is too short', about");
        assert_eq!(unsaid("7 of 17 fields", Some("fill"), &args("7")), "(hidden) of 17 fields");
        assert_eq!(unsaid("wrong: hunter2", Some("fill"), &args("hunter2")), "wrong: (hidden)");
        assert_eq!(unsaid("nothing here", Some("fill"), &args(" ")), "nothing here");
        let key = json!({ "text": "hunter2" });
        assert_eq!(unsaid("typed hunter2", Some("press_key"), &key), "typed (hidden)");
        assert_eq!(unsaid("nothing reads hunter2", Some("click"), &key), "nothing reads hunter2", "the words of a control are no secret");
        assert_eq!(unsaid("typed hunter2", Some("run_steps"), &json!({ "steps": [{ "tool": "press_key", "text": "hunter2" }] })), "typed (hidden)");
    }
}
