//! The tools that read a window and act in it: which window and control a call means, the helper's request for it, the real mouse and
//! keyboard where no other way reaches, and what the agent hears.
use super::{Answer, Server, ToolError, Window, reading, refs::Refs};
use crate::{ipc::*, text};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::HashMap};

/// Characters of a window an agent gets at once
const CHARS: usize = 12_000;
/// Reads that go on, kept for the agents that may ask
const KEPT_READS: usize = 40;
const READ_MS: i64 = 20_000;
const ACT_MS: i64 = 20_000;
/// Between two looks of a wait
const LOOK_EVERY_MS: i64 = 350;
/// A wait ends this long before its call would
const WAIT_MS: i64 = 50_000;

/// The rest of a read that was cut
struct Rest {
    name: String,
    window: u64,
    lines: Vec<String>,
}
/// A wait that is not over yet
struct Watch {
    name: String,
    args: Value,
    title: Option<String>,
    lines: Option<Vec<String>>,
}
/// The last picture an agent took of a window
struct Picture {
    /// How the window stood then: minimized or not, and its place
    stood: (bool, [i32; 4]),
    /// The part of the screen in the picture, which for a minimized window is where it comes back to
    shows: [i32; 4],
    /// How many pixels of the screen one of the picture stands for
    scale: f64,
}
fn stands_at(window: &Window) -> (bool, [i32; 4]) {
    (window.win.minimized(), window.win.home_rect())
}
/// Where an agent points now, and the windows that opened by it, such as a menu. The front helper keeps the pointer there for some
/// seconds, so this can be over without a word of it here.
struct Pointed {
    window: Window,
    opened: Vec<super::windows::Win>,
}
#[derive(Default)]
pub struct Reading {
    pointed: RefCell<Option<Pointed>>,
    refs: RefCell<Refs>,
    rests: RefCell<Vec<Rest>>,
    watches: RefCell<Vec<Watch>>,
    /// By agent and window, since each agent names points in its own pictures
    pictures: RefCell<HashMap<(String, u64), Picture>>,
}
impl Reading {
    /// Lets go of the references and pictures of windows that are gone
    pub fn keep_only(&self, there: impl Fn(u64) -> bool) {
        self.refs.borrow_mut().keep_only(&there);
        self.pictures.borrow_mut().retain(|(_, window), _| there(*window));
    }
    /// Goes on after the last number that an earlier server gave
    pub fn after(last: u64) -> Reading {
        Reading { refs: RefCell::new(Refs::after(last)), ..Reading::default() }
    }
    /// The last number given, for a reference, the rest of a read or a wait
    pub fn last(&self) -> u64 {
        self.refs.borrow().last()
    }
    fn count(&self) -> u64 {
        self.refs.borrow_mut().number()
    }
    /// Remembers what a picture showed, so that a click can name a point in it. `shows` is the part of the screen in the picture.
    pub fn pictured(&self, session: &str, window: &Window, shows: [i32; 4], scale: f64) {
        let mut pictures = self.pictures.borrow_mut();
        if pictures.len() > 2000 {
            pictures.clear();
        }
        pictures.insert((session.into(), window.id), Picture { stood: stands_at(window), shows, scale });
    }
}

/// What a call means: a window, and a control in it when one is named
struct Target {
    window: Window,
    control: Option<(String, Value)>,
}

/// Whether a title says now that something was saved or is unsaved, and nothing else in it changed. Other changes come by themselves.
fn unsaved_mark_moved(was: &str, now: &str) -> bool {
    let bare = |title: &str| title.trim_matches(|sign: char| matches!(sign, '*' | '●' | '•') || sign.is_whitespace()).to_string();
    was != now && bare(was) == bare(now)
}

/// The one place that says whether an action is done. Only the thing acted on can show that: the control or whatever took the keys changed,
/// a window opened or closed, or what was typed stands somewhere it did not before. A change elsewhere can have come by itself, such as a
/// clock, so it is told as seen nearby and proves nothing. A click that is known to have reached its control is done once, whatever it did.
/// A `drag` can be taken and still end nowhere, so what was dragged has to show it.
fn judge(op: &str, typed: &str, text: bool, right: bool, elsewhere: bool, answer: &mut Value) {
    let some = |seen: &Value| seen.as_array().is_some_and(|seen| !seen.is_empty());
    let yes = |key: &str| answer[key] == true;
    let around = ["changed", "new", "gone"].iter().any(|key| some(&answer["around"][*key]));
    let keys = op == "ui.keys";
    let yes_own = yes("own");
    let own = yes("changed") || yes("gone") || yes("own") || (yes("focusMoved") && !text) || yes("already") || yes("copied") || yes("menuClosed") || yes("asAsked") || elsewhere;
    let menu = right && answer["around"]["new"].as_array().into_iter().flatten().any(|seen| matches!(seen["kind"].as_str(), Some("menu" | "menuitem")));
    let shows = menu || (keys && stands_now(&answer["around"], typed));
    let sign = own || shows || some(&answer["opened"]) || some(&answer["shown"]);
    let unsure = answer["state"] == "unsure";
    // Whether an app has taken real input cannot always be asked. A sign answers that.
    let unasked = unsure && answer["input"]["taken"] == false && answer["input"]["steps"] == answer["input"]["of"];
    if unasked && sign {
        (answer["state"], answer["why"]) = (json!("done"), Value::Null);
    } else if !unsure && !sign && !answer["asAsked"].is_boolean() && answer["secret"] != true && (keys || op == "drag" || answer["delivered"] == false) {
        (answer["state"], answer["noSign"]) = (json!("unsure"), json!(true));
    }
    if yes_own {
        answer["changed"] = json!(true);
    }
    // What could not be looked at is not known to be done, unless the control itself shows it
    if answer["unseen"] == true {
        if sign {
            answer["unseen"] = Value::Null;
        } else if answer["state"] == "done" {
            answer["state"] = json!("unsure");
        }
    }
    // A part of a text is no text that arrived, whatever else shows
    if answer["arrived"].is_array() {
        (answer["state"], answer["noSign"]) = (json!("unsure"), Value::Null);
    }
    // A look that was cut can have missed what changed, so it is no word that nothing did
    if answer["around"].as_object_mut().is_some_and(|seen| seen.remove("cut").is_some()) && !around && !sign {
        answer["cut"] = json!(true);
    }
    // What changed elsewhere is only the outcome when it shows what was typed or the menu that was asked for
    if around && !shows {
        answer["nearby"] = json!(if sign { "also" } else { "only" });
    }
}
/// Whether everything that was typed stands in something that changed, where it did not stand before
fn stands_now(around: &Value, typed: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for letter in text.chars() {
            match all.last_mut() {
                Some(word) if letter.is_alphanumeric() && word.chars().all(char::is_alphanumeric) => word.push(letter),
                _ if letter.is_whitespace() => all.push(String::new()),
                _ => all.push(letter.to_string()),
            }
        }
        all.into_iter().filter(|word| !word.is_empty()).map(|word| word.to_lowercase()).collect()
    };
    let typed = words(typed);
    let (mut now, mut was) = (Vec::new(), Vec::new());
    for seen in ["changed", "new"].iter().flat_map(|key| around[*key].as_array().into_iter().flatten()) {
        for key in ["name", "value", "newText"] {
            now.extend(words(seen[key].as_str().unwrap_or("")));
        }
        was.extend(words(seen["was"].as_str().unwrap_or("")));
    }
    let count = |all: &[String], word: &String| all.iter().filter(|one| *one == word).count();
    !typed.is_empty() && typed.iter().all(|word| count(&now, word) > count(&was, word))
}

/// Whether real input reached what was meant: the pointer was over it when the button went down, the app has taken it, and nobody clicked or
/// moved the pointer before the button came up again. Otherwise it can have come up somewhere else, and the app saw no click.
fn delivered(input: &Value) -> bool {
    input["taken"] == true && input["disturbed"] != true
}

/// The windows of an app that show now, its menus and tips among them
fn app_windows(window: &Window) -> Vec<super::windows::Win> {
    let app = window.win.app_pid();
    super::windows::Win::all().into_iter().filter(|w| w.visible() && w.app_pid() == app && w.class() != "SysShadow").collect()
}

