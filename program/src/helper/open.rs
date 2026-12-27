//! Starting an app, file, folder, settings page or part of Windows by the name a person would use, and finding the window it opens.
//! This runs in a helper of its own, since Windows loads other programs' extensions for it.
use super::{desktop::*, stage};
use crate::{common::*, sys::{self, wide}, win::program_file};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU32, Ordering::SeqCst},
    },
};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, Threading::*},
        Storage::EnhancedStorage::PKEY_AppUserModel_ID,
        UI::{Shell::{PropertiesSystem::*, *}, WindowsAndMessaging::*},
    },
    core::{GUID, HSTRING, PCWSTR, PWSTR},
};

/// The settings pages and parts of Windows with an address of their own, by the names people use
static PLACES: LazyLock<Vec<(String, Vec<String>)>> = LazyLock::new(|| {
    let file: Value = serde_json::from_str(include_str!("../../text/places.json")).expect("text/places.json is valid JSON");
    file.as_object().into_iter().flatten().map(|(address, names)| (address.clone(), names.as_array().into_iter().flatten().filter_map(|n| Some(n.as_str()?.to_string())).collect())).collect()
});

/// An app in the Start menu
#[derive(Clone, Debug)]
struct App {
    name: String,
    /// What Windows starts it by. An app from the Store has one with an exclamation mark.
    id: String,
}
impl App {
    fn exists(&self) -> bool {
        unsafe { SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(format!(r"shell:AppsFolder\{}", self.id)), None) }.is_ok()
    }
    /// The program of a classic app, which takes Windows a moment to look up
    fn program(&self) -> Option<PathBuf> {
        if self.id.contains('!') {
            return None;
        }
        let target = unsafe {
            let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(format!(r"shell:AppsFolder\{}", self.id)), None).ok()?;
            taken(item.GetString(&PKEY_LINK_TARGET))?
        };
        Some(PathBuf::from(target)).filter(|p| p.is_absolute())
    }
}
/// A text Windows made, which has to be freed here
unsafe fn taken(text: windows::core::Result<PWSTR>) -> Option<String> {
    let text = text.ok()?;
    unsafe {
        let copy = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

/// Where a shortcut leads
const PKEY_LINK_TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };

/// Gives this process every variable the user has, which what it starts gets from it. The server keeps only those it needs itself.
pub fn take_the_users_variables() {
    use windows::Win32::{Security::TOKEN_QUERY, System::Environment::*};
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | windows::Win32::Security::TOKEN_DUPLICATE, &mut token).is_err() {
            return;
        }
        let mut block = std::ptr::null_mut();
        if CreateEnvironmentBlock(&mut block, Some(token), false).is_ok() {
            // Each ends with a zero, and the last one with two
            let mut at = block.cast::<u16>();
            while *at != 0 {
                let line = PCWSTR(at);
                let length = line.len();
                if let Ok(line) = line.to_string()
                    && let Some((name, value)) = line.split_once('=').filter(|(name, _)| !name.is_empty())
                    && (std::env::var_os(name).is_none() || name.eq_ignore_ascii_case("path"))
                {
                    std::env::set_var(name, value);
                }
                at = at.add(length + 1);
            }
            let _ = DestroyEnvironmentBlock(block);
        }
        let _ = CloseHandle(token);
    }
}

/// What a name turned out to mean
enum Means {
    App(App),
    /// A file, a folder, or an address such as ms-settings:bluetooth, which Windows opens with the app for it
    Thing(String),
    /// A program by its file, which can take arguments
    Program(PathBuf),
}

