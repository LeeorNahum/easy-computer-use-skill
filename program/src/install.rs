//! Installs, checks and removes easy-computer-use for the current user. The program lives at one path, INSTALLED, and each harness
//! is pointed there. A new version takes that path in one step once the server has paused and finished its running calls, also
//! while older processes still run from it. The previous version waits beside it until every step has passed and the new
//! server runs, and goes back when any of that fails. A record on disk says a swap has not passed yet, so whatever starts next
//! after a stop undoes it.
use crate::{common::*, harness, ipc::*, sys, update};
use serde_json::{Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use tokio::time::sleep;

/// What sets a computer up
pub const COMMAND: &str = "irm https://raw.githubusercontent.com/LeeorNahum/easy-computer-use-skill/main/install.ps1 | iex";

/// What a command did, one line each, and how it ends
#[derive(Default)]
pub struct Report {
    pub ok: bool,
    /// It waited for work that ends by itself and changed nothing
    pub deferred: bool,
    pub lines: Vec<String>,
}
impl Report {
    fn failed(line: impl Into<String>) -> Report {
        Report { lines: vec![line.into()], ..Report::default() }
    }
}

fn state_file(name: &str) -> PathBuf {
    STATE.join(name)
}
fn activation() -> PathBuf {
    state_file("activation.json")
}

// ---------- what an install leaves beside the program ----------

/// Removes programs an update moved aside, except one a record still needs. One that a session still runs stays until a
/// later try.
fn clean_programs(keep: Option<&Path>) {
    for entry in fs::read_dir(&*APP).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let aside = name.starts_with(&format!("{NAME}.old-")) || name.starts_with(&format!("{NAME}.new-"));
        if aside && !keep.is_some_and(|k| same_path(k, &entry.path())) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Removes a program an update moved aside, once the last session that ran it has ended
pub fn tidy() {
    if !activation().exists()
        && let Ok(_lock) = take_lock()
    {
        clean_programs(None);
    }
}

// ---------- one install at a time ----------

/// One install or uninstall at a time for this user, also when no server runs to hold the others off. Only one process
/// can listen on this name, and the system frees it when that process ends, however it ends.
fn take_lock() -> io::Result<Listener> {
    Listener::bind(&if cfg!(windows) { format!("{}-setup", *PIPE) } else { format!("{}.setup", *PIPE) })
}
/// The same for an install or uninstall, which waits a moment, since the server's housekeeping takes it for a few milliseconds
async fn wait_for_lock() -> io::Result<Listener> {
    let end = now_ms() + 2000;
    loop {
        match take_lock() {
            Err(error) if in_use(&error) && now_ms() < end => sleep(ms(50)).await,
            answer => return answer,
        }
    }
}
const LOCKED: &str = "Another install or uninstall is running. Run this again once it ends.";
fn locked(error: io::Error, what: &str) -> Report {
    if in_use(&error) { Report { deferred: true, lines: vec![LOCKED.into()], ..Report::default() } } else { Report::failed(format!("Could not start the {what}: {error}")) }
}

// ---------- the running server ----------

/// The server that answers now, if any
#[derive(Default, Clone)]
struct State {
    server: bool,
    app: String,
    version: String,
}
async fn state() -> State {
    let Some(link) = Control::open().await else { return State::default() };
    let text = |v: &Value| v.as_str().unwrap_or("").to_string();
    State { server: true, app: text(&link.welcome["app"]), version: text(&link.welcome["server"]) }
}
impl State {
    fn runs(&self, version: &str) -> bool {
        self.server && same_path(Path::new(&self.app), &APP) && self.version == version
    }
    fn where_from(&self) -> &str {
        if self.app.is_empty() { "another copy" } else { &self.app }
    }
}

/// The server that answers within a while, once whoever reconnects has started one
async fn server_back(limit: i64) -> State {
    let end = now_ms() + limit;
    loop {
        let now = state().await;
        if now.server || now_ms() >= end {
            return now;
        }
        sleep(ms(300)).await;
    }
}

async fn gone(pid: u32, limit: i64) -> bool {
    let end = now_ms() + limit;
    while sys::alive(pid) && now_ms() < end {
        sleep(ms(100)).await;
    }
    !sys::alive(pid)
}
/// Whether anything listens on the pipe, without saying hello to it
async fn pipe_held() -> bool {
    connect(&PIPE).await.is_ok()
}

/// The server taken out of service for an install
enum Held {
    /// No server runs
    None,
    /// It admits no calls, its running ones have finished, and it waits
    Link(Control),
    /// It did not take part, so its process was ended
    Stopped(String),
    /// Work that ends by itself holds it, and nothing changed
    Wait { why: String, until: &'static str },
    /// Something that does not end by itself is in the way, with the step for a person
    Blocked { why: String, next: String },
}

/// Takes the server that owns the pipe out of service. One that does not answer is stopped once the system shows it is an
/// easy-computer-use program, and nothing else ever is.
async fn hold_server(verb: &str) -> Held {
    // How long running desktop calls get to finish. The longest call an agent can make ends well inside it.
    let drain = var_ms("ECU_DRAIN_MS", 180_000);
    let mut pid = read_json(&SERVER_JSON).and_then(|s| s["pid"].as_u64()).unwrap_or(0) as u32;
    if let Some(mut link) = Control::open().await {
        let answer = link.request("maintenance", drain + Duration::from_secs(15), json!({ "waitMs": drain.as_millis() as u64 })).await;
        if answer["ok"] == true {
            return Held::Link(link);
        }
        if answer["busy"] == true {
            return Held::Wait { why: answer["error"].as_str().unwrap_or("").into(), until: if answer["waitFor"] == "calls" { "they finish" } else { "it ends" } };
        }
        pid = link.pid();
    }
    let mut stopped = None;
    if sys::is_ours(pid) && pid != std::process::id() {
        let program = sys::program_of(pid).unwrap_or_default();
        sys::end_process(pid);
        if !gone(pid, 5000).await {
            return Held::Blocked { why: format!("The server (process {pid}) did not stop."), next: format!("End it, then run the {verb} again.") };
        }
        stopped = Some(format!("Stopped the server (process {pid}) running {}, which did not take part in the {verb}.", program.display()));
    }
    // A process reads as ended a moment before the system closes its handles, the pipe among them
    let end = now_ms() + if stopped.is_some() { 5000 } else { 0 };
    let mut held = pipe_held().await;
    while held && now_ms() < end {
        sleep(ms(100)).await;
        held = pipe_held().await;
    }
    if held {
        return Held::Blocked { why: format!("A program that is not an easy-computer-use server answers on {}.", *PIPE), next: format!("Close the program that holds it, then run the {verb} again.") };
    }
    stopped.map_or(Held::None, Held::Stopped)
}
impl Held {
    /// Why nothing changed, when the server could not be taken
    fn refusal(&self, verb: &str, unchanged: &str) -> Option<String> {
        match self {
            Held::Wait { why, until } => Some(format!("{unchanged}: {why} Run the {verb} again once {until}.")),
            Held::Blocked { why, next } => Some(format!("{unchanged}: {why} {next}")),
            _ => None,
        }
    }
    /// Lets go of a held server without changing anything, so it serves again
    async fn release(self) {
        if let Held::Link(mut link) = self {
            link.request("resume", ms(5000), json!({})).await;
        }
    }
}

/// Has a held server leave, so the installed program can serve
async fn restart(mut link: Control) -> &'static str {
    let pid = link.pid();
    let answer = link.request("restart", ms(30_000), json!({})).await;
    drop(link);
    gone(pid, 10_000).await;
    if answer["ok"] == true { "Restarted the server." } else { "The server did not answer the restart, so it may still run the previous version until it restarts." }
}

// ---------- install ----------

/// The version of a program file, as it says itself
async fn version_of(program: &Path) -> Option<String> {
    if !program.exists() {
        return None;
    }
    let mut command = Command::new(program);
    command.arg("--version");
    let ran = sys::run(command, ms(20_000)).await;
    ran.out.trim().rsplit(' ').next().filter(|v| ran.ok && version_parts(v) != [0, 0, 0]).map(String::from)
}
fn same_file(a: &Path, b: &Path) -> bool {
    fs::metadata(a).ok().map(|m| m.len()) == fs::metadata(b).ok().map(|m| m.len()) && fs::read(a).ok() == fs::read(b).ok()
}

/// Installs this program as the installed copy and registers it
pub async fn install(update: bool) -> Report {
    let _lock = match wait_for_lock().await {
        Ok(lock) => lock,
        Err(error) => return locked(error, "install"),
    };
    let report = install_locked(update).await;
    if update && !report.ok && !report.deferred {
        update::record_failure(&report.lines.join(" "));
    }
    report
}

async fn install_locked(update: bool) -> Report {
    let version = VERSION.as_str();
    let app = APP.display();
    let mut lines: Vec<String> = Vec::new();
    ensure_state();
    if let Err(error) = fs::create_dir_all(&*APP) {
        return Report::failed(format!("Could not install into {app}: {error}"));
    }

    // A new version an earlier install left in place without seeing it pass goes back first, so the previous version is
    // never discarded for one that may not run
    let record = read_json(&activation()).unwrap_or(Value::Null);
    let previous = record["old"].as_str().map(PathBuf::from).filter(|p| p.exists());
    clean_programs(previous.as_deref());
    if let Some(previous) = previous {
        let from = record["from"].as_str().unwrap_or("The previous version").to_string();
        lines.push(format!("An earlier install of {} stopped before it finished.", record["to"].as_str().unwrap_or("a new version")));
        let back = roll_back(&previous, &from).await;
        lines.push(back.line);
        if !back.restored {
            return Report { deferred: back.deferred, lines, ..Report::default() };
        }
    }
    let _ = fs::remove_file(activation());

    let before = version_of(&INSTALLED).await;
    let mut target = version.to_string();
    let mut staged = None;
    if same_path(&ME, &INSTALLED) {
        lines.push(format!("{NAME} {version} is installed in {app}."));
    } else if let Some(newer) = before.clone().filter(|b| version_parts(b) > version_parts(version)) {
        lines.push(format!("{app} already holds {newer}, newer than this copy's {version}, so it was kept."));
        target = newer;
    } else if same_file(&ME, &INSTALLED) {
        lines.push(format!("{NAME} {version} is already installed in {app}."));
    } else {
        let file = sys::beside("new");
        let copied = fs::copy(&*ME, &file).and_then(|_| fs::OpenOptions::new().write(true).open(&file)?.sync_all());
        if copied.is_err() || !same_file(&ME, &file) {
            let _ = fs::remove_file(&file);
            return Report::failed(format!("Could not install into {app}: {}", copied.err().map_or("the copy does not match.".into(), |e| e.to_string())));
        }
        staged = Some(file);
    }
    let copy = staged.is_some();
    let drop_staged = |staged: &Option<PathBuf>| staged.iter().for_each(|f| drop(fs::remove_file(f)));

    // The server is taken out of service when the program changes, and when the one running is not the installed copy at
    // this version
    let running = state().await;
    let recorded = read_json(&SERVER_JSON).and_then(|s| s["pid"].as_u64()).unwrap_or(0) as u32;
    let stale = if running.server { !running.runs(&target) } else { sys::alive(recorded) };
    let mut held = if copy || stale { hold_server("install").await } else { Held::None };
    if let Some(why) = held.refusal("install", "Nothing was changed") {
        drop_staged(&staged);
        lines.push(why);
        return Report { deferred: matches!(held, Held::Wait { .. }), lines, ..Report::default() };
    }
    if let Held::Stopped(line) = &held {
        lines.push(line.clone());
    }

    // The swap, on record until every step after it has passed
    let mut previous = None;
    if let Some(new) = &staged {
        let old = sys::beside("old");
        // Without the record a stop could not be put right, so nothing is swapped then
        let recorded = before.as_ref().map_or(Ok(()), |before| write_json(&activation(), &json!({ "from": before, "to": version, "old": old })));
        if let Err(error) = recorded.and_then(|()| sys::put_program(new, &INSTALLED, &old)) {
            drop_staged(&staged);
            let _ = fs::remove_file(activation());
            held.release().await;
            lines.push(format!("Could not install {version}: {} could not be replaced ({error}), so the previous version stays. A program such as a virus scanner may be reading it. Install again in a moment.", INSTALLED.display()));
            return Report { lines, ..Report::default() };
        }
        // A file with no version in it is nothing to go back to
        previous = Some(old).filter(|_| before.is_some());
    }
    stop_here("after the swap");
    let mut failed: Vec<String> = Vec::new();
    let was_held = !matches!(held, Held::None);
    if let Held::Link(link) = std::mem::replace(&mut held, Held::None) {
        lines.push(restart(link).await.into());
    }
    if was_held || copy {
        // An agent session starts a server on the freed pipe. When nobody does, the install starts the installed one, so the new
        // version is seen running before the previous one goes.
        let mut next = server_back(1000).await;
        if !next.server && previous.is_some() {
            start_server(&INSTALLED, "server.log");
            next = server_back(10_000).await;
        }
        // One from another copy is stopped once more
        if next.server && !next.runs(&target) {
            match hold_server("install").await {
                Held::Link(link) => lines.push(format!("Stopped a server from {} that took the pipe. {}", next.where_from(), restart(link).await)),
                Held::Stopped(line) => lines.push(line),
                _ => {}
            }
            start_server(&INSTALLED, "server.log");
            next = server_back(5000).await;
            if next.server && !next.runs(&target) && previous.is_none() {
                failed.push(format!("A server from {} keeps taking the pipe. Restart the agent sessions registered to that copy.", next.where_from()));
            }
        }
    }

    // The new version counts as installed only once its server runs
    let now = state().await;
    let why = if previous.is_none() {
        None
    } else if !now.server {
        Some("no server started from it".to_string())
    } else if !now.runs(&target) {
        Some(format!("the server that answers runs {} from {}", if now.version.is_empty() { "another version" } else { &now.version }, now.where_from()))
    } else {
        None
    };
    if why.is_none() {
        let (done, problems) = harness::register_all().await;
        lines.extend(done);
        failed.extend(problems);
    }

    // Any step that failed after the swap puts the previous version back
    if let Some(previous) = previous.as_ref().filter(|_| why.is_some() || !failed.is_empty()) {
        let before = before.unwrap_or_default();
        let back = roll_back(previous, &before).await;
        lines.push(format!("{version} was put in {app}, but {}.", why.as_deref().unwrap_or("a later step failed")));
        lines.extend(failed);
        lines.push(back.line);
        return Report { lines, ..Report::default() };
    }
    let _ = fs::remove_file(activation());
    clean_programs(None);
    if copy {
        lines.push(match before.filter(|b| b != version) {
            Some(before) => format!("Installed {version} in {app}, replacing {before}."),
            None => format!("Installed {version} in {app}."),
        });
    }

    // Only an install that passed clears a failed one on record
    let ok = failed.is_empty();
    if ok && (update || update::failed_before()) {
        update::record(json!({ "installed": target }));
    }
    lines.extend(failed);
    Report { ok, lines, ..Report::default() }
}

/// Where a test ends this process, to show what a stop at that moment leaves
fn stop_here(at: &str) {
    if cfg!(debug_assertions) && var("ECU_STOP").as_deref() == Some(at) {
        std::process::exit(99);
    }
}

// ---------- going back ----------

struct Back {
    /// The previous program is in place again
    restored: bool,
    deferred: bool,
    line: String,
}

/// Puts the previous program back in place of a new one that did not pass: the server that now holds the pipe is paused, the program
/// goes back, and the previous version is then looked for running
async fn roll_back(previous: &Path, version: &str) -> Back {
    let kept = "The next install puts it back.";
    let held = hold_server("install").await;
    match &held {
        Held::Wait { why, until } => return Back { restored: false, deferred: true, line: format!("{version} could not be put back yet: {why} Run the install again once {until}.") },
        Held::Blocked { why, next } => return Back { restored: false, deferred: false, line: format!("{version} could not be put back: {why} {kept} {next}") },
        _ => {}
    }
    let aside = sys::beside("old");
    if let Err(error) = sys::put_program(previous, &INSTALLED, &aside) {
        held.release().await;
        return Back { restored: false, deferred: false, line: format!("{version} could not be put back ({error}). {kept}") };
    }
    let _ = fs::remove_file(&aside);
    let _ = fs::remove_file(activation());
    if let Held::Link(link) = held {
        restart(link).await;
    }
    let mut now = server_back(1000).await;
    if !now.server {
        start_server(&INSTALLED, "server.log");
        now = server_back(10_000).await;
    }
    clean_programs(None);
    let line = if !now.server {
        format!("{version} is back in {}, but no server started from it.", APP.display())
    } else if !now.runs(version) {
        format!("{version} is back in {}, but the server that answers runs {} from {}.", APP.display(), now.version, now.where_from())
    } else {
        format!("{version} is back in its place.")
    };
    Back { restored: true, deferred: false, line }
}

// ---------- check and uninstall ----------

/// What is missing, one line each, changing nothing
pub async fn check() -> Report {
    let Some(version) = version_of(&INSTALLED).await else {
        return Report::failed(format!("{NAME} is not installed in {}. To install it, run {COMMAND}.", APP.display()));
    };
    let mut missing = Vec::new();
    if version_parts(&VERSION) > version_parts(&version) {
        missing.push(format!("The installed copy is {version}, older than this copy's {}.", *VERSION));
    }
    missing.extend(harness::problems().await);
    let now = state().await;
    if now.server && !same_path(Path::new(&now.app), &APP) {
        missing.push(format!("The running server is from {}, not the installed copy.", now.app));
    }
    if let Some(error) = read_json(&update::file()).and_then(|u| u["error"].as_str().map(String::from)) {
        missing.push(format!("The last automatic update failed: {error}"));
    }
    if missing.is_empty() {
        return Report { ok: true, lines: vec![format!("{NAME} {version} is installed and registered.")], ..Report::default() };
    }
    Report { lines: missing, ..Report::default() }
}

/// Removes the server and its helpers, the registrations, and every file. Stops before deleting anything while a server still runs.
pub async fn uninstall() -> Report {
    let _lock = match wait_for_lock().await {
        Ok(lock) => lock,
        Err(error) => return locked(error, "uninstall"),
    };
    let mut lines = Vec::new();
    let first = stop_server().await;
    if let Some(refusal) = first.refusal {
        lines.push(format!("Nothing was removed: {refusal}"));
        return Report { deferred: first.deferred, lines, ..Report::default() };
    }
    lines.extend(first.line);
    let (done, mut left) = harness::remove_all().await;
    lines.extend(done);
    match remove_files(&mut lines).await {
        Ok(()) => lines.push(format!("Deleted {}.", STATE.display())),
        Err(why) => left.push(why),
    }
    let ok = left.is_empty();
    lines.extend(left);
    Report { ok, lines, ..Report::default() }
}

#[derive(Default)]
struct Stopped {
    line: Option<String>,
    refusal: Option<String>,
    deferred: bool,
}
/// Stops the server that owns the pipe once its running calls end. Says only what it saw.
async fn stop_server() -> Stopped {
    match hold_server("uninstall").await {
        Held::None => Stopped::default(),
        Held::Stopped(line) => Stopped { line: Some(line), ..Stopped::default() },
        Held::Wait { why, until } => Stopped { refusal: Some(format!("{why} Run the uninstall again once {until}.")), deferred: true, ..Stopped::default() },
        Held::Blocked { why, next } => Stopped { refusal: Some(format!("{why} {next}")), ..Stopped::default() },
        Held::Link(mut link) => {
            let pid = link.pid();
            link.request("uninstall", ms(30_000), json!({})).await;
            drop(link);
            if !gone(pid, 10_000).await {
                return Stopped { refusal: Some(format!("The server (process {pid}) did not stop. End it, then run the uninstall again.")), ..Stopped::default() };
            }
            Stopped { line: Some("Stopped the server.".into()), ..Stopped::default() }
        }
    }
}

/// Deletes the state folder with no server running from it. An agent session still open starts the server again on its next
/// call. Once the program is moved out no server can start from it, and one that started before is stopped, the same
/// checked way, before any other file goes.
async fn remove_files(lines: &mut Vec<String>) -> Result<(), String> {
    // A program that still runs, this one included, cannot be deleted on Windows, but it can be moved out of the folder. It goes
    // to the temporary files, where this deletes it once nothing runs from it.
    let mut moved = Vec::new();
    for entry in fs::read_dir(&*APP).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(NAME) && entry.path().is_file() && (cfg!(unix) || fs::remove_file(entry.path()).is_err()) {
            let aside = std::env::temp_dir().join(format!("{NAME}-removed-{}{}", random_hex(4), if cfg!(windows) { ".exe" } else { "" }));
            match fs::rename(entry.path(), &aside) {
                Ok(()) => moved.push(aside),
                Err(error) if entry.path().exists() => return Err(format!("{} could not be removed ({error}). Close the program that has it open, then run the uninstall again.", entry.path().display())),
                Err(_) => {}
            }
        }
    }
    delete_later(&moved);
    sleep(ms(1000)).await; // a server that was starting when the program moved is listening by now
    let mut error = None;
    for _ in 0..3 {
        let late = stop_server().await;
        if let Some(refusal) = late.refusal {
            return Err(format!("A server started again during the uninstall. {} was not deleted: {refusal}", STATE.display()));
        }
        if let Some(line) = late.line {
            lines.push(format!("A server started again during the uninstall. {line}"));
        }
        for _ in 0..10 {
            // The helper stops a moment after the server that ran it, so its files may take a few tries
            error = fs::remove_dir_all(&*STATE).err().filter(|_| STATE.exists());
            if error.is_none() {
                break;
            }
            sleep(ms(250)).await;
        }
        if !pipe_held().await {
            break;
        }
    }
    if pipe_held().await {
        return Err(format!("A server keeps starting on {}. Close the agent sessions that use it, then run the uninstall again.", *PIPE));
    }
    match error {
        Some(error) => Err(format!("{} could not be deleted ({error}). Delete it once nothing runs from it.", STATE.display())),
        None => Ok(()),
    }
}

/// Deletes files that may still run, a little later and without this process
fn delete_later(files: &[PathBuf]) {
    for file in files {
        if fs::remove_file(file).is_ok() || !cfg!(windows) {
            continue;
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let mut command = Command::new(sys::system32("cmd.exe"));
            command.raw_arg(format!("/d /c for /l %i in (1,1,20) do @(ping -n 2 127.0.0.1 >nul & del \"{0}\" 2>nul & if not exist \"{0}\" exit)", file.display()));
            command.current_dir(std::env::temp_dir()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            sys::hide_window(&mut command);
            let _ = command.spawn();
        }
    }
}