fn bad(what: impl Into<String>) -> ToolError {
    ToolError::new("INVALID_ARGUMENT", what)
}
fn number(args: &Value, key: &str) -> Option<i64> {
    args[key].as_i64()
}

impl Server {
    fn give(&self, window: &Window, record: &Value) -> String {
        self.reading.refs.borrow_mut().give(window.id, record)
    }

    /// The window and control behind `window` and `ref`
    fn target(&self, args: &Value) -> Result<Target, ToolError> {
        let named = args["window"].as_str().map(|name| self.windows.named(name)).transpose()?;
        let Some(reference) = args["ref"].as_str() else {
            let window = named.ok_or_else(|| bad("Name a window from list_windows, or a ref."))?;
            return Ok(Target { window, control: None });
        };
        let (id, record) = self.reading.refs.borrow_mut().find(reference).ok_or_else(|| ToolError::new("REF_NOT_FOUND", format!("There is no {reference}.")))?;
        let window = self.windows.named(&format!("w{id}"))?;
        if let Some(other) = named.filter(|other| other.id != id) {
            return Err(bad(format!("{reference} is in w{id}, not in {}.", other.name())));
        }
        Ok(Target { window, control: Some((reference.to_string(), record)) })
    }

    /// The window a call names, and the record of the control in it
    pub fn window_and_control(&self, args: &Value) -> Result<(Window, Value), ToolError> {
        let target = self.target(args)?;
        Ok((target.window, target.control.map_or(Value::Null, |(_, record)| record)))
    }

    /// The same, where a control can also be named by its words
    async fn aimed(&self, args: &Value) -> Result<Target, ToolError> {
        let mut target = self.target(args)?;
        if target.control.is_none()
            && let Some(words) = args["text"].as_str().filter(|_| args["key"].is_null())
        {
            let mut read = self.read(&target.window, None).await?;
            // A page that is not drawn can miss the very control. The window comes to the front for the action anyway, and so it does to
            // find the control.
            if read["undrawn"] == true && reading::named(read["nodes"].as_array().map_or(&[], Vec::as_slice), words).len() != 1 {
                read = self.read_in_front(&target.window).await?;
            }
            let nodes = read["nodes"].as_array().cloned().unwrap_or_default();
            let name = target.window.name();
            let listed = |found: &[usize]| found.iter().take(8).map(|at| format!("[{}] {}", self.give(&target.window, &nodes[*at]), reading::label(&nodes[*at], ""))).collect::<Vec<_>>().join(", ");
            let one = match reading::named(&nodes, words).as_slice() {
                // A second one can stand in a part that was not read
                [one] if read["complete"] != true => return Err(ToolError::new("READ_INCOMPLETE", format!("One that fits is {}.", listed(&[*one])))),
                [one] => &nodes[*one],
                // A long list may not have made that row yet
                [] => match self.unmade_row(&target.window, &nodes, words).await {
                    None if let Some(shown) = self.shown_by_pointing(&target.window, words).await => return Ok(shown),
                    Some(row) => {
                        target.control = Some((self.give(&target.window, &row), row));
                        return Ok(target);
                    }
                    None => {
                        let close = listed(&reading::find(&nodes, words));
                        let close = if close.is_empty() { String::new() } else { format!(" Close to it: {close}.") };
                        return Err(ToolError::new("ELEMENT_NOT_FOUND", format!("Nothing in {name} is called \"{words}\".{close}")));
                    }
                },
                several => return Err(ToolError::new("SEVERAL_FOUND", format!("\"{words}\" fits {}.", listed(several)))),
            };
            target.control = Some((self.give(&target.window, one), one.clone()));
        }
        Ok(target)
    }

    /// A control by its words in what opened when an agent pointed at something in this window
    async fn shown_by_pointing(&self, window: &Window, words: &str) -> Option<Target> {
        for win in self.opened_by_pointing(window) {
            let shown = self.windows.of(win);
            let Ok(read) = self.read(&shown, None).await else { continue };
            let nodes = read["nodes"].as_array().cloned().unwrap_or_default();
            if let [one] = reading::named(&nodes, words).as_slice() {
                let control = Some((self.give(&shown, &nodes[*one]), nodes[*one].clone()));
                return Some(Target { window: shown, control });
            }
        }
        None
    }
    fn opened_by_pointing(&self, window: &Window) -> Vec<super::windows::Win> {
        let pointed = self.reading.pointed.borrow();
        pointed.as_ref().filter(|now| now.window.id == window.id).map_or(Vec::new(), |now| now.opened.iter().copied().filter(|w| w.exists() && w.visible()).collect())
    }
    /// Whether an agent points at something in this window, or in what that opened. A look at it keeps the pointer there longer.
    fn pointed_at(&self, window: &Window) -> Option<Window> {
        let pointed = self.reading.pointed.borrow();
        pointed.as_ref().filter(|now| now.window.id == window.id || now.opened.contains(&window.win)).map(|now| now.window.clone())
    }
    pub async fn still_pointing(&self, window: &Window) {
        if let Some(at) = self.pointed_at(window)
            && self.front_helper(&at).await.request("front.keep", json!({}), READ_MS).await.is_ok_and(|now| now["pointing"] != true)
        {
            self.reading.pointed.borrow_mut().take();
        }
    }

    /// A row by its exact name in a list that makes its rows as it is scrolled. The list scrolls to it.
    async fn unmade_row(&self, window: &Window, nodes: &[Value], name: &str) -> Option<Value> {
        if !nodes.iter().any(|n| n["more"] == true) {
            return None;
        }
        let answer = self.helper_of(window).request("ui.row", json!({ "hwnd": window.win.0, "name": name.trim() }), READ_MS).await.ok()?;
        answer["row"].is_object().then(|| answer["row"].clone())
    }

    async fn read(&self, window: &Window, scope: Option<&Value>) -> Answer {
        self.still_pointing(window).await;
        let mut params = json!({ "hwnd": window.win.0, "max": 8000 });
        if let Some(scope) = scope {
            params["scope"] = scope.clone();
        }
        self.helper_of(window).request("ui.read", params, READ_MS).await.map_err(|mut error| {
            // Nothing is done by reading, whatever kept it from ending
            if error.code == "TIMEOUT" {
                (error.code, error.detail) = ("APP_NOT_RESPONDING".into(), "It took too long to read.".into());
            }
            self.explained(window, None, error)
        })
    }

    /// The same while the window is in front for a moment
    async fn read_in_front(&self, window: &Window) -> Answer {
        let _turn = window.turn().await?;
        let steps = json!([{ "act": "ui.read", "params": { "hwnd": window.win.0, "max": 8000 } }]);
        self.front_helper(window).await.request("front.input", json!({ "hwnd": window.win.0, "steps": steps }), READ_MS).await.map_err(|error| self.explained(window, None, error))
    }

    /// An error of the helper in terms of the reference the agent used
    fn explained(&self, window: &Window, control: Option<&(String, Value)>, mut error: ToolError) -> ToolError {
        if error.code == "ELEMENT_STALE"
            && let Some((reference, record)) = control
        {
            let was = format!("{reference} was {}", reading::label(record, ""));
            let now = &error.data["now"];
            error.detail = if now.is_object() {
                format!("{was}. In its place is now [{}] {}{}.", self.give(window, now), reading::label(now, ""), now["row"].as_str().filter(|row| !row.is_empty()).map(|row| format!(" in \"{row}\"")).unwrap_or_default())
            } else {
                let like = &error.data["like"];
                let like = if like.is_object() { format!(" One that looks the same is [{}] {}.", self.give(window, like), reading::label(like, "")) } else { String::new() };
                format!("{was}. {}{like}", error.detail)
            };
        } else if let Some((reference, record)) = control {
            error.detail = format!("{reference} is {}. {}", reading::label(record, ""), error.detail);
        }
        // A message that opened during the act, such as when a field was left
        let over = if error.code == "WINDOW_BLOCKED" { self.over(window) } else { Value::Null };
        if over.is_object() {
            error.detail = format!("{} It is {} {}.", error.detail.trim_end(), over["window"].as_str().unwrap_or(""), over["title"]);
        }
        if let Some(offered) = error.data["offered"].as_array().filter(|o| !o.is_empty()) {
            error.detail = format!("{} It offers {}.", error.detail, offered.iter().map(Value::to_string).collect::<Vec<_>>().join(", "));
        }
        error
    }