fn plain(name: &str) -> String {
    name.to_lowercase().split(|c: char| !c.is_alphanumeric() && c != '+' && c != '#').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Every app of the Start menu that a name fits. Listing them takes Windows seconds the first time, so the list is kept on disk. It
/// answers by itself only for an app whose whole name was asked for: when a name fits just a part, an app that came since may fit better.
fn apps_called(asked: &str) -> Outcome<Vec<(u32, App)>> {
    /// When this process last began to list them. Held while it does, so whoever asked before that waits for that one list.
    static LISTED: Mutex<i64> = Mutex::new(0);
    let file = STATE.join("apps.json");
    let fitting = |all: Vec<App>| all.into_iter().filter_map(|app| Some((fit(&app.name, asked)?, app))).collect::<Vec<_>>();
    let kept = || -> Vec<App> {
        let saved = read_json(&file).unwrap_or(Value::Null);
        saved.as_array().into_iter().flatten().filter_map(|app| Some(App { name: app[0].as_str()?.into(), id: app[1].as_str()?.into() })).collect()
    };
    let hits = fitting(kept());
    // An app that was removed since is no longer in Windows' own folder of them
    if hits.iter().any(|(fit, app)| *fit == 0 && app.exists()) {
        return Ok(hits);
    }
    let asked_at = now_ms();
    let late = || fail("EXPIRED", "Windows took too long to list the apps. Nothing was opened.");
    let mut listed = loop {
        match LISTED.try_lock() {
            Ok(listed) => break listed,
            Err(_) if time_left() > 1000 => pause(50),
            Err(_) => return Err(late()),
        }
    };
    // One begun before this was asked can lack an app that has just been installed
    if *listed < asked_at {
        let began = now_ms();
        let all = bounded("Listing the apps", at_most(40_000, "Nothing was opened.")?.saturating_sub(700).max(1), list_apps).map_err(|error| if error.code == "TIMEOUT" { late() } else { error })?;
        let _ = keep_json(&file, &all.iter().map(|app| json!([app.name, app.id])).collect());
        *listed = began;
    }
    Ok(fitting(kept()))
}
fn list_apps() -> Outcome<Vec<App>> {
    unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(&HSTRING::from("shell:AppsFolder"), None)?;
        let all: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut found = Vec::new();
        loop {
            let mut next = [None];
            let mut count = 0;
            if all.Next(&mut next, Some(&mut count)).is_err() || count == 0 {
                return Ok(found);
            }
            let Some(item) = next[0].take() else { continue };
            let (Some(name), Some(id)) = (taken(item.GetDisplayName(SIGDN_NORMALDISPLAY)), taken(item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING))) else { continue };
            found.push(App { name, id });
        }
    }
}
/// How well a name fits what was asked for, the lower the better. None when it does not.
fn fit(name: &str, asked: &str) -> Option<u32> {
    let (name, asked) = (plain(name), plain(asked));
    if name == asked {
        return Some(0);
    }
    let has = |word: &str| name.split(' ').any(|w| w == word);
    if name.starts_with(&format!("{asked} ")) {
        return Some(1);
    }
    if !asked.is_empty() && asked.split(' ').all(has) {
        return Some(2);
    }
    // vscode for Visual Studio Code, and the like
    let short: String = name.split(' ').filter_map(|w| w.chars().next()).collect();
    let joined = |s: &str| s.replace(' ', "");
    if joined(&name) == joined(&asked) || (asked.len() > 2 && short == joined(&asked)) {
        return Some(3);
    }
    None
}
fn means(asked: &str) -> Outcome<Means> {
    let asked = asked.trim().trim_matches('"');
    let path = Path::new(asked);
    if path.is_absolute() {
        let owned = path.to_path_buf();
        let kind = bounded("Looking for the file", 4000, move || Ok((owned.exists(), owned.is_file())))?;
        let program = path.extension().is_some_and(|e| ["exe", "com", "bat", "cmd"].iter().any(|k| e.eq_ignore_ascii_case(k)));
        return match kind {
            (false, _) => Err(fail("BAD_PATH", format!("There is no '{asked}'. Nothing was opened."))),
            (true, true) if program => Ok(Means::Program(path.to_path_buf())),
            _ => Ok(Means::Thing(asked.into())),
        };
    }
    // An address has its scheme first, and one letter there would be a drive
    if asked.split_once(':').is_some_and(|(scheme, _)| scheme.len() > 1 && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))) {
        return Ok(Means::Thing(asked.into()));
    }
    let wanted = plain(asked);
    if let Some((address, _)) = PLACES.iter().find(|(_, names)| names.contains(&wanted)) {
        return Ok(Means::Thing(address.clone()));
    }
    let mut hits = apps_called(asked)?;
    hits.sort_by_key(|(fit, app)| (*fit, app.name.len()));
    if let Some((best, _)) = hits.first().cloned() {
        let mut same: Vec<App> = hits.iter().filter(|(fit, _)| *fit == best).map(|(_, app)| app.clone()).collect();
        same.dedup_by(|a, b| a.id == b.id);
        // A name that is there in full is meant, whatever else has it as a part
        if same.len() == 1 || best == 0 {
            return Ok(Means::App(same.swap_remove(0)));
        }
        let names: Vec<String> = same.iter().take(10).map(|a| a.name.clone()).collect();
        return Err(fail("SEVERAL_APPS", "Nothing was opened.").with("apps", json!(names)));
    }
    if let Some(program) = by_program_name(asked) {
        return Ok(Means::Program(program));
    }
    // A page can also be named with the word settings before or after it
    let page = wanted.replace("settings", "").replace("setting", "");
    if let Some((address, _)) = PLACES.iter().find(|(_, names)| names.contains(&page.trim().to_string())) {
        return Ok(Means::Thing(address.clone()));
    }
    Err(fail("APP_NOT_FOUND", format!("No app, file or part of Windows is called '{asked}'. Nothing was opened.")))
}
/// A program by the name of its file, as wt or notepad.exe
fn by_program_name(name: &str) -> Option<PathBuf> {
    let stem = name.strip_suffix(".exe").unwrap_or(name);
    if stem.contains(['\\', '/', ' ']) {
        return None;
    }
    let mut buffer = vec![0u16; 1024];
    let mut length = buffer.len() as u32;
    let found = unsafe { AssocQueryStringW(ASSOCF_INIT_BYEXENAME, ASSOCSTR_EXECUTABLE, &HSTRING::from(format!("{stem}.exe")), PCWSTR::null(), Some(PWSTR(buffer.as_mut_ptr())), &mut length) };
    let registered = found.is_ok().then(|| PathBuf::from(String::from_utf16_lossy(&buffer[..(length as usize).saturating_sub(1)]))).filter(|p| p.is_absolute() && p.exists());
    registered.or_else(|| sys::find_on_path(stem))
}