    fn head(&self, window: &Window) -> Value {
        json!({ "window": window.name(), "app": window.win.program(), "title": window.win.text() })
    }
    /// The dialog that keeps a window from taking anything else
    fn over(&self, window: &Window) -> Value {
        if !window.exists() || window.win.enabled() {
            return Value::Null;
        }
        let dialog = self.windows.open().into_iter().find(|w| w.win != window.win && w.win.enabled() && w.win.root() == window.win.root());
        dialog.map_or(Value::Null, |w| json!({ "window": w.name(), "title": w.win.text() }))
    }

    // ---------- reading ----------

    pub async fn read_window(&self, args: &Value) -> Answer {
        let most = number(args, "max_chars").unwrap_or(CHARS as i64).clamp(200, 200_000) as usize;
        if let Some(name) = args["more"].as_str() {
            let at = self.reading.rests.borrow().iter().position(|r| r.name == name);
            let rest = at.map(|at| self.reading.rests.borrow_mut().remove(at)).ok_or_else(|| ToolError::new("READ_NOT_FOUND", format!("There is no rest called {name}.")))?;
            let window = self.windows.named(&format!("w{}", rest.window))?;
            return Ok(self.page(&window, rest.lines, most));
        }
        let target = self.target(args)?;
        let scope = target.control.as_ref().map(|(_, record)| record);
        let read = self.read(&target.window, scope).await.map_err(|error| self.explained(&target.window, target.control.as_ref(), error))?;
        let nodes = read["nodes"].as_array().cloned().unwrap_or_default();
        let lines = reading::lines(&nodes, scope.is_some(), &mut |node| self.give(&target.window, node));
        let mut answer = self.page(&target.window, lines, most);
        if let Some(why) = read["why"].as_str() {
            answer["incomplete"] = json!(why);
        }
        for key in ["undrawn", "onlyFrame"] {
            if read[key] == true {
                answer[key] = json!(true);
            }
        }
        Ok(answer)
    }

    /// As many lines as fit, and a name for the rest
    fn page(&self, window: &Window, mut lines: Vec<String>, most: usize) -> Value {
        let mut length = 0;
        let fit = lines.iter().take_while(|line| { length += line.chars().count() + 1; length <= most }).count();
        let mut answer = self.head(window);
        // One line longer than all there is room for is cut itself
        let (shown, left) = if fit == 0 && !lines.is_empty() {
            let first = lines.remove(0);
            let shown: String = first.chars().take(most).collect();
            lines.insert(0, first.chars().skip(most).collect());
            (vec![shown], lines)
        } else {
            let left = lines.split_off(fit);
            (lines, left)
        };
        answer["text"] = json!(shown.join("\n"));
        answer["over"] = self.over(window);
        if !left.is_empty() {
            let name = format!("m{}", self.reading.count());
            answer["more"] = json!(name);
            answer["left"] = json!(left.len());
            let mut rests = self.reading.rests.borrow_mut();
            rests.push(Rest { name, window: window.id, lines: left });
            let over = rests.len().saturating_sub(KEPT_READS);
            rests.drain(..over);
        }
        answer
    }

    pub async fn find(&self, args: &Value) -> Answer {
        let target = self.target(args)?;
        let query = args["query"].as_str().unwrap_or("");
        let read = self.read(&target.window, target.control.as_ref().map(|(_, record)| record)).await?;
        let nodes = read["nodes"].as_array().cloned().unwrap_or_default();
        let mut nodes = nodes;
        let mut found = reading::find(&nodes, query);
        if found.is_empty()
            && let Some(row) = self.unmade_row(&target.window, &nodes, query).await
        {
            found.push(nodes.len());
            nodes.push(row);
        }
        let lines: Vec<String> = found.iter().take(20).map(|at| {
            let node = &nodes[*at];
            let details = reading::details(node);
            let row = node["row"].as_str().filter(|row| !row.is_empty() && *row != node["name"].as_str().unwrap_or("")).map(|row| format!(" in \"{row}\"")).unwrap_or_default();
            format!("[{}] {}{}{row}", self.give(&target.window, node), reading::label(node, ""), if details.is_empty() { String::new() } else { format!(" ({})", details.join(", ")) })
        }).collect();
        let mut answer = self.head(&target.window);
        answer["query"] = json!(query);
        answer["text"] = json!(lines.join("\n"));
        answer["count"] = json!(found.len());
        for key in ["undrawn", "onlyFrame"] {
            if read[key] == true {
                answer[key] = json!(true);
            }
        }
        if found.is_empty() && nodes.iter().any(|node| node["more"] == true) {
            answer["moreRows"] = json!(true);
        }
        if let Some(why) = read["why"].as_str() {
            answer["incomplete"] = json!(why);
        }
        Ok(answer)
    }

    // ---------- acting ----------

    /// Sends one action to the window's helper, and to the real mouse and keyboard when the helper says that only those can do it.
    /// `real` makes the steps for them from the place of the control.
    ///
    /// The real mouse needs to know where things are, and in a minimized window they are nowhere. Such a window is restored for that,
    /// and minimized again afterward.
    async fn act(&self, session: &str, target: &Target, op: &str, params: Value, asked_real: bool, real: impl Fn(Option<[i64; 2]>) -> Option<Value>) -> Answer {
        let window = &target.window;
        let _turn = window.turn().await?;
        let restored = std::cell::Cell::new(false);
        let pointed = self.pointed_at(window);
        let mut answer = self.act_shown(session, target, op, params, asked_real, real, &restored).await;
        if answer.as_ref().is_ok_and(|answer| !answer["pointing"].is_null()) {
            return answer; // the window goes back once the pointing is over
        }
        // What was refused did nothing, and what the pointing showed is still there for another try
        if let Some(at) = pointed
            && answer.as_ref().map_or_else(|error| error.data["outcomeUnknown"] == true, |_| true)
        {
            self.reading.pointed.borrow_mut().take();
            let _ = self.front_helper(&at).await.request("front.home", json!({}), READ_MS).await;
        }
        // A dialog would disappear together with its window
        let blocked = window.exists() && !window.win.enabled();
        if restored.get() && blocked && let Ok(answer) = &mut answer {
            answer["leftOpen"] = json!(true);
        }
        if restored.get() && !blocked && window.exists() {
            let _ = self.helper_of(window).request("manage.minimize", json!({ "hwnd": window.win.0 }), READ_MS).await;
        }
        answer
    }
    #[allow(clippy::too_many_arguments)]
    async fn act_shown(&self, session: &str, target: &Target, op: &str, mut params: Value, asked_real: bool, real: impl Fn(Option<[i64; 2]>) -> Option<Value>, restored: &std::cell::Cell<bool>) -> Answer {
        let window = &target.window;
        let over = self.over(window);
        if over.is_object() {
            return Err(ToolError::new("WINDOW_BLOCKED", format!("It is {} {}.", over["window"].as_str().unwrap_or(""), over["title"])));
        }
        if window.exists() && !window.win.enabled() {
            return Err(ToolError::new("WINDOW_BLOCKED", "Its dialog does not show now. If the window is minimized, restore it with manage_window."));
        }
        // Its title now, since the action can close it
        let head = self.head(window);
        let front = super::windows::Win::foreground();
        params["hwnd"] = json!(window.win.0);
        if let Some((_, record)) = &target.control {
            params["target"] = record.clone();
        }
        let place = |v: &Value| Some([v[0].as_i64()?, v[1].as_i64()?]);
        let explain = |error| self.explained(window, target.control.as_ref(), error);
        let restore = async || {
            restored.set(true);
            self.helper_of(window).request("manage.restore", json!({ "hwnd": window.win.0 }), READ_MS).await.map_err(explain)
        };
        if asked_real && window.win.minimized() {
            restore().await?;
        }
        // Where an agent names no control, its content may be only a picture, and then the picture tells what became of it
        let pictured = target.control.is_none() && ["ui.click", "ui.keys", "ui.scroll"].contains(&op) && self.helper_of(window).request("picture.before", json!({ "hwnd": window.win.0 }), READ_MS).await.is_ok_and(|kept| kept["kept"] == true);
        let (mut part, mut in_front) = (Value::Null, false);
        let types = op == "ui.keys" && params["text"].is_string();
        // What copies or cuts leaves its sign on the clipboard, and nowhere in the window
        let copies = op == "ui.keys" && params["key"].as_str().is_some_and(|key| matches!(key.to_lowercase().replace(' ', "").replace("ctrl", "control").as_str(), "control+c" | "control+x" | "control+insert"));
        let clipboard = crate::win::clipboard_now();
        // What a key or a text would leave behind where it shows
        let typed = params["text"].as_str().or(params["key"].as_str().filter(|key| key.chars().count() == 1)).unwrap_or("").to_string();
        let right = params["button"] == "right";
        let drags = params["to"].is_object();
        // A tick or a choice that was asked for, or the choice that a plain click on a radio button is meant to bring
        let chooses = op == "ui.click" && !drags && !right && params["hover"] != true && params["count"].as_u64().unwrap_or(1) == 1 && target.control.as_ref().is_some_and(|(_, record)| record["kind"] == "radio");
        let want = if op == "ui.fill" { params["value"].as_bool() } else { chooses.then_some(true) };
        let works = op == "ui.keys" || params["count"].as_u64().is_some_and(|count| count > 1);
        // An app drops a pretended pointer at once, and with it what it showed, so this takes the real one
        let points = params["hover"] == true;
        let asked_real = asked_real || points;
        let open = if points { app_windows(window) } else { Vec::new() };
        // The menus this window has open. A key that closes one shows its arrival by that.
        let menus: Vec<super::windows::Win> = if op == "ui.keys" && !types { app_windows(window).into_iter().filter(|w| w.class() == "#32768" && *w != window.win && w.belongs_to(window.win)).collect() } else { Vec::new() };
        let answer = if asked_real {
            // Where the control is now, without doing anything to it
            let mut look = params.clone();
            look["place"] = json!(true);
            let at = if target.control.is_some() { place(&self.helper_of(window).request("ui.place", look, READ_MS).await.map_err(explain)?["at"]) } else { place(&params["at"]) };
            Err(at)
        } else {
            let mut answer = self.helper_of(window).request(op, params.clone(), ACT_MS).await;
            if answer.as_ref().is_err_and(|error| error.data["inFront"] == true) {
                in_front = true;
                answer = self.front_helper(window).await.request("front.input", json!({ "hwnd": window.win.0, "steps": [{ "act": op, "params": params }] }), ACT_MS).await;
            }
            if !in_front && answer.as_ref().is_err_and(|error| error.code == "NO_WAY" && error.data["real"] == true) && window.win.minimized() {
                restore().await?;
                answer = self.helper_of(window).request(op, params, ACT_MS).await;
            }
            match answer {
                Err(error) if error.code == "NO_WAY" && error.data["real"] == true => {
                    part = error.data["part"].clone();
                    Err(place(&error.data["at"]))
                }
                Err(error) if error.data["outcomeUnknown"] == true => Ok(json!({ "state": "unsure", "why": crate::render::why_unsure(&error.code, &error.detail) })),
                Err(error) => return Err(explain(error)),
                Ok(answer) => Ok(answer),
            }
        };
        let mut answer = match answer {
            Ok(answer) => answer,
            Err(at) => {
                let steps = real(at).ok_or_else(|| ToolError::new("NO_WAY", "Nothing was done."))?;
                // What the real mouse and keyboard did is looked at like anything else
                let helper = self.helper_of(window);
                // Keys leave the caret where they put it, and a double-click leaves a word chosen
                let mut look = json!({ "hwnd": window.win.0, "works": works, "drags": drags, "want": want });
                if let Some((_, record)) = &target.control {
                    look["target"] = record.clone();
                }
                if part.is_object() {
                    look["target"] = part.clone();
                }
                let look = helper.request("ui.look", look, READ_MS).await.ok();
                // A page works off what it was sent only while its window shows, so that stays in front a moment longer
                // So does a window that gets a right-click. The menu of a newer app opens late, and not at all once the front is gone.
                let settle = if right || window.win.class().starts_with("Chrome_WidgetWin_") { 400 } else { 20 };
                let look_secret = look.as_ref().is_some_and(|look| look["secret"] == true);
                let mut answer = match self.front_helper(window).await.request("front.input", json!({ "hwnd": window.win.0, "steps": steps, "settle": settle, "keep": points, "minimize": points && restored.get() }), ACT_MS).await {
                    Err(error) if error.data["outcomeUnknown"] == true => json!({ "state": "unsure", "why": crate::render::why_unsure(&error.code, &error.detail) }),
                    Err(error) => return Err(explain(error)),
                    Ok(answer) => answer,
                };
                answer["way"] = json!("real");
                let seen = match look {
                    Some(look) if window.exists() => helper.request("ui.changes", json!({ "hwnd": window.win.0, "look": look["look"] }), READ_MS).await.ok(),
                    _ => None,
                };
                match seen {
                    Some(seen) => {
                        if look_secret {
                            answer["secret"] = json!(true);
                        }
                        for key in ["around", "now", "changed", "asAsked"] {
                            if !seen[key].is_null() {
                                answer[key] = seen[key].clone();
                            }
                        }
                        answer["part"] = part;
                    }
                    None => answer["unseen"] = json!(true),
                }
                if points && !answer["input"]["pointing"].is_null() {
                    self.point_at(window, &open, &mut answer).await;
                }
                if !answer["state"].is_string() {
                    answer["state"] = json!("done");
                }
                answer["delivered"] = json!(delivered(&answer["input"]));
                answer
            }
        };
        let renamed = window.exists() && head["title"].as_str().is_some_and(|was| unsaved_mark_moved(was, &window.win.text()));
        // A double-click on a folder shows best by the window's new title. It can change by itself, so it is told and proves nothing.
        if op == "ui.click" && !renamed && window.exists() && head["title"].as_str().is_some_and(|was| was != window.win.text()) {
            answer["titled"] = json!(window.win.text());
        }
        if copies {
            for _ in 0..10 {
                let (count, owner) = crate::win::clipboard_now();
                if count != clipboard.0 && owner == window.app_pid() {
                    answer["copied"] = json!(true);
                    break;
                }
                tokio::time::sleep(ms(40)).await;
            }
        }
        // A window that comes forward for the real keyboard closes its menus by that alone
        for _ in 0..if menus.is_empty() || answer["way"] == "real" { 0 } else { 8 } {
            if menus.iter().any(|menu| !menu.exists() || !menu.visible()) {
                answer["menuClosed"] = json!(true);
                break;
            }
            tokio::time::sleep(ms(40)).await;
        }
        if drags {
            answer["dragged"] = json!(true);
        }
        judge(if drags { "drag" } else { op }, &typed, types, right, renamed || !window.exists(), &mut answer);
        // A window that takes nothing any more has a dialog coming, which can be late on a busy PC. Then the answer names it.
        if window.exists() && !window.win.enabled() && answer["opened"].as_array().is_none_or(Vec::is_empty) {
            let end = ms_left().min(1000) / 50;
            for _ in 0..end {
                if self.over(window).is_object() || window.win.enabled() {
                    break;
                }
                tokio::time::sleep(ms(50)).await;
            }
        }
        // What a menu or a dialog holds is what an agent would read next. A large window is read when somebody wants it.
        if let Some(opened) = answer["opened"].as_array_mut() {
            for one in opened {
                let win = super::windows::Win(one["hwnd"].as_i64().unwrap_or(0) as isize);
                if win.exists() && (win.belongs_to(window.win) || !window.exists()) {
                    let part = self.windows.of(win);
                    let nodes = self.told_of(&part).await;
                    if (1..=40).contains(&nodes.len()) {
                        one["holds"] = json!(self.named_in(&part, &nodes));
                    }
                }
            }
        }
        let some = |seen: &Value| seen.as_array().is_some_and(|seen| !seen.is_empty());
        let shows = answer["changed"] == true || answer["secret"] == true || some(&answer["opened"]) || ["changed", "new", "gone"].iter().any(|key| some(&answer["around"][*key]));
        if pictured && !shows && window.exists() && let Ok(seen) = self.helper_of(window).request("picture.after", json!({ "hwnd": window.win.0 }), READ_MS).await && seen["changed"].is_boolean() {
            answer["picture"] = json!(if seen["changing"] == true { "changing" } else if seen["changed"] == true { "changed" } else { "same" });
        } else if pictured && window.exists() {
            let _ = self.helper_of(window).request("picture.after", json!({ "hwnd": window.win.0, "drop": true }), READ_MS).await;
        }
        // A list that a page opened in a window of its own closes when Chrome goes behind the others again
        if in_front && let Some(opened) = answer["opened"].as_array().filter(|opened| !opened.is_empty()).cloned() {
            tokio::time::sleep(ms(400)).await;
            let there = |w: &Value| w["hwnd"].as_i64().is_some_and(|h| { let win = super::windows::Win(h as isize); win.exists() && win.visible() });
            let left: Vec<Value> = opened.iter().filter(|w| there(w)).cloned().collect();
            answer["closedAgain"] = json!(left.len() < opened.len());
            answer["opened"] = json!(left);
        }
        let taken = || front.root() != window.win.root() && !front.is_none() && {
            // Windows can go on naming a window as the front one after it was minimized. Within one app only the window worked in counts,
            // since a person can go to another one there.
            let now = super::windows::Win::foreground();
            let its = if front.app_pid() == window.app_pid() { now.root() == window.win.root() } else { now.app_pid() == window.app_pid() };
            its && !now.minimized()
        };
        // The helper needs a moment to give the front back
        let mut looks = 0;
        while !in_front && answer["way"] != "real" && taken() && looks < 12 {
            looks += 1;
            tokio::time::sleep(ms(40)).await;
        }
        if !in_front && answer["way"] != "real" && taken() {
            // The helper gives the front back when an app takes it, and says nothing. This is for when that did not work.
            answer["tookFront"] = json!(true);
        }
        Ok(self.told(session, target, head, answer))
    }