/// The app Windows opens an address with, such as Settings for ms-settings:bluetooth
fn app_for(address: &str) -> Option<App> {
    let (scheme, _) = address.split_once(':').filter(|(scheme, _)| scheme.len() > 1 && *scheme != "shell")?;
    let mut buffer = vec![0u16; 1024];
    let mut length = buffer.len() as u32;
    unsafe { AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_APPID, &HSTRING::from(scheme), PCWSTR::null(), Some(PWSTR(buffer.as_mut_ptr())), &mut length) }.ok().ok()?;
    let id = String::from_utf16_lossy(&buffer[..(length as usize).saturating_sub(1)]);
    (!id.is_empty()).then(|| App { name: scheme.into(), id })
}

// ---------- its window ----------

/// The app a window belongs to, as Windows names it: the window's own name for it, or its process's
fn app_id_of(win: Win) -> Option<String> {
    unsafe {
        if let Ok(store) = SHGetPropertyStoreForWindow::<IPropertyStore>(win.h())
            && let Ok(value) = store.GetValue(&PKEY_AppUserModel_ID)
        {
            let id = value.to_string();
            if !id.is_empty() {
                return Some(id);
            }
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, win.app_pid()).ok()?;
        let mut buffer = [0u16; 256];
        let mut length = buffer.len() as u32;
        let named = windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId(process, &mut length, Some(PWSTR(buffer.as_mut_ptr())));
        let _ = CloseHandle(process);
        (named == ERROR_SUCCESS).then(|| String::from_utf16_lossy(&buffer[..(length as usize).saturating_sub(1)]))
    }
}
fn is_of(win: Win, app: &App, program: Option<&PathBuf>) -> bool {
    if app_id_of(win).is_some_and(|id| id.eq_ignore_ascii_case(&app.id)) {
        return true;
    }
    program.is_some_and(|program| program_file(win.app_pid()).is_some_and(|running| same_path(&running, program)) && !is_host(program))
}
/// Programs that show many different things, so one of their windows says nothing about which
fn is_host(program: &Path) -> bool {
    let name = program.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    ["explorer", "cmd", "powershell", "pwsh", "rundll32", "mmc", "control", "msedge", "chrome", "javaw", "java", "python", "pythonw", "wscript", "cscript", "conhost", "electron"].contains(&name.as_str())
}

/// Whether a process was started by another, directly or through others
fn descends(pid: u32, from: u32) -> bool {
    let mut at = pid;
    for _ in 0..6 {
        if at == from {
            return true;
        }
        let Some(parent) = sys::started_by(at, "helper.log") else { return false };
        at = parent;
    }
    false
}