    /// The controls and words of a small window, such as a menu, a tip or a dialog
    async fn told_of(&self, part: &Window) -> Vec<Value> {
        let nodes = self.read(part, None).await.map(|read| read["nodes"].clone()).unwrap_or_default();
        let says = |node: &&Value| !node["name"].as_str().unwrap_or("").is_empty() && !["window", "menu", "pane", "titlebar", "scrollbar", "thumb", "image"].contains(&node["kind"].as_str().unwrap_or(""));
        // The buttons of its title bar are no news
        let framed = |node: &&Value| !matches!(node["aid"].as_str(), Some("Close" | "Minimize" | "Maximize" | "Minimize-Restore" | "Maximize-Restore" | "SystemMenuBar" | "Item 1"));
        nodes.as_array().into_iter().flatten().filter(says).filter(framed).cloned().collect()
    }
    /// The same as an answer names them, with references. The words on a button are its name once more.
    fn named_in(&self, part: &Window, nodes: &[Value]) -> Vec<String> {
        nodes.iter().filter(|node| reading::is_control(node) || !nodes.iter().any(|other| reading::is_control(other) && other["name"] == node["name"])).take(40).map(|node| {
            let label = reading::label(node, "");
            if reading::is_control(node) { format!("[{}] {label}", self.give(part, node)) } else { label }
        }).collect()
    }

    /// Notes where an agent points now, and tells what the app showed for it in windows of their own, such as a menu or a tip
    async fn point_at(&self, window: &Window, before: &[super::windows::Win], answer: &mut Value) {
        let new = || app_windows(window).into_iter().filter(|w| !before.contains(w)).collect::<Vec<_>>();
        let some = |seen: &Value| seen.as_array().is_some_and(|seen| !seen.is_empty());
        let mut opened = new();
        // A tip comes later than a menu
        for _ in 0..6 {
            if !opened.is_empty() || ["changed", "new"].iter().any(|key| some(&answer["around"][*key])) {
                break;
            }
            tokio::time::sleep(ms(100)).await;
            opened = new();
        }
        *self.reading.pointed.borrow_mut() = Some(Pointed { window: window.clone(), opened: opened.clone() });
        let mut shown = Vec::new();
        for win in opened {
            let part = self.windows.of(win);
            let nodes = self.told_of(&part).await;
            // A menu can hang under its window as well and is told of there
            let same = |a: &Value, b: &Value| a["kind"] == b["kind"] && a["name"] == b["name"];
            if !nodes.is_empty() && nodes.iter().all(|node| answer["around"]["new"].as_array().is_some_and(|new| new.iter().any(|seen| same(seen, node)))) {
                continue;
            }
            shown.push(json!({ "window": part.name(), "holds": self.named_in(&part, &nodes) }));
        }
        answer["shown"] = json!(shown);
        answer["pointing"] = answer["input"]["pointing"].clone();
    }

    /// An answer of a helper with references in place of records, and windows in place of handles
    fn told(&self, session: &str, target: &Target, head: Value, answer: Value) -> Value {
        let window = &target.window;
        let mut out = head;
        for key in ["state", "why", "changed", "already", "asAsked", "chose", "gone", "tookFront", "unseen", "noSign", "closedAgain", "picture", "pointing", "shown", "nearby", "copied", "menuClosed", "cut", "titled", "arrived", "dragged"] {
            if !answer[key].is_null() {
                out[key] = answer[key].clone();
            }
        }
        // For the log, and not for the agent
        out["how"] = answer["way"].clone();
        if let Some(away) = answer["input"]["awayMs"].as_i64() {
            out["how"] = json!(format!("{}, {away} ms in front", answer["way"].as_str().unwrap_or("")));
        }
        let scrolled = answer["part"]["kind"].is_string().then(|| (self.give(window, &answer["part"]), answer["part"].clone()));
        if answer["around"]["gone_part"] == true {
            out["goneAround"] = json!(true);
        }
        if answer["secret"] == true || target.control.as_ref().is_some_and(|(_, record)| record["secret"] == true) {
            out["secret"] = json!(true);
        }
        // Where no control was named, the one that took the keys tells what became of them
        let taker = answer["ownIs"].is_object().then(|| (self.give(window, &answer["ownIs"]), answer["ownIs"].clone()));
        if let Some((reference, record)) = scrolled.as_ref().or(target.control.as_ref()).or(taker.as_ref()) {
            // One that took the keys is named as it was, so that the answer can say how it reads now
            let mut named = record.clone();
            if let Some(was) = answer["ownWas"].as_str().filter(|was| !was.is_empty() && taker.is_some() && target.control.is_none()) {
                named["name"] = json!(was);
            }
            let record = &named;
            out["control"] = json!(format!("[{reference}] {}", reading::label(record, "")));
            let mut now = answer["now"].clone();
            if now.is_object() {
                now["kind"] = record["kind"].clone();
                // The focus follows most actions and says nothing about this one
                if let Some(state) = now["state"].as_array_mut() {
                    state.retain(|s| s != "focused");
                }
                out["now"] = json!(reading::details(&now));
                if let Some(at) = now["scrolled"][1].as_f64().filter(|at| *at >= 0.0 && (answer["part"].is_object() || answer["way"].as_str().is_some_and(|way| way.starts_with("scroll")))) {
                    out["scrolled"] = json!(at.round());
                }
                if now["name"] != record["name"] {
                    out["reads"] = now["name"].clone();
                }
            }
        }
        let mut texts: Vec<Value> = Vec::new();
        for key in ["changed", "new", "gone"] {
            let own = |seen: &&Value| answer["ownIs"]["rid"].is_string() && answer["ownIs"]["rid"] == seen["rid"];
            let lines: Vec<String> = answer["around"][key].as_array().into_iter().flatten().filter(|seen| !own(seen) || seen["newText"].is_string()).map(|seen| {
                let details = reading::details(seen);
                let label = reading::label(seen, "");
                let label = if key != "gone" && reading::is_control(seen) { format!("[{}] {label}", self.give(window, seen)) } else { label };
                let label = if details.is_empty() { label } else { format!("{label} ({})", details.join(", ")) };
                // New lines of a terminal or document stand on lines of their own, after the rest
                if let Some(text) = seen["newText"].as_str().filter(|t| !t.trim().is_empty()) {
                    texts.push(json!({ "in": label, "text": text }));
                    return String::new();
                }
                label
            }).filter(|line| !line.is_empty()).collect();
            if !lines.is_empty() {
                out["around"][key] = json!(lines);
            }
        }
        if !texts.is_empty() {
            out["texts"] = json!(texts);
        }
        let opened: Vec<Value> = answer["opened"].as_array().into_iter().flatten().filter_map(|w| {
            let win = super::windows::Win(w["hwnd"].as_i64()? as isize);
            win.exists().then(|| {
                let opened = self.windows.of(win);
                // Several agents can work in windows of one app, so only one that belongs to this window is surely its doing
                let own = win.belongs_to(window.win) || !window.exists();
                if own {
                    self.windows.opened(&opened, session);
                }
                json!({ "window": opened.name(), "title": w["title"], "apart": !own, "holds": w["holds"] })
            })
        }).collect();
        if !opened.is_empty() {
            out["opened"] = json!(&opened);
            self.save();
        }
        if !window.exists() {
            out["closed"] = json!(true);
        } else if opened.is_empty() {
            out["over"] = self.over(window);
        }
        out
    }

    /// A point of the last picture of a window as a point of the screen. A picture of a window that has moved since is no guide.
    fn point(&self, session: &str, window: &Window, at: &Value) -> Answer {
        let (Some(x), Some(y)) = (at[0].as_f64(), at[1].as_f64()) else { return Err(bad("Name what to click, by ref, by text or by a point of a screenshot.")) };
        let pictures = self.reading.pictures.borrow();
        let Some(picture) = pictures.get(&(session.to_string(), window.id)) else { return Err(ToolError::new("NO_SCREENSHOT", format!("You have no screenshot of {} yet.", window.name()))) };
        if stands_at(window) != picture.stood {
            return Err(ToolError::new("WINDOW_MOVED", format!("{} was moved, resized, minimized or restored after your last screenshot of it.", window.name())));
        }
        let (x, y) = ((x * picture.scale).round() as i32, (y * picture.scale).round() as i32);
        if x < 0 || y < 0 || x >= picture.shows[2] || y >= picture.shows[3] {
            return Err(bad("The point is outside the screenshot."));
        }
        Ok(json!([picture.shows[0] + x, picture.shows[1] + y]))
    }

    pub async fn click(&self, session: &str, args: &Value) -> Answer {
        if args["menu"].is_array() {
            let target = self.target(args)?;
            return self.act(session, &target, "ui.menu", json!({ "path": args["menu"] }), false, |_| None).await;
        }
        let target = self.aimed(args).await?;
        let mut params = json!({ "button": args["button"], "count": args["count"], "held": args["held"], "hover": args["hover"] });
        if target.control.is_none() {
            params["at"] = self.point(session, &target.window, &args["at"])?;
        }
        if target.window.win.minimized() && (args["drag_to"].is_string() || args["drag_by"].is_array()) {
            return Err(ToolError::new("NOT_VISIBLE", format!("{} is minimized, so nothing was dragged.", target.window.name())));
        }
        if let Some(to) = args["drag_to"].as_str() {
            let to = self.target(&json!({ "ref": to }))?;
            let record = to.control.as_ref().map(|(_, record)| record.clone()).unwrap_or_default();
            let at = self.helper_of(&to.window).request("ui.place", json!({ "hwnd": to.window.win.0, "target": record }), READ_MS).await.map_err(|e| self.explained(&to.window, to.control.as_ref(), e))?["at"].clone();
            params["to"] = json!({ "hwnd": to.window.win.0, "on": record, "at": at });
        }
        if let (Some(right), Some(down)) = (args["drag_by"][0].as_i64(), args["drag_by"][1].as_i64()) {
            let at = match &target.control {
                Some((_, record)) => self.helper_of(&target.window).request("ui.place", json!({ "hwnd": target.window.win.0, "target": record }), READ_MS).await.map_err(|e| self.explained(&target.window, target.control.as_ref(), e))?["at"].clone(),
                None => params["at"].clone(),
            };
            params["to"] = json!({ "at": [at[0].as_i64().unwrap_or(0) + right, at[1].as_i64().unwrap_or(0) + down] });
        }
        let (to, button) = (params["to"].clone(), args["button"].as_str().unwrap_or("left").to_string());
        let (count, hover) = (args["count"].as_i64().unwrap_or(1), args["hover"] == true);
        let held: Vec<u32> = args["held"].as_array().into_iter().flatten().filter_map(|key| match key.as_str()? { "control" => Some(0x11), "shift" => Some(0x10), "alt" => Some(0x12), _ => None }).collect();
        let on = target.control.as_ref().map(|(_, record)| record.clone());
        self.act(session, &target, "ui.click", params, args["real"] == true, |at| {
            // The control itself where there is one, since only that can be asked whether it is still what was meant
            let mut step = json!({ "at": at?, "times": count, "with": held });
            if let Some(on) = &on {
                step["on"] = on.clone();
            }
            Some(if to.is_object() {
                json!([{ "drag": [step, to], "with": held, "button": button }])
            } else {
                step[if hover { "point" } else { "click" }] = if hover { json!(true) } else { json!(button) };
                json!([step])
            })
        }).await
    }

    pub async fn press_key(&self, session: &str, args: &Value) -> Answer {
        let (key, text) = (args["key"].as_str(), args["text"].as_str());
        if key.is_some() == text.is_some() {
            return Err(bad("Give key or text, one of them."));
        }
        let target = self.target(args)?;
        let parsed = key.map(crate::helper::key_codes).transpose().map_err(bad)?;
        let words = text.unwrap_or("").to_string();
        let record = target.control.as_ref().map(|(_, record)| record.clone());
        let answer = self.act(session, &target, "ui.keys", json!({ "key": key, "text": text }), args["real"] == true, |_| {
            let mut steps: Vec<Value> = record.iter().map(|record| json!({ "focus": record })).collect();
            match &parsed {
                Some((key, with)) => steps.push(json!({ "key": key, "with": with })),
                None => steps.push(json!({ "text": words })),
            }
            Some(json!(steps))
        }).await?;
        // An app can show a password it was given somewhere else
        Ok(if answer["secret"] == true { without(&answer, &words) } else { answer })
    }

    pub async fn fill(&self, session: &str, args: &Value) -> Answer {
        let fields = args["fields"].as_array().cloned().unwrap_or_default();
        if fields.is_empty() {
            return Err(bad("fields is empty."));
        }
        let mut done: Vec<Value> = Vec::new();
        for (nth, field) in fields.iter().enumerate() {
            let one = async {
                let mut named = field.clone();
                if named["window"].is_null() {
                    named["window"] = args["window"].clone();
                }
                if named["ref"].is_string() && args["window"].is_null() {
                    named.as_object_mut().unwrap().remove("window");
                }
                let target = self.aimed(&named).await?;
                if target.control.is_none() {
                    return Err(bad("Name each field by ref or by text."));
                }
                let (value, add) = (field["value"].clone(), field["add"] == true);
                let words = value.as_str().map(str::to_string).unwrap_or_else(|| value.to_string());
                let record = target.control.as_ref().map(|(_, record)| record.clone()).unwrap_or_default();
                let secret = target.control.as_ref().is_some_and(|(_, record)| record["secret"] == true);
                // A tick or a choice is looked at first, since the real mouse turns it round
                let (asked_real, ticks) = (args["real"] == true, value.is_boolean());
                let fill = || self.act(session, &target, "ui.fill", json!({ "value": value, "add": add, "real": asked_real }), asked_real && !ticks, |at| {
                    if ticks {
                        return Some(json!([{ "click": "left", "at": at?, "on": record, "times": 1, "with": [] }]));
                    }
                    let mut steps = vec![json!({ "focus": record }), json!({ "key": if add { 0x23 } else { 0x41 }, "with": [0x11] })];
                    if words.is_empty() {
                        steps.push(json!({ "key": 0x2E }));
                    }
                    if !words.is_empty() {
                        steps.push(json!({ "text": words }));
                    }
                    Some(json!(steps))
                });
                let mut answer = fill().await;
                // A box with a third state can come to that one first
                if ticks && answer.as_ref().is_ok_and(|answer| answer["asAsked"] == false && answer["now"].to_string().contains("mixed")) {
                    answer = fill().await;
                }
                // An app can show a password it was given somewhere else
                if secret { answer.map(|answer| without(&answer, &words)) } else { answer }
            }.await;
            match one {
                Ok(answer) => done.push(answer),
                // What was filled before stays filled, so the agent hears of it with the error
                Err(mut error) => {
                    if nth > 0 {
                        error.set("done", json!(done));
                        error.set("notStarted", json!(fields.len() - nth - 1));
                    }
                    return Err(error);
                }
            }
        }
        Ok(json!({ "fields": done }))
    }