fn turn_of(name: String) -> Arc<Mutex<()>> {
    static TURNS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = LazyLock::new(Mutex::default);
    let mut all = lock(&TURNS);
    all.retain(|_, turn| Arc::strong_count(turn) > 1);
    all.entry(name.to_lowercase()).or_default().clone()
}
/// How many things are being opened now
struct Opening;
static OPENING: AtomicU32 = AtomicU32::new(0);
impl Opening {
    fn begin() -> Opening {
        OPENING.fetch_add(1, SeqCst);
        Opening
    }
}
impl Drop for Opening {
    fn drop(&mut self) {
        OPENING.fetch_sub(1, SeqCst);
    }
}

/// `open.start`: starts what a name means and finds its window. The window goes behind the one in front, which keeps the front.
pub fn handle(_: &str, p: &Value) -> Outcome {
    let asked = p["name"].as_str().unwrap_or("");
    let arguments: Vec<String> = p["arguments"].as_array().into_iter().flatten().filter_map(|a| Some(a.as_str()?.to_string())).collect();
    let meant = means(asked)?;
    // Two agents who open one program at the same moment would each see the other's window appear, so they take turns
    let turn = turn_of(match &meant {
        Means::App(app) => app.id.clone(),
        Means::Thing(thing) => app_for(thing).map_or(thing.clone(), |app| app.id),
        Means::Program(program) => program.to_string_lossy().into_owned(),
    });
    let _turn = loop {
        match turn.try_lock() {
            Ok(turn) => break turn,
            Err(std::sync::TryLockError::Poisoned(turn)) => break turn.into_inner(),
            Err(_) if time_left() > 2000 => pause(50),
            Err(_) => return Err(fail("EXPIRED", "Another agent was opening the same app the whole time. Nothing was opened.")),
        }
    };
    let _opening = Opening::begin();
    let own_program = if let Means::App(app) = &meant { app.program() } else { None };
    let front = Win::foreground();
    let known = |win: &Win| crate::server::is_open_window(*win);
    if let (Means::App(app), true, false) = (&meant, arguments.is_empty() && p["folder"].is_null(), p["new_window"] == true)
        && let Some(open) = Win::all().into_iter().filter(known).find(|w| w.owner().is_none() && is_of(*w, app, own_program.as_ref()))
    {
        return Ok(json!({ "hwnd": open.0, "already": true, "app": app.name }));
    }
    let before: HashMap<Win, String> = Win::all().into_iter().filter(known).map(|w| (w, w.text())).collect();
    let began = now_ms();
    acting("Nothing was opened.")?;
    let pid = start(&meant, own_program.as_deref(), &arguments, p["folder"].as_str()).inspect_err(|_| not_acted())?;

    // The window that opened because of this. Its process says so, or its app, or that it names the file. Failing those it is the only
    // new one after a while.
    let file = match &meant {
        Means::Thing(thing) => Path::new(thing).file_stem().map(|s| s.to_string_lossy().to_lowercase()).filter(|s| s.len() > 1),
        _ => None,
    };
    let by = match &meant {
        Means::Thing(thing) => app_for(thing),
        _ => None,
    };
    let limit = at_most(p["wait"].as_i64().unwrap_or(15_000), "")?.saturating_sub(700);
    let mut first_alone = None;
    let found = loop {
        let fresh: Vec<Win> = Win::all().into_iter().filter(known).filter(|w| before.get(w).is_none_or(|title| *title != w.text())).collect();
        let new: Vec<Win> = fresh.iter().copied().filter(|w| !before.contains_key(w)).collect();
        let sure = |w: &&Win| {
            let own = w.app_pid();
            pid.is_some_and(|pid| own == pid || descends(own, pid))
                || matches!(&meant, Means::App(app) if is_of(**w, app, own_program.as_ref()))
                || by.as_ref().is_some_and(|app| is_of(**w, app, None))
                || matches!(&meant, Means::Program(program) if program_file(own).is_some_and(|running| same_path(&running, program)))
                || file.as_ref().is_some_and(|file| w.text().to_lowercase().contains(file))
        };
        if let Some(win) = new.iter().find(sure).or_else(|| fresh.iter().find(|w| file.as_ref().is_some_and(|file| w.text().to_lowercase().contains(file)))) {
            break Some((*win, true));
        }
        // It can be in a window that was open already, which went to the page or the file asked for
        if new.is_empty() && now_ms() - began > 1800 {
            let shows = |w: &&Win| by.as_ref().is_some_and(|app| is_of(**w, app, None)) || file.as_ref().is_some_and(|file| w.text().to_lowercase().contains(file));
            if let Some(win) = Win::all().iter().filter(|w| before.contains_key(w)).find(shows) {
                break Some((*win, true));
            }
        }
        // A new window that nothing ties to this can belong to whatever else is being opened
        if let ([only], 1) = (&new[..], OPENING.load(SeqCst)) {
            let only = *only;
            let since = *first_alone.get_or_insert(now_ms());
            // Something else can open a window at the same moment, so this one gets time to be told apart
            if now_ms() - since > 2500 {
                break Some((only, false));
            }
        } else {
            first_alone = None;
        }
        if now_ms() - began > limit {
            break None;
        }
        pause(60);
    };
    let Some((win, sure)) = found else {
        // A thing that was open already can come forward without a new window
        let now = Win::foreground();
        if now != front && known(&now) && !matches!(meant, Means::App(_)) {
            return Ok(json!({ "hwnd": now.0, "already": before.contains_key(&now), "sure": false }));
        }
        return Err(fail("NO_WINDOW", "It was started, and no window of it showed in time."));
    };
    behind(win, front);
    // The first title is often a placeholder while the app loads
    let end = now_ms() + 1200.min(time_left() - 300);
    let empty_frame = || win.class() == "ApplicationFrameWindow" && win.app_pid() == win.pid();
    while win.exists() && (win.text().is_empty() || !win.visible() || empty_frame()) && now_ms() < end {
        pause(50);
    }
    if sure && !before.contains_key(&win) {
        onto_a_display(win);
    }
    Ok(json!({ "hwnd": win.0, "already": before.contains_key(&win), "sure": sure }))
}