    pub async fn scroll(&self, session: &str, args: &Value) -> Answer {
        let target = self.aimed(args).await?;
        let direction = args["direction"].as_str();
        let pages = number(args, "pages").unwrap_or(1).clamp(1, 50);
        self.act(session, &target, "ui.scroll", json!({ "direction": direction, "pages": pages }), args["real"] == true, |at| {
            let at = at?;
            // No wheel knows where the end is, so it is turned further than nearly any list goes
            let (right, up) = match direction.unwrap_or("down") { "up" => (0, pages * 5), "left" => (-pages * 5, 0), "right" => (pages * 5, 0), "top" => (0, 100), "bottom" => (0, -100), _ => (0, -pages * 5) };
            let turns = if matches!(direction, Some("top" | "bottom")) { 5 } else { 1 };
            Some((0..turns).map(|_| json!({ "wheel": [right, up], "at": at })).collect())
        }).await
    }

    // ---------- several at once ----------

    /// Runs tools one after another and stops at the first that fails or is unsure
    pub async fn run_steps(&self, session: &str, args: &Value) -> Answer {
        let mut steps = args["steps"].as_array().cloned().unwrap_or_default();
        // Every step is checked before the first one starts, so a slip in the last does not leave the others half done
        for (nth, step) in steps.iter_mut().enumerate() {
            let Some(fields) = step.as_object_mut() else { return Err(bad(format!("Step {} is not an object.", nth + 1))) };
            let tool = fields.remove("tool").and_then(|tool| tool.as_str().map(String::from)).unwrap_or_default();
            let Some(spec) = text::tool(&tool).filter(|_| tool != "run_steps") else { return Err(bad(format!("Step {} names no tool that can be a step.", nth + 1))) };
            let takes_window = text::properties(spec).contains_key("window");
            if takes_window && fields.get("window").is_none() && fields.get("ref").is_none() && args["window"].is_string() {
                fields.insert("window".into(), args["window"].clone());
            }
            if let Some(number) = fields.get("window").filter(|w| w.is_number()).cloned() {
                fields.insert("window".into(), json!(format!("w{number}")));
            }
            let given = Value::Object(fields.clone());
            if let Some(problem) = crate::call::problem(&tool, &given) {
                return Err(bad(format!("Step {}: {problem}", nth + 1)));
            }
            if let Some(missing) = text::required(spec).find(|key| given[*key].is_null()) {
                return Err(bad(format!("Step {}: {tool} needs {missing}.", nth + 1)));
            }
            *step = json!({ "tool": tool, "args": given });
        }
        let mut done: Vec<Value> = Vec::new();
        let mut image = Value::Null;
        let mut stopped = Value::Null;
        for step in &steps {
            let tool = step["tool"].as_str().unwrap_or("");
            if ms_left() < 4000 {
                stopped = json!("time");
                break;
            }
            // A step can be any tool, this one's own among them as far as the compiler knows
            let result: std::pin::Pin<Box<dyn Future<Output = Answer> + '_>> = Box::pin(self.tool(session, tool, &step["args"]));
            match result.await {
                Ok(mut data) => {
                    if let Some(picture) = data.as_object_mut().and_then(|d| d.remove("image")) {
                        image = picture;
                    }
                    let unsure = data["state"] == "unsure" || data["fields"].as_array().is_some_and(|fields| fields.iter().any(|f| f["state"] == "unsure"));
                    let missed = data["asAsked"] == false || data["fields"].as_array().is_some_and(|fields| fields.iter().any(|f| f["asAsked"] == false));
                    let unmet = missed || (tool == "wait_for" && data["met"] != true);
                    done.push(json!({ "tool": tool, "state": if unsure { "unsure" } else { "done" }, "text": crate::render::result(tool, &data) }));
                    if unsure || unmet {
                        stopped = json!(if unsure { "unsure" } else { "unmet" });
                        break;
                    }
                }
                Err(error) => {
                    let state = if error.data["outcomeUnknown"] == true { "unsure" } else { "failed" };
                    let detail = super::unsaid(&error.detail, Some(tool), &step["args"]);
                    let said = crate::render::error_text(&error.code, &detail, &error.data);
                    let said = if done.is_empty() { said } else { crate::render::of_a_part(&said, "step") };
                    done.push(json!({ "tool": tool, "state": state, "text": said }));
                    stopped = json!(state);
                    break;
                }
            }
        }
        let left: Vec<Value> = steps[done.len()..].iter().map(|step| step["tool"].clone()).collect();
        let mut answer = json!({ "steps": done, "left": left });
        if !stopped.is_null() {
            answer["stopped"] = stopped;
        }
        if !image.is_null() {
            answer["image"] = image;
        }
        Ok(answer)
    }

    // ---------- waiting ----------

    fn keep_watch(&self, watch: Watch) {
        let mut watches = self.reading.watches.borrow_mut();
        watches.push(watch);
        let over = watches.len().saturating_sub(KEPT_READS);
        watches.drain(..over);
    }

    /// Waits until a window is open whose title or app holds these words
    async fn wait_for_window(&self, watch: Watch, words: &str, args: &Value) -> Answer {
        let words = crate::text::plain(words);
        if words.is_empty() {
            return Err(bad("opens is empty."));
        }
        let began = now();
        let end = began + (number(args, "timeout_s").unwrap_or(40) * 1000).min(WAIT_MS).min(ms_left() - 3000);
        loop {
            let found = self.windows.open().into_iter().find(|w| crate::text::plain(&w.win.text()).contains(&words) || crate::text::plain(&w.win.program()).contains(&words));
            let seconds = (now() - began) / 1000;
            if let Some(window) = found {
                self.save();
                let mut answer = self.head(&window);
                (answer["met"], answer["opens"], answer["seconds"]) = (json!(true), json!(true), json!(seconds));
                return Ok(answer);
            }
            if now() + LOOK_EVERY_MS >= end {
                let answer = json!({ "met": false, "seconds": seconds, "watch": watch.name });
                self.keep_watch(watch);
                return Ok(answer);
            }
            tokio::time::sleep(ms(LOOK_EVERY_MS)).await;
        }
    }