/// Brings a window that has opened outside every display into the middle of the main one. An app that keeps the place where it was closed can
/// open there, for example when that was while its window was minimized, and then nobody finds it.
fn onto_a_display(win: Win) {
    let displays = crate::win::displays();
    let [x, y, w, h] = win.seen_rect();
    let shows = displays.iter().any(|d| x < d.rect[0] + d.rect[2] && x + w > d.rect[0] && y < d.rect[1] + d.rect[3] && y + h > d.rect[1]);
    // Easy Browser Use keeps windows of Chrome out of sight on purpose
    if shows || win.minimized() || !win.visible() || win.is_chrome() {
        return;
    }
    if let Some(main) = displays.iter().find(|d| d.main).or(displays.first()) {
        let [left, top, wide, high] = main.work;
        let _ = unsafe { SetWindowPos(win.h(), None, left + (wide - w).max(0) / 2, top + (high - h).max(0) / 2, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS) };
        stage::trace(&format!("{} opened at {x},{y}, outside every display, and was brought onto the main one", win.0));
    }
}

/// Gives the front back to the window that had it and lays the new one right behind it, unless somebody chooses the new one. An app can
/// bring its window forward some seconds after it shows, so the watch goes on after this has returned.
fn behind(win: Win, front: Win) {
    let now = Win::foreground();
    // Somebody can have gone elsewhere while the app was loading
    let home = if now.is_none() || now.root() == win.root() || now.app_pid() == win.app_pid() { front } else { now };
    if home.is_none() || !home.exists() || home.root() == win.root() || home.minimized() {
        return;
    }
    stage::mind_new(win, home);
    let end = now_ms() + 700;
    while now_ms() < end {
        let over = Win::all().into_iter().find(|w| *w == win || *w == home) == Some(win);
        if over && Win::foreground().root() == home.root() {
            let _ = unsafe { SetWindowPos(win.h(), Some(home.h()), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
        }
        pause(20);
    }
}

fn start(meant: &Means, own_program: Option<&Path>, arguments: &[String], folder: Option<&str>) -> Outcome<Option<u32>> {
    let line = arguments.iter().map(|a| quoted(a)).collect::<Vec<_>>().join(" ");
    match meant {
        Means::App(app) if app.id.contains('!') => unsafe {
            let line = match folder {
                Some(folder) if app.id.starts_with("Microsoft.WindowsTerminal") => in_terminal(folder, arguments),
                Some(_) => return Err(fail("INVALID_ARGUMENT", format!("Windows lets nobody choose the folder {} starts in. Nothing was opened. Leave folder out.", app.name))),
                None => line,
            };
            let manager: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
            let pid = manager.ActivateApplication(&HSTRING::from(&app.id), &HSTRING::from(&line), AO_NOERRORUI).map_err(|error| fail("NOT_STARTED", format!("Windows did not start {} ({}).", app.name, error.message())))?;
            Ok(Some(pid))
        },
        // With arguments a classic app is started by its program, since its entry in the Start menu takes none
        Means::App(_) if !arguments.is_empty() && own_program.is_some() => execute(&own_program.unwrap_or(Path::new("")).to_string_lossy(), &line, folder),
        Means::App(app) => execute(&format!(r"shell:AppsFolder\{}", app.id), &line, folder),
        Means::Thing(thing) => execute(thing, &line, folder),
        Means::Program(program) => execute(&program.to_string_lossy(), &line, folder),
    }
}
/// Terminal takes its folder as an argument of its own, after the one that names the window
fn in_terminal(folder: &str, arguments: &[String]) -> String {
    let at = if arguments.first().is_some_and(|a| a == "-w" || a == "--window") { 2.min(arguments.len()) } else { 0 };
    let has = arguments.iter().any(|a| a == "-d" || a == "--startingDirectory");
    // A backslash at the end would keep its quotation mark from ending it
    let own = if has { vec![] } else { vec!["-d".to_string(), folder.trim_end_matches('\\').to_string() + if folder.trim_end_matches('\\').ends_with(':') { "/" } else { "" }] };
    arguments[..at].iter().chain(&own).chain(&arguments[at..]).map(|a| quoted(a)).collect::<Vec<_>>().join(" ")
}
/// An argument as Windows programs read it back from a command line
fn quoted(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '"']) {
        return argument.into();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in argument.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.push_str(&"\\".repeat(slashes));
    out.push('"');
    out
}
fn execute(what: &str, line: &str, folder: Option<&str>) -> Outcome<Option<u32>> {
    // Without a folder it starts in the user's own, as it would from the desktop
    let folder = folder.map_or_else(home, PathBuf::from);
    let (what_w, line_w, folder_w) = (wide(what), wide(line), wide(&folder));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpFile: PCWSTR(what_w.as_ptr()),
        lpParameters: if line.is_empty() { PCWSTR::null() } else { PCWSTR(line_w.as_ptr()) },
        lpDirectory: PCWSTR(folder_w.as_ptr()),
        nShow: SW_SHOWNOACTIVATE.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }.map_err(|error| fail("NOT_STARTED", format!("Windows did not open it ({}).", error.message())))?;
    if info.hProcess.is_invalid() {
        return Ok(None);
    }
    let pid = unsafe { GetProcessId(info.hProcess) };
    let _ = unsafe { CloseHandle(info.hProcess) };
    Ok(Some(pid).filter(|pid| *pid != 0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn names_fit_as_people_say_them() {
        assert_eq!(fit("Notepad", "notepad"), Some(0));
        assert_eq!(fit("Visual Studio Code", "vsc"), Some(3));
        assert_eq!(fit("Visual Studio Code", "visual studio code"), Some(0));
        assert_eq!(fit("Phone Link", "phonelink"), Some(3));
        assert_eq!(fit("KiCad 9.0", "kicad"), Some(1));
        assert_eq!(fit("Snipping Tool", "paint"), None);
        assert_eq!(fit("Paint 3D", "print"), None);
    }

    #[test]
    fn arguments_come_back_as_they_were() {
        for (argument, line) in [("a", "a"), ("a b", "\"a b\""), (r"C:\x y\", r#""C:\x y\\""#), (r#"say "hi""#, r#""say \"hi\"""#), ("", "\"\""), (r"C:\x\", r"C:\x\")] {
            assert_eq!(quoted(argument), line);
        }
    }

    #[test]
    fn terminal_gets_its_folder_where_it_reads_it() {
        let line = |folder: &str, all: &[&str]| in_terminal(folder, &all.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        assert_eq!(line(r"C:\my work", &[]), r#"-d "C:\my work""#);
        assert_eq!(line(r"C:\my work\", &["cmd", "/k"]), r#"-d "C:\my work" cmd /k"#);
        assert_eq!(line(r"D:\", &["-w", "new"]), "-w new -d D:/");
        assert_eq!(line(r"C:\a", &["-d", r"C:\b"]), r"-d C:\b");
    }

    #[test]
    fn each_place_is_named_once_and_in_plain_words() {
        let mut seen = HashSet::new();
        for (address, names) in PLACES.iter() {
            assert!(address.contains(':') && !names.is_empty(), "{address}");
            for name in names {
                assert!(seen.insert(name.clone()), "{name} is there twice");
                assert_eq!(plain(name), *name);
            }
        }
    }
}