    /// Looks again and again until what was asked for is there. A wait that is not over yet can go on in another call, and then
    /// compares with how things were when it began.
    pub async fn wait_for(&self, args: &Value) -> Answer {
        let mut watch = match args["watch"].as_str() {
            Some(name) => {
                let mut watches = self.reading.watches.borrow_mut();
                let at = watches.iter().position(|w| w.name == name).ok_or_else(|| ToolError::new("WATCH_NOT_FOUND", format!("There is no watch {name}.")))?;
                watches.remove(at)
            }
            None => Watch { name: format!("v{}", self.reading.count()), args: args.clone(), title: None, lines: None },
        };
        let asked = watch.args.clone();
        if let Some(words) = asked["opens"].as_str() {
            return self.wait_for_window(watch, words, args).await;
        }
        let target = self.target(&asked)?;
        let window = &target.window;
        let low = |key: &str| asked[key].as_str().map(crate::text::plain);
        let (text, text_gone, state) = (low("text"), low("text_gone"), asked["state"].as_str());
        let is = |key: &str| asked[key] == true;
        if text.is_none() && text_gone.is_none() && state.is_none() && !["title_changes", "any_change", "ref_gone", "closes"].iter().any(|key| is(key)) {
            return Err(bad("Say what to wait for."));
        }
        if (state.is_some() || is("ref_gone")) && target.control.is_none() {
            return Err(bad("state and ref_gone need a ref."));
        }
        let scope = target.control.as_ref().map(|(_, record)| record);
        let reads = text.is_some() || text_gone.is_some() || state.is_some() || is("any_change") || is("ref_gone");
        let began = now();
        let end = began + (number(args, "timeout_s").unwrap_or(40) * 1000).min(WAIT_MS).min(ms_left() - 3000);
        let title = watch.title.get_or_insert_with(|| window.win.text()).clone();
        loop {
            if !window.exists() {
                if is("closes") {
                    return Ok(json!({ "window": window.name(), "met": true, "closed": true, "seconds": (now() - began) / 1000 }));
                }
                return Err(ToolError::new("WINDOW_GONE", format!("{} closed during the wait.", window.name())));
            }
            let looked = now();
            let mut met = is("title_changes") && window.win.text() != title;
            let mut seen: Vec<String> = Vec::new();
            if !met && reads {
                match self.read(window, scope).await {
                    Ok(read) => {
                        let nodes = read["nodes"].as_array().cloned().unwrap_or_default();
                        let holding = |words: &String| nodes.iter().skip(usize::from(scope.is_none())).find(|n| ["name", "full", "value", "text"].iter().any(|key| n[*key].as_str().is_some_and(|v| crate::text::plain(v).contains(words))));
                        if let Some(found) = text.as_ref().and_then(holding) {
                            met = true;
                            seen.push(if reading::is_control(found) { format!("[{}] {}", self.give(window, found), reading::label(found, "")) } else { reading::label(found, "") });
                        }
                        // A window that was not read whole can still hold it
                        met |= text_gone.as_ref().is_some_and(|words| holding(words).is_none()) && read["complete"] == true;
                        if let (Some(state), Some(node)) = (state, nodes.first()) {
                            let has = |word: &str| node["state"].as_array().is_some_and(|s| s.iter().any(|s| s == word));
                            met |= if state == "enabled" { !has("disabled") } else { has(state) };
                        }
                        if is("any_change") {
                            let lines: Vec<String> = nodes.iter().map(|n| format!("{} {}", reading::label(n, ""), reading::details(n).into_iter().filter(|part| part != "focused").collect::<Vec<_>>().join(", ")).trim().to_string()).collect();
                            match &watch.lines {
                                None => watch.lines = Some(lines),
                                Some(before) if *before != lines => {
                                    met = true;
                                    seen.extend(lines.iter().filter(|line| !before.contains(line)).take(6).cloned());
                                }
                                _ => {}
                            }
                        }
                    }
                    Err(error) if is("ref_gone") && error.code == "ELEMENT_STALE" => met = true,
                    // A busy app may answer the next time
                    Err(error) if ["APP_NOT_RESPONDING", "TIMEOUT"].contains(&error.code.as_str()) && now() < end => {}
                    Err(error) => return Err(self.explained(window, target.control.as_ref(), error)),
                }
            }
            if met || now() + LOOK_EVERY_MS >= end {
                let mut answer = self.head(window);
                answer["met"] = json!(met);
                answer["seconds"] = json!((now() - began) / 1000);
                answer["seen"] = json!(seen);
                if !met {
                    answer["watch"] = json!(watch.name);
                    self.keep_watch(watch);
                }
                return Ok(answer);
            }
            // A window that takes long to read is left alone for as long as that took
            tokio::time::sleep(ms(LOOK_EVERY_MS.max(now() - looked).min((end - now()).max(1)))).await;
        }
    }
}

fn now() -> i64 {
    crate::common::now_ms()
}

/// The same answer with a secret taken out of every text in it
fn without(answer: &Value, secret: &str) -> Value {
    match answer {
        Value::String(text) if !secret.trim().is_empty() => json!(super::hide(text, secret)),
        Value::Array(items) => items.iter().map(|item| without(item, secret)).collect(),
        Value::Object(fields) => Value::Object(fields.iter().map(|(key, value)| (key.clone(), without(value, secret))).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_acted_on_shows_that_it_is_done() {
        let judged = |op: &str, typed: &str, mut answer: Value| {
            answer["state"] = json!("done");
            judge(op, typed, typed.len() > 1, false, false, &mut answer);
            (answer["state"].as_str().unwrap_or("").to_string(), answer["nearby"].is_string())
        };
        let clock = json!({ "changed": [{ "kind": "text", "name": "14:51:42", "was": "14:51:41" }] });
        let is = |state: &str, nearby: bool| (state.to_string(), nearby);
        assert_eq!(judged("ui.keys", "hello", json!({ "around": clock })), is("unsure", true), "a clock is no sign that text arrived");
        assert_eq!(judged("ui.keys", "", json!({ "around": clock })), is("unsure", true), "nor that a key did");
        assert_eq!(judged("ui.keys", "5", json!({ "around": clock })), is("unsure", true));
        assert_eq!(judged("ui.keys", "", json!({ "around": clock, "own": true })), is("done", true));
        assert_eq!(judged("ui.keys", "", json!({ "focusMoved": true })), is("done", false));
        assert_eq!(judged("ui.keys", "hello", json!({ "focusMoved": true })), is("unsure", false), "text shows where it was typed or nowhere");
        let display = json!({ "changed": [{ "kind": "text", "name": "Display is 37", "was": "Display is 5" }, { "kind": "text", "name": "Expression is 5 +", "was": "Expression is " }] });
        assert_eq!(judged("ui.keys", "+37", json!({ "around": display })), is("done", false), "a calculator shows it elsewhere");
        assert_eq!(judged("ui.click", "", json!({ "around": clock, "delivered": true })), is("done", true), "a click that reached its button");
        assert_eq!(judged("ui.click", "", json!({ "around": clock, "delivered": false })), is("unsure", true));
        assert!(delivered(&json!({ "taken": true })) && !delivered(&json!({ "taken": false })) && !delivered(&json!({ "taken": true, "disturbed": true })), "somebody clicked in the middle of it");
        assert_eq!(judged("drag", "", json!({ "around": clock, "delivered": true })), is("unsure", true), "a drag can end nowhere");
        assert_eq!(judged("drag", "", json!({ "changed": true, "delivered": true })), is("done", false), "what was dragged lies somewhere else");
        assert_eq!(judged("drag", "", json!({ "gone": true, "delivered": true })), is("done", false));
        assert_eq!(judged("ui.fill", "", json!({ "asAsked": true })), is("done", false));
        assert_eq!(judged("ui.keys", "hello", json!({ "own": true, "arrived": [2, 5] })), is("unsure", false), "a part of a text is not done");
        for op in ["ui.click", "ui.keys"] {
            let mut answer = json!({ "state": "done", "delivered": false, "around": { "cut": true } });
            judge(op, "", false, false, false, &mut answer);
            assert!(answer["state"] == "unsure" && answer["noSign"] == true, "neither the arrival nor a change was seen");
        }
        let cut = |mut answer: Value| {
            judge("ui.click", "", false, false, false, &mut answer);
            answer["cut"] == true
        };
        assert!(cut(json!({ "state": "done", "delivered": true, "around": { "cut": true } })), "a look that was cut does not say that nothing changed");
        assert!(!cut(json!({ "state": "done", "delivered": true, "around": {} })) && !cut(json!({ "state": "done", "changed": true, "around": { "cut": true } })));
        assert!(unsaved_mark_moved("*note.txt - Notepad", "note.txt - Notepad") && !unsaved_mark_moved("one", "two") && !unsaved_mark_moved("one", "one"));
    }
    #[test]
    fn a_secret_leaves_no_trace_in_an_answer() {
        let answer = json!({ "state": "done", "around": { "new": ["text \"hunter22 is weak\""] }, "changed": true });
        assert_eq!(without(&answer, "hunter22"), json!({ "state": "done", "around": { "new": ["text \"(hidden) is weak\""] }, "changed": true }));
    }
}
