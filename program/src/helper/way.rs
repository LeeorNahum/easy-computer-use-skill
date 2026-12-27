//! Chooses beforehand how an action reaches an app, by the kind of its window. UI Automation comes first, then messages, and what
//! neither reaches goes back to the server, which has the front helper do it with the real mouse and keyboard.
use super::{
    act::{self, Do},
    change, dates,
    desktop::{Failure, Outcome, Win, fail, not_acted, pause},
    gate::{self, By, What},
    post::{self, Button, Held},
    read, stage,
    uia::{Element, Record},
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const NOT_DONE: &str = "Nothing was done.";
/// How long the surroundings are watched after an action
const WATCH_MS: u64 = 500;

/// Whether an app takes posted mouse and key messages
pub fn takes_messages(win: Win) -> bool {
    let class = win.class();
    let deaf = ["HwndWrapper[", "Windows.UI.Core.CoreWindow", "ApplicationFrameWindow", "WinUIDesktopWin32WindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"];
    !deaf.iter().any(|kind| class.starts_with(kind))
}

/// Only real input can do it. The server learns where, and asks again once a window that is still minimized shows.
fn needs_real(at: Option<(i32, i32)>, child: Option<Win>) -> Failure {
    let mut failure = fail("NO_WAY", NOT_DONE).with("real", true);
    if let Some((x, y)) = at {
        failure = failure.with("at", json!([x, y]));
    }
    if let Some(child) = child {
        failure = failure.with("child", child.0 as i64);
    }
    failure
}

fn point(v: &Value) -> Option<(i32, i32)> {
    Some((v[0].as_i64()? as i32, v[1].as_i64()? as i32))
}
fn held(p: &Value) -> Held {
    let has = |key: &str| p["held"].as_array().is_some_and(|held| held.iter().any(|h| h == key));
    Held { control: has("control"), shift: has("shift"), alt: has("alt") }
}
/// The middle of a control, brought into view first when it is not
fn middle(e: &Element) -> Option<(i32, i32)> {
    e.rect().filter(|_| !e.offscreen()).map(|[l, t, r, b]| ((l + r) / 2, (t + b) / 2))
}
fn in_view(win: Win, record: &Record, e: Element) -> Outcome<(Element, (i32, i32))> {
    let hidden = |e: &Element| read::is_hidden(win, e);
    // WPF scrolls nothing in a minimized window
    if win.minimized() && e.framework() == "WPF" && hidden(&e) {
        return Err(needs_real(None, None));
    }
    // A classic list scrolls to its row by message, and WPF to what gets the focus
    let e = if hidden(&e) && (show_in_list(&e) || (!e.can().contains(&"into_view") && e.framework() == "WPF" && e.takes_focus() && e.ask_focus())) {
        pause(120);
        read::resolve(win, record, read::until())?
    } else {
        gate::free(win)?;
        e
    };
    let shown = |e: &Element| read::shown_part(win, e).map(|[l, t, r, b]| (((l + r) / 2, (t + b) / 2), b - t));
    let high = e.rect().map_or(0, |[_, t, _, b]| b - t);
    let now = shown(&e);
    // One that is cut to a small rest is brought into view as well, where that can be done
    if let Some((at, _)) = now.filter(|(_, rest)| rest * 2 >= high || !e.can().contains(&"into_view")) {
        return Ok((e, at));
    }
    if e.can().contains(&"into_view") {
        act::act(win, record, Do::IntoView)?;
        let e = read::resolve(win, record, read::until())?;
        if let Some((at, _)) = shown(&e).or_else(|| middle(&e).map(|at| (at, 0))) {
            return Ok((e, at));
        }
    }
    Err(fail("NOT_IN_VIEW", NOT_DONE))
}

/// Has a classic list show one of its rows. Windows Forms gives its rows no id, and there a name that only one row has tells which it is.
fn show_in_list(e: &Element) -> bool {
    let Some(list) = act::list_of(e).filter(|_| in_list_box(e)) else { return false };
    let (rid, name) = (e.rid(), e.name());
    let same = |one: &Element| if rid.is_empty() { one.name() == name } else { one.rid() == rid };
    let row = || -> Outcome<Option<usize>> {
        let client = super::uia::Client::get()?;
        let Some(above) = client.parent(e)? else { return Ok(None) };
        let rows: Vec<_> = client.children(&above)?.into_iter().filter(|one| ["option", "checkbox"].contains(&one.kind())).collect();
        Ok(rows.iter().position(same).filter(|_| rows.iter().filter(|one| same(one)).count() == 1))
    };
    row().ok().flatten().is_some_and(|row| post::show_row(list, row))
}

/// Sends messages and says what changed around the place
fn by_message(win: Win, control: Option<(&Element, &Record)>, menu: bool, send: impl FnOnce() -> Outcome<()>) -> Outcome {
    let look = change::before(win, control.map(|(e, _)| e)).ok();
    let open = act::windows_of(win);
    send()?;
    // A classic window has worked off a message by now. A page works them off when it gets to it, or never.
    let mut answer = json!({ "state": "done", "way": "message", "delivered": !win.class().starts_with("Chrome_WidgetWin_") });
    let until = Instant::now() + Duration::from_millis(WATCH_MS);
    if let Some(look) = look {
        let around = look.changes(None, until);
        if let Some((e, record)) = control {
            // The control itself is told of on its own
            let (around, own) = change::apart(around, Some(&record.rid));
            answer["changed"] = json!(own);
            if own {
                answer["now"] = json!(act::shows(e));
            }
            answer["around"] = around;
        } else {
            answer["around"] = around;
        }
    }
    // A menu can take longer than anything else that shows, the first one of File Explorer most of all, so nothing else ends the wait
    let shows_menu = answer["around"]["new"].as_array().into_iter().flatten().any(|new| matches!(new["kind"].as_str(), Some("menu" | "menuitem")));
    let end = Instant::now() + Duration::from_millis(2000);
    while menu && !shows_menu && Instant::now() < end && act::windows_of(win).difference(&open).next().is_none() {
        pause(40);
    }
    let opened: Vec<Value> = act::windows_of(win).difference(&open).map(|w| json!({ "hwnd": w.0, "title": w.text() })).collect();
    if !opened.is_empty() {
        answer["opened"] = json!(opened);
    }
    Ok(answer)
}

/// `ui.click`: by control or by a point of the screen. `button`, `count`, `held`, `hover` and `to`, a point to drag to
pub fn click(win: Win, p: &Value) -> Outcome {
    let record = p["target"].is_object().then(|| Record::from(&p["target"]));
    let button = match p["button"].as_str() {
        Some("right") => Button::Right,
        Some("middle") => Button::Middle,
        _ => Button::Left,
    };
    let (count, held, hover) = (p["count"].as_u64().unwrap_or(1) as u32, held(p), p["hover"] == true);
    let plain = plain_click(p);
    // A row in a list of Chromium's own, such as its saved logins, says it was chosen through UI Automation and is not. It takes the mouse.
    let list = win.class().starts_with("Chrome_WidgetWin_") && !read::has_page(win);
    let (element, at) = match &record {
        Some(record) => {
            let e = read::resolve(win, record, read::until())?;
            // Choosing a row that is chosen already does nothing, while the app can do something on a click
            let chosen = ["option", "row", "treeitem"].contains(&e.kind()) && e.state().contains(&"selected");
            // A WPF app can save a field only when the focus leaves it. When the button does not take it, the real mouse makes sure.
            gate::may(win, What::Control(record), By::Itself)?;
            let real_press = plain && e.framework() == "WPF" && e.kind() == "button" && e.takes_focus() && !e.ask_focus();
            gate::free(win)?;
            // File Explorer chooses a file through UI Automation and leaves the keyboard elsewhere, so the next Control+X goes nowhere. A click
            // by message brings both, as a person's does.
            // A classic list tells its app of a choice by itself after a click, and one that takes several rows adds each row that is clicked.
            // A minimized window shows nothing to click, also while a step has it out of sight. A row of a list with one choice is chosen there and
            // its app is told of the choice. For anything else the window is restored first.
            let hears = hears_clicks(&e);
            let away = win.minimized() || stage::from_minimized(win);
            let by_click = plain && ((is_file_row(&e) && !win.minimized()) || (hears && !away));
            if plain && away && hears && !chooses_one(&e) {
                return Err(needs_real(None, None));
            }
            if plain && !chosen && !real_press && !by_click && !(list && e.kind() == "option") {
                match act::act_near(win, record, Do::Press, true) {
                    // Nothing was sent, so the next way may follow
                    Err(error) if error.code == "NO_WAY" => {}
                    other => return other,
                }
            }
            if button == Button::Left && count == 2 && !held.any() && !hover && p["to"].is_null() {
                match act::act_near(win, record, Do::OpenItem, true) {
                    Err(error) if error.code == "NO_WAY" => {}
                    other => return other,
                }
            }
            if win.minimized() {
                return Err(needs_real(None, None));
            }
            let (e, _) = in_view(win, record, e)?;
            let at = gate::may(win, What::Control(record), By::Pointer)?;
            (Some(e), at)
        }
        None => (None, point(&p["at"]).ok_or_else(|| fail("INVALID_ARGUMENT", "It needs a control or a point."))?),
    };
    // Windows moves what is dragged by the real pointer, whatever the messages say
    if !p["to"].is_null() {
        return Err(needs_real(Some(at), None));
    }
    // The newer parts of Notepad, File Explorer and Paint take no such messages either
    if !takes_messages(win) || (!win.class().starts_with("Chrome_WidgetWin_") && post::is_island(post::at(win, at.0, at.1))) {
        // A plain click on a point is a press of the control that shows there, when there is one to press
        if let (true, None) = (plain, &record)
            && let Some(found) = read::pressable_at(win, at)?
        {
            return click(win, &json!({ "target": found.json() }));
        }
        // The menu a real right-click opens there closes as soon as the window leaves the front. One the app opens itself stays.
        if let (Button::Right, true, Some(e), Some(record)) = (button, count <= 1 && !held.any() && !hover, &element, &record)
            && let Ok(answer) = by_message(win, Some((e, record)), true, || Ok(e.show_menu()?))
            && !answer["opened"].is_null()
        {
            return Ok(answer);
        }
        return Err(needs_real(Some(at), None));
    }
    let taken = std::cell::Cell::new(true);
    let run = || {
        by_message(win, element.as_ref().zip(record.as_ref()), button == Button::Right, || {
            let what = record.as_ref().map_or(What::Point(at.0, at.1), What::Control);
            taken.set(gate::through(win, what, By::Pointer, |pass| if hover { post::hover(pass).map(|()| true) } else { post::click(pass, button, count, held) })?);
            // A window that was never in front has no part with the keyboard, and then a shortcut for the chosen file goes nowhere
            if element.as_ref().is_some_and(is_file_row) && button == Button::Left {
                post::give_focus(post::at(win, at.0, at.1));
            }
            Ok(())
        })
    };
    // A list of a page chooses a row on a click by message and does not tell its app, as it does when the row is chosen by itself. The words of
    // a link in a classic window take no click by message either.
    let deaf = if win.class().starts_with("Chrome_WidgetWin_") { Some(("option", "select")) } else { Some(("link", "press")).filter(|_| post::at(win, at.0, at.1).class().to_lowercase().contains("static")) };
    if plain && record.is_none()
        && let Some((kind, can)) = deaf
        && let Some(row) = read::control_at(win, at).ok().flatten().filter(|n| n.record.kind == kind && n.element.can().contains(&can))
    {
        return click(win, &json!({ "target": row.record.json() }));
    }
    // A page never says that a click at a point reached it. The control that lies there says it, when it is what changed.
    let there = if record.is_none() && win.class().starts_with("Chrome_WidgetWin_") { read::control_at(win, at).ok().flatten().map(|n| n.record.rid) } else { None };
    let mut answer = if !list && stage::needs_unseen(win, true) { stage::unseen(win, run) } else { run() }?;
    if !taken.get() {
        answer["delivered"] = json!(false);
    }
    if let Some(rid) = there && ["changed", "gone"].iter().any(|key| answer["around"][*key].as_array().is_some_and(|all| all.iter().any(|one| one["rid"] == rid.as_str()))) {
        answer["own"] = json!(true);
    }
    // A field that was clicked shows it by having the keyboard
    if let Some(e) = element.as_ref().filter(|e| plain && e.is_field() && win.exists()) && super::uia::Client::get().and_then(|client| client.fresh(e)).is_ok_and(|now| now.focused()) {
        answer["focusMoved"] = json!(true);
    }
    // In a small window the middle of a row can lie where the list does not show it. Choosing a row twice does nothing more, and whether it is
    // chosen can be read, so what the click missed is made up for.
    let seen_chosen = |e: &Element| super::uia::Client::get().and_then(|client| client.fresh(e)).is_ok_and(|now| now.state().contains(&"selected"));
    // The right button chooses the row as well, so one that is not chosen did not get the click
    if element.as_ref().is_some_and(|e| button == Button::Right && is_file_row(e) && win.exists() && !seen_chosen(e)) {
        answer["delivered"] = json!(false);
    }
    if let (Some(e), Some(record)) = (element.as_ref().filter(|e| plain && is_file_row(e)), &record) {
        let end = Instant::now() + Duration::from_millis(300);
        let chosen = || seen_chosen(e);
        while !chosen() && Instant::now() < end {
            pause(40);
        }
        if win.exists() && !chosen() {
            let answer = act::act_near(win, record, Do::Select, true);
            post::give_focus(post::at(win, at.0, at.1));
            return answer;
        }
    }
    Ok(answer)
}

/// A row of a classic list box. The list of a drop-down box is another matter.
fn in_list_box(e: &Element) -> bool {
    let class = act::list_of(e).map(|list| list.class().to_lowercase()).unwrap_or_default();
    class.contains("listbox") && !class.contains("combo")
}
/// The same in a list where a click leaves only that row chosen
fn chooses_one(e: &Element) -> bool {
    const LBS_MULTIPLESEL: u32 = 0x0008;
    in_list_box(e) && act::list_of(e).is_some_and(|list| list.style().0 & LBS_MULTIPLESEL == 0)
}
/// The nearest classic window that something without a window of its own lies in, by its class
fn lies_in_class(e: &Element) -> String {
    if e.hwnd().is_some() { String::new() } else { e.host().map(|host| host.class().to_lowercase()).unwrap_or_default() }
}
/// A cell in a table of Windows Forms, whose app listens for clicks on what a cell holds
fn in_grid(e: &Element) -> bool {
    e.kind() == "row" && e.help().starts_with("DataGridView") && lies_in_class(e).starts_with("windowsforms10.window")
}
/// A row of a classic tree whose rows have tick boxes. It offers to flip the box and does not do it, and choosing the row is what a click does.
fn in_box_tree(e: &Element) -> bool {
    ["treeitem", "checkbox"].contains(&e.kind()) && e.can().contains(&"toggle") && lies_in_class(e).contains("treeview")
}
/// What tells its app of a click, and of nothing or less when it is chosen in another way
fn hears_clicks(e: &Element) -> bool {
    in_list_box(e) || in_grid(e) || (e.kind() == "tab" && lies_in_class(e).contains("tabcontrol")) || in_box_tree(e)
}
/// Clicks something and says whether it shows what that was to bring about
fn click_for(win: Win, record: &Record, came: impl Fn() -> bool) -> Outcome {
    let mut answer = click(win, &json!({ "target": record.json() }))?;
    let end = Instant::now() + Duration::from_millis(500);
    while !came() && Instant::now() < end {
        pause(40);
    }
    answer["asAsked"] = json!(came());
    Ok(answer)
}
/// A row of File Explorer or of a file dialog
fn is_file_row(e: &Element) -> bool {
    e.framework() == "DirectUI" && ["option", "row", "treeitem"].contains(&e.kind())
}
/// One press of the left button, with nothing held
fn plain_click(p: &Value) -> bool {
    matches!(p["button"].as_str(), None | Some("left")) && p["count"].as_u64().unwrap_or(1) == 1 && !held(p).any() && p["hover"] != true && p["to"].is_null()
}
/// Gives a control the focus without pressing it. Only a field where a person types is clicked when it does not take it otherwise.
fn focus(win: Win, record: &Record, e: &Element) -> Outcome<()> {
    if is_file_row(e) && !e.state().contains(&"selected") && !win.minimized() {
        in_view(win, record, e.clone())?;
        gate::through(win, What::Control(record), By::Pointer, |pass| post::click(pass, Button::Left, 1, Held::default()).map(|_| post::give_focus(post::at(win, pass.at().0, pass.at().1))))?;
        return Ok(());
    }
    act::choose_row(win, record, e)?;
    if ["option", "row", "treeitem"].contains(&e.kind()) && let Some(list) = act::list_of(e) && post::give_focus(list) {
        return Ok(());
    }
    // A whole page can hold anything in its middle, so it is never clicked for this
    let field = e.is_field() && !(e.kind() == "document" && e.framework() == "Chrome");
    // Asked for the focus, a page takes the front for a moment and drops what is sent then, unless it was told that it is active
    stage::attend(win);
    if super::uia::Client::get()?.fresh(e)?.focused() {
        return Ok(());
    }
    let page = field && stage::out_of_sight(win) && e.framework() == "Chrome";
    // Text goes on after what is there, as a person would write it
    let to_the_end = || {
        let (key, held) = post::parse("Control+End")?;
        // Nothing can be known of the caret in a field that hides what it holds
        let there = || super::uia::Client::get().and_then(|client| client.fresh(e)).ok().filter(|_| !record.secret && !e.secret()).and_then(|now| now.caret()).map(|(_, to, text)| to >= text.trim_end_matches(['\r', '\n']).chars().count());
        // A page can lose the key while it is still getting the keyboard, and the text would go before what stands there
        for _ in 0..4 {
            gate::through(win, What::Focus, By::Keys, |pass| post::key(pass, key, held))?;
            let end = Instant::now() + Duration::from_millis(150);
            while there() == Some(false) && Instant::now() < end {
                pause(10);
            }
            if there() != Some(false) {
                return Ok(());
            }
        }
        not_acted(); // only the caret can have moved
        Err(fail("NO_FOCUS", "The caret does not go to the end of the field, so nothing was typed."))
    };
    if e.take_focus() {
        // The app can take the front with it for a moment, and what is sent meanwhile is lost
        if stage::out_of_sight(win) {
            pause(120);
        }
        return if page { to_the_end() } else { Ok(()) };
    }
    if !field {
        return Err(fail("NO_FOCUS", NOT_DONE));
    }
    in_view(win, record, e.clone())?;
    gate::through(win, What::Control(record), By::PointerInto, |pass| post::click(pass, Button::Left, 1, Held::default()))?;
    if page {
        // The click can have the app take the front, which it loses again at once
        pause(60);
        to_the_end()?;
    }
    Ok(())
}
/// Whether text typed into a window goes to a terminal now, where a line break is Enter and runs the line. A shell can take Shift+Enter as
/// a line that goes on. The search box or the name of a tab in Terminal is a text box like any other.
pub fn in_terminal(win: Win) -> bool {
    match win.class().as_str() {
        post::CONSOLE | "mintty" => true,
        "CASCADIA_HOSTING_WINDOW_CLASS" => read::with_focus(win).ok().flatten().is_none_or(|node| node.record.kind != "textbox"),
        _ => false,
    }
}
/// Types text at the caret. Enter sends a message in many apps, and with Shift it only starts a new line. The gate is asked for the whole
/// text first, and again for every piece of it, since the window can change meanwhile.
fn type_lines(win: Win, what: What, text: &str) -> Outcome<()> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    if !matches!(what, What::Held(_)) {
        gate::may(win, what, By::Text(&text))?;
    }
    let line_break = if text.contains('\n') && in_terminal(win) { "Enter" } else { "Shift+Enter" };
    let mut sent = false;
    // What was sent before a refusal is there, and an answer that nothing was done would be wrong
    let mut through = |act: &dyn Fn(&gate::Pass) -> Outcome<()>| {
        let done = gate::through(win, what, By::Keys, act);
        if sent { done.map_err(part_sent) } else { done.inspect(|()| sent = true) }
    };
    for (at, line) in text.split('\n').enumerate() {
        if at > 0 {
            let (key, held) = post::parse(line_break)?;
            through(&|pass| if win.class() == post::CONSOLE { post::run_line(pass) } else { post::key(pass, key, held) })?;
        }
        let letters: Vec<char> = line.chars().collect();
        // A field for a code or a date hands the keyboard on once it is full, so the first letters of a field for one line go one by one
        let (single, more) = match what {
            What::Held(e) if at == 0 && !e.takes_lines() => letters.split_at(letters.len().min(HANDS_ON)),
            _ => letters.split_at(0),
        };
        for letter in single {
            let before = if let What::Held(e) = what { Some(e).and_then(value_now) } else { None };
            through(&|pass| post::text(pass, &letter.to_string()))?;
            if let What::Held(e) = what {
                until_taken(e, &before);
            }
        }
        for piece in more.chunks(PIECE) {
            through(&|pass| post::text(pass, &piece.iter().collect::<String>()))?;
        }
    }
    Ok(())
}
/// Letters that go one by one into a field for one line
pub const HANDS_ON: usize = 20;
pub fn value_now(e: &Element) -> Option<String> {
    super::uia::Client::get().ok()?.fresh(e).ok()?.raw_value()
}
/// Waits a moment for a letter to show in its field, since the app can give the keyboard to the next one with it
pub fn until_taken(e: &Element, before: &Option<String>) {
    let end = Instant::now() + Duration::from_millis(120);
    while value_now(e) == *before && Instant::now() < end {
        pause(4);
    }
}
/// A refusal after some of the text went out
pub fn part_sent(error: Failure) -> Failure {
    if error.code == "NO_FOCUS" { fail("NO_FOCUS", "The keyboard went to another control in the middle of the text. Part of it was sent, and the rest was not.").with("outcomeUnknown", true) } else { fail(&error.code, format!("{} Part of the text was sent, and the rest was not.", error.message)).with("outcomeUnknown", true) }
}
/// Gives a named control the keyboard and makes sure that it stays there. Some hand it on to the next one, at once or a moment later.
fn hold(win: Win, record: &Record, e: &Element) -> Outcome<()> {
    // A page out of sight drops keys unless it was told that it is active, also when the field in it has the keyboard already
    stage::attend(win);
    // Messages do not reach a field in such a part of a window, so nothing is tried with them
    if Win::foreground() != win && !win.class().starts_with("Chrome_WidgetWin_") && e.hwnd().is_none() && e.host().is_some_and(post::is_island) {
        return Err(needs_real(middle(e), None).with("type", true));
    }
    if !read::has_keyboard(win, e)? {
        focus(win, record, e)?;
        pause(SETTLED_MS);
    }
    // A control can say that it has the focus in a window whose keyboard Windows sees nowhere. What is sent there then reaches nothing.
    if read::has_keyboard(win, e)? && (win.class().starts_with("Chrome_WidgetWin_") || post::takes_keys(win).is_some()) {
        return Ok(());
    }
    not_acted(); // the keyboard went from one control to another, and nothing was typed
    // A part of the window that takes no messages, such as the search box of Notepad, gets it by a click and the real keyboard
    if !win.class().starts_with("Chrome_WidgetWin_") {
        return Err(needs_real(middle(e), None).with("type", true));
    }
    Err(fail("NO_FOCUS", "The control does not keep the keyboard, so nothing was sent."))
}
/// How long the keyboard has to stay in a control that was given it
pub const SETTLED_MS: i64 = 110;
/// Chrome's own windows are not put out of sight, since Easy Browser Use may hold them. A covered page works an action off late and shows
/// even later what became of it. So the front helper brings the window forward for a moment and does there what is asked. Keys come from
/// the real keyboard then, since a posted one can come before the page has its focus back.
/// Keys for another app's page go the same way while a second window of that app has the front.
pub fn in_covered_chrome(win: Win, op: &str, p: &Value) -> Outcome {
    if op == "ui.keys" {
        let record = p["target"].is_object().then(|| Record::from(&p["target"]));
        gate::may(win, record.as_ref().map_or(What::Focus, What::Control), p["text"].as_str().map_or(By::Keys, By::Text))?;
    }
    let real = needs_real(None, None);
    Err(if op == "ui.keys" { real } else { real.with("inFront", true) })
}

/// `ui.keys`: a key, or text at the caret, in a control or where the focus is
pub fn keys(win: Win, p: &Value) -> Outcome {
    let record = p["target"].is_object().then(|| Record::from(&p["target"]));
    let element = record.as_ref().map(|record| read::resolve(win, record, read::until())).transpose()?;
    let key = p["key"].as_str().map(post::parse).transpose()?;
    let text = p["text"].as_str().unwrap_or("");
    gate::may(win, record.as_ref().map_or(What::Focus, What::Control), if key.is_some() { By::Keys } else { By::Text(text) })?;
    if !takes_messages(win) {
        return Err(needs_real(element.as_ref().and_then(middle), None));
    }
    let run = || {
        // A classic control has a window of its own to send them to. Any other one gets the focus first.
        let own = element.as_ref().and_then(Element::hwnd).filter(|own| *own != win);
        let row = element.as_ref().is_some_and(|e| ["option", "row", "treeitem"].contains(&e.kind()));
        if let (None, Some(e), Some(record)) = (own, &element, &record) {
            // A list can have the keyboard in place of its rows
            if row { focus(win, record, e)? } else { hold(win, record, e)? }
        }
        // Text goes on after what a box holds, as everywhere, unless somebody works in it already and the caret has its place
        // It gets the focus either way, since many apps take what a field holds only once the focus leaves it.
        if let Some(edit) = own.filter(|own| post::is_edit(*own) && !post::has_focus(*own)) {
            if key.is_none() && !post::works_in(win, edit) { post::go_on_in_edit(edit) } else { post::focus_as_it_is(edit) }
        }
        // A page takes a key only while something in it has the focus. Where nothing has it, the page is given it, and whether the key
        // arrived shows afterward.
        let web = win.class().starts_with("Chrome_WidgetWin_");
        // The page itself, or the window around it, has the focus when no control does
        let focused = || read::with_focus(win).map(|node| {
            stage::trace(&format!("the focus is on {:?}", node.as_ref().map(|node| format!("{} {}", node.record.kind, node.record.name))));
            node.filter(|node| !["document", "pane", "window", "group", "custom"].contains(&node.record.kind.as_str())).map(|node| node.record.rid)
        });
        let mut had = None;
        if web {
            stage::attend(win);
        }
        if web && (key.is_some() || element.is_none()) {
            had = focused()?;
            if had.is_none() && element.is_none() && !stage::from_minimized(win) {
                if let Some(page) = read::document(win)?.filter(|page| !page.element.focused()) {
                    page.element.take_focus();
                }
                had = focused()?;
            }
        }
        // What comes next without a control named goes on there, and so does text after a key
        if let Some(own) = own {
            post::now_works_in(win, Some(own));
        }
        let own_part = own.is_some();
        let (into, what) = match (own, &element) {
            (Some(own), _) => (own, What::Part(own)),
            (None, Some(e)) if !row => (post::focus_of(win), What::Held(e)),
            _ if web => (post::focus_of(win), What::Focus),
            // Where Windows does not say which part has the keyboard, only the app knows, and the real keyboard finds it
            _ => match post::takes_keys(win) {
                Some(part) => (part, What::Taker(part)),
                None => return Err(needs_real(None, None)),
            },
        };
        // A window made of parts throws away what is sent to none of them, and one that was never in front has no part with the focus.
        // Only a dialog of Windows hands keys on itself.
        let hands_on = key.is_some() && win.class() == crate::win::DIALOG_CLASS;
        if into == win && !web && !hands_on && !post::in_menu(win) && win.children().iter().any(|part| part.visible()) {
            return Err(needs_real(None, None));
        }
        // What takes the keys: the control that was named, the one with the focus on a page, or the classic part that has it
        let taker = match &element {
            Some(e) => Some(e.clone()),
            None if web => read::with_focus(win)?.map(|node| node.element),
            None => Some(into).filter(|into| *into != win).and_then(|into| super::uia::Client::get().ok()?.window(into).ok()),
        };
        let taker = taker.map(act::Own::of);
        let secret = key.is_none() && (record.as_ref().is_some_and(|r| r.secret) || post::hides_text(into) || (record.is_none() && web && read::secret_focus(win)));
        let mut answer = by_message(win, element.as_ref().zip(record.as_ref()), false, || match key {
            Some((key, held)) => gate::through(win, what, By::Keys, |pass| post::key(pass, key, held)),
            // A box can check each key that is typed, which it does not for text put in as a whole. Rich text takes only that for sure.
            None if post::is_edit(into) && (text.contains(['\n', '\r']) || into.class().to_lowercase().contains("rich")) => gate::through(win, what, By::Text(text), |pass| post::into_edit(pass, text)),
            None => type_lines(win, what, text),
        })?;
        answer["secret"] = json!(secret);
        // Which of the changes says that it arrived is for the server to judge. Here is what can be known of whatever takes the keys.
        let end = Instant::now() + Duration::from_millis(WATCH_MS);
        let mut own = answer["changed"] == true;
        while let Some(taker) = taker.as_ref().filter(|_| !own && win.exists()) {
            own = taker.moved(key.is_none()) || key.is_some_and(|(key, held)| taker.caret_says(key.0, held));
            if own || Instant::now() >= end {
                break;
            }
            pause(40);
        }
        answer["own"] = json!(own);
        if own && key.is_none() && !secret && win.exists() && !in_terminal(win) && let Some(taker) = &taker {
            // A code can have a field for each of its letters, and then the focus goes on by itself
            let here = || if web { focused().ok().flatten().is_none_or(|now| now == taker.rid()) } else { own_part || post::focus_of(win) == into };
            // A window that is out of sight for this goes back after some seconds
            let longest = Duration::from_secs(if stage::out_of_sight(win) { 4 } else { 8 });
            if let Some((there, of)) = taker.part_of(text, longest, here) {
                answer["arrived"] = json!([there, of]);
            }
            if let Some(e) = &element {
                answer["now"] = json!(act::shows(e));
            }
        }
        // A key can change the text as well, as Backspace does
        if own && let Some(taker) = &taker {
            // Without a reference, only a page was asked whether the field holds a secret, and only for a text
            taker.left(secret || record.as_ref().map_or(!web || key.is_some(), |record| record.secret || post::hides_text(into)));
        }
        if own && element.is_none() && !secret && let Some(taker) = taker.as_ref().filter(|taker| taker.moved(key.is_none())) {
            taker.tell(win, &mut answer);
        }
        if !own && win.exists() {
            answer["focusMoved"] = json!(if web { focused().ok().flatten().is_some_and(|now| Some(now) != had) } else { post::focus_of(win) != into });
        }
        Ok(answer)
    };
    if stage::needs_unseen(win, true) { stage::unseen(win, run) } else { run() }
}

/// `ui.fill`: gives a field, a box, a list or a slider a value, or adds text at its end, and says what it holds
pub fn fill(win: Win, p: &Value) -> Outcome {
    let record = Record::from(&p["target"]);
    let e = read::resolve(win, &record, read::until())?;
    let can = e.can();
    let has = |what: &str| can.contains(&what);
    let add = p["add"] == true;
    let text = match &p["value"] {
        Value::String(text) => text.clone(),
        Value::Bool(on) => {
            let what = match () {
                _ if has("toggle") => Do::Tick(Some(*on)),
                _ if *on && has("select") => Do::SelectToo,
                _ if has("expand") => Do::Open(*on),
                _ if in_grid(&e) && matches!(e.value().as_deref(), Some("True" | "False")) => {
                    let ticked = || super::uia::Client::get().and_then(|client| client.fresh(&e)).is_ok_and(|now| now.value().as_deref() == Some("True"));
                    return if ticked() == *on { Ok(json!({ "state": "done", "already": true, "now": act::shows(&e) })) } else { click_for(win, &record, || ticked() == *on) };
                }
                _ => return Err(fail("INVALID_ARGUMENT", format!("A {} takes text, not true or false.", e.kind()))),
            };
            // The real mouse turns it round, so it is asked first whether it is as wanted already
            if let Some(there) = act::is_so(&e, &what) {
                return Ok(there);
            }
            let done = if p["real"] == true { Err(fail("NO_WAY", NOT_DONE)) } else { act::act(win, &record, what) };
            return match done {
                Err(error) if error.code == "NO_WAY" && !win.minimized() => {
                    let (e, _) = in_view(win, &record, e)?;
                    Err(needs_real(middle(&e), None))
                }
                Err(error) if error.code == "NO_WAY" => Err(needs_real(None, None)),
                other => other,
            };
        }
        Value::Number(number) => number.to_string(),
        _ => return Err(fail("INVALID_ARGUMENT", "The value is a text, a number, or true or false.")),
    };
    gate::may(win, What::Control(&record), By::Whole(&text))?;
    if e.kind() == "document" && e.framework() == "Chrome" && !has("set") {
        return Err(fail("INVALID_ARGUMENT", "The page itself takes no text. Name a field in it. Nothing was done."));
    }
    if let Some(part) = e.hwnd().filter(|part| dates::is_one(&part.class())) {
        let before = e.raw_value();
        // Setting it again does nothing twice, and what it shows can be read. So a digit that got lost is made up for.
        for _ in 0..3 {
            dates::set(win, part, &text)?;
            if dates::holds(part, &text) != Some(false) {
                break;
            }
        }
        let mut answer = read_back(win, &e, &record, before, None)?;
        answer["asAsked"] = json!(dates::holds(part, &text));
        return Ok(answer);
    }
    let lines = text.contains('\n');
    // A page hears of typing, and not always of a value that was set. A field for one line would take a line break as Enter.
    if e.framework() == "Chrome" && matches!(e.kind(), "textbox" | "document") && (!lines || !has("set") || e.takes_lines()) {
        return typed(win, &record, &e, &text, add);
    }
    if let Some(edit) = field_in(&e).filter(|_| !add) {
        return fill_field_in(win, &record, &e, edit, &text);
    }
    if let Some(edit) = e.hwnd().filter(|own| add && post::is_edit(*own)) {
        return append(win, &record, &e, edit, &text);
    }
    let has_focus = e.framework() != "WPF" || e.kind() != "textbox" || e.ask_focus();
    gate::free(win)?;
    if !has_focus {
        return typed(win, &record, &e, &text, add);
    }
    if e.kind() == "textbox" && suggests(&e) {
        return typed(win, &record, &e, &text, add);
    }
    let mut set = None;
    if has("set") || has("set_number") {
        let whole = if add {
            let Some(now) = e.raw_value() else { return typed(win, &record, &e, &text, true) };
            now + &text
        } else {
            text.clone()
        };
        let answer = act::act(win, &record, Do::Set(whole))?;
        // A list box with a field of its own takes only words it knows, and says so by holding something else
        if answer["asAsked"] != false || e.kind() != "combobox" {
            return Ok(answer);
        }
        set = Some(answer);
    }
    if matches!(e.kind(), "combobox" | "list" | "tablist" | "tree") {
        return match (choose(win, &record, &e, &text), set) {
            // The box holds something else now than before, so what it holds is the answer
            (Err(error), Some(set)) if error.code == "OPTION_NOT_FOUND" => Ok(set),
            (Err(error), None) if error.code == "OPTION_NOT_FOUND" => {
                not_acted(); // opening the list and closing it again changes nothing
                Err(error)
            }
            (other, _) => other,
        };
    }
    typed(win, &record, &e, &text, add)
}

/// Whether a field belongs to a box that looks for what is typed into it. Such a box takes a value that is set and does not look for it.
fn suggests(e: &Element) -> bool {
    let above = |e: &Element| super::uia::Client::get().and_then(|client| client.parent(e)).ok().flatten();
    let is = |e: &Element| e.class().contains("AutoSuggestBox");
    above(e).is_some_and(|box_| is(&box_) || above(&box_).is_some_and(|outer| is(&outer)))
}

/// Picks the row of a list, or of the list a box opens, that reads as asked
fn choose(win: Win, record: &Record, e: &Element, text: &str) -> Outcome {
    let wanted = crate::text::plain(text);
    let fits = |n: &read::Node| ["option", "tab", "treeitem", "row"].contains(&n.record.kind.as_str()) && crate::text::plain(&n.record.name) == wanted;
    let mut rows = read::inside(win, record, read::until())?;
    let opens = e.can().contains(&"expand") && !e.state().contains(&"expanded");
    if opens && !rows.iter().any(fits) {
        act::act(win, record, Do::Open(true))?;
        let end = Instant::now() + Duration::from_millis(1200);
        while !rows.iter().any(fits) && Instant::now() < end {
            pause(60);
            rows = read::inside(win, record, read::until())?;
        }
    }
    let result = match rows.iter().find(|n| fits(n)) {
        Some(row) => {
            // With all that tells it from others, which a look at the list alone does not give
            let one = super::uia::Client::get().and_then(|client| read::exact(client, win, &row.element, &row.record.rid, read::until())).unwrap_or_else(|_| row.record.clone());
            if hears_clicks(&row.element) && !row.element.state().contains(&"selected") { click_for(win, &one, || act::came_out(&row.element, true) == Some(true)) } else { act::act(win, &one, Do::Select) }
        }
        .map(|mut answer| {
            answer["chose"] = json!(row.record.name);
            answer
        }),
        None => {
            let offered: Vec<&str> = rows.iter().filter(|n| ["option", "tab", "treeitem", "row"].contains(&n.record.kind.as_str())).map(|n| n.record.name.as_str()).take(30).collect();
            Err(fail("OPTION_NOT_FOUND", NOT_DONE).with("offered", json!(offered)))
        }
    };
    // Choosing closes most boxes, and one still open would lie over the window. An app that shows a message now answers nothing.
    if opens && win.enabled() && read::resolve(win, record, read::until()).is_ok_and(|e| e.state().contains(&"expanded")) {
        let _ = act::act(win, record, Do::Open(false));
    }
    result
}

/// Characters typed in one go. The invisible step a page needs lasts a few seconds at most.
const PIECE: usize = 300;

/// Types into a field, after what it holds or in place of it, and reads it back
fn typed(win: Win, record: &Record, e: &Element, text: &str, add: bool) -> Outcome {
    if !takes_messages(win) {
        return Err(needs_real(middle(e), None).with("type", true));
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let before = e.raw_value();
    let own = e.hwnd().filter(|own| *own != win);
    let what = own.map_or(What::Held(e), What::Part);
    let step = |work: &mut dyn FnMut() -> Outcome<()>| if stage::needs_unseen(win, true) { stage::unseen(win, work) } else { work() };
    let letters: Vec<char> = text.chars().collect();
    let type_all = || -> Outcome<()> {
        let mut pieces = letters.chunks(PIECE).map(|piece| piece.iter().collect::<String>());
        let first = pieces.next();
        // What was chosen can be lost once the window goes back, so the text that takes its place follows in the same step
        step(&mut || {
            if own.is_none() {
                hold(win, record, e)?;
            }
            let press = |spec: &str| post::parse(spec).and_then(|(key, held)| gate::through(win, what, By::Keys, |pass| post::key(pass, key, held)));
            press(if add { "Control+End" } else { "Control+A" })?;
            // A page can lose the key while it is still getting the keyboard, and the text would go in between what stands there
            let chosen = || super::uia::Client::get().and_then(|client| client.fresh(e)).ok().and_then(|now| now.caret()).map(|(from, to, held)| from == 0 && to >= held.trim_end_matches(['\r', '\n']).chars().count());
            for _ in 0..3 {
                if add || e.framework() != "Chrome" || record.secret {
                    break;
                }
                let end = Instant::now() + Duration::from_millis(150);
                while chosen() == Some(false) && Instant::now() < end {
                    pause(10);
                }
                if chosen() != Some(false) {
                    break;
                }
                press("Control+A")?;
            }
            match &first {
                Some(piece) => type_lines(win, what, piece),
                None if add => Ok(()),
                None => press("Delete"),
            }
        })?;
        for piece in pieces {
            step(&mut || {
                // The window went back in between, and a page takes keys only while it was told that it is active
                stage::attend(win);
                type_lines(win, what, &piece).map_err(part_sent)
            })?;
        }
        Ok(())
    };
    let whole = if add { before.clone().map(|before| before + &text) } else { Some(text.clone()) };
    type_all()?;
    let answer = read_back(win, e, record, before.clone(), whole.clone())?;
    let held = answer["now"]["value"].as_str().unwrap_or("");
    // A page can drop letters. What stands there is written over, so doing it once more is safe, which adding to it would not be.
    if add || e.framework() != "Chrome" || record.secret || answer["asAsked"] != false || !lacks(held, &text) || super::desktop::time_left() < 6000 {
        return Ok(answer);
    }
    stage::trace(&format!("filled once more, since {} of {} letters were there", held.chars().count(), letters.len()));
    // A page that put its focus there by itself while it was out of sight says that the field has the keyboard, and gets no keys. Asked for the
    // focus anew, it does.
    let anew = || step(&mut || {
        stage::attend(win);
        e.ask_anew();
        pause(SETTLED_MS);
        type_all()
    });
    // Whatever becomes of it, the first time did something, and what the field holds then is the answer
    if let Err(error) = anew() {
        stage::trace(&format!("the second time ended with {}", error.code));
    }
    read_back(win, e, record, before, whole)
}

/// Whether some of a text is missing in what a field holds, and nothing else is in it
fn lacks(held: &str, text: &str) -> bool {
    let mut letters = text.chars();
    held.chars().count() < text.chars().count() && held.chars().all(|there| letters.any(|letter| letter == there))
}

/// The one field inside a classic box with a list or with arrows, which holds what is typed there
fn field_in(e: &Element) -> Option<Win> {
    let own = e.hwnd().filter(|own| ["combobox", "spinbutton"].contains(&e.kind()) && !post::is_edit(*own))?;
    let fields: Vec<Win> = own.children().into_iter().filter(|part| post::is_edit(*part) && part.visible() && !post::read_only(*part)).collect();
    if let [one] = fields.as_slice() { Some(*one) } else { None }
}
/// Fills it, and says what it holds
fn fill_field_in(win: Win, record: &Record, e: &Element, edit: Win, text: &str) -> Outcome {
    let before = post::text_of(edit);
    gate::may(win, What::Control(record), By::Whole(text))?;
    gate::through(win, What::Part(edit), By::Whole(text), |pass| post::fill_edit(pass, text))?;
    post::go_on_in_edit(edit);
    let end = Instant::now() + Duration::from_millis(WATCH_MS);
    while post::text_of(edit).as_deref() != Some(text) && Instant::now() < end {
        pause(40);
    }
    let held = post::text_of(edit).unwrap_or_default();
    Ok(json!({ "state": "done", "way": "typed", "changed": before.as_deref() != Some(held.as_str()), "asAsked": held == text, "now": { "state": e.state(), "name": e.name(), "value": held } }))
}

/// Adds text at the end of a classic box and reads it back
fn append(win: Win, record: &Record, e: &Element, edit: Win, text: &str) -> Outcome {
    let before = e.raw_value();
    gate::through(win, What::Control(record), By::Whole(text), |pass| post::append_edit(pass, text))?;
    post::go_on_in_edit(edit);
    let whole = before.clone().map(|before| before + &text.replace("\r\n", "\n"));
    read_back(win, e, record, before, whole)
}

/// What a field holds after typing, held against what it should
fn read_back(win: Win, e: &Element, record: &Record, before: Option<String>, whole: Option<String>) -> Outcome {
    let end = Instant::now() + Duration::from_millis(WATCH_MS);
    let same = |now: &str, whole: &str| now == whole || now.strip_suffix('\n') == Some(whole);
    let client = super::uia::Client::get()?;
    // A page can draw a field anew while it is typed into. The one that stands there now holds what arrived.
    let there = |e: &Element| client.fresh(e).ok();
    let anew = || match read::resolve(win, record, read::until()) {
        Ok(e) => Some(e),
        Err(error) => read::resolve(win, &Record::from(error.data.get("like").or(error.data.get("now"))?), read::until()).ok(),
    };
    let (mut now, mut holds);
    let mut field = e.clone();
    loop {
        now = match there(&field).or_else(&anew) {
            Some(now) => now,
            None => return Ok(json!({ "state": "unsure", "way": "typed", "why": "The app took the field away while it was filled, so what it holds could not be read." })),
        };
        field = now.clone();
        holds = now.raw_value().or_else(|| now.text(-1));
        let right = matches!((&holds, &whole), (Some(now), Some(whole)) if same(now, whole));
        if right || record.secret || Instant::now() >= end {
            break;
        }
        pause(50);
    }
    let mut answer = json!({ "state": "done", "way": "typed", "changed": holds != before, "now": { "state": now.state(), "name": now.name() } });
    read::put_there(&record.rid, e.value().as_deref().unwrap_or(""), now.value().as_deref().unwrap_or(""), record.secret);
    if let (Some(held), false) = (&holds, record.secret) {
        answer["now"]["value"] = json!(held);
        if let Some(whole) = &whole {
            answer["asAsked"] = json!(same(held, whole));
        }
    }
    Ok(answer)
}

/// `ui.place`: where a control is on the screen, brought into view first
pub fn place(win: Win, p: &Value) -> Outcome {
    let record = Record::from(&p["target"]);
    let e = read::resolve(win, &record, read::until())?;
    gate::may(win, What::Control(&record), By::Itself)?;
    let (_, (x, y)) = in_view(win, &record, e)?;
    Ok(json!({ "at": [x, y] }))
}

/// `ui.scroll`: the part of the window that holds a control, or its largest part that scrolls. Without a direction, the control
/// itself is brought into view.
pub fn scroll(win: Win, p: &Value) -> Outcome {
    let record = p["target"].is_object().then(|| Record::from(&p["target"]));
    let until = read::until();
    let pages = p["pages"].as_i64().unwrap_or(1) as i32;
    let Some(direction) = p["direction"].as_str() else {
        let Some(record) = record else { return Err(fail("INVALID_ARGUMENT", "Name a direction, or a control to bring into view.")) };
        let e = read::resolve(win, &record, until)?;
        let hidden = |e: &Element| read::is_hidden(win, e);
        if !hidden(&e) {
            return Ok(json!({ "state": "done", "already": true }));
        }
        if e.can().contains(&"into_view") && !in_list_box(&e) {
            return act::act(win, &record, Do::IntoView);
        }
        let (e, _) = in_view(win, &record, e)?;
        return Ok(json!({ "state": if hidden(&e) { "unsure" } else { "done" }, "changed": !hidden(&e) }));
    };
    let by = match direction {
        "up" => Do::Scroll(0, -pages),
        "left" => Do::Scroll(-pages, 0),
        "right" => Do::Scroll(pages, 0),
        "top" => Do::ScrollTo { end: false },
        "bottom" => Do::ScrollTo { end: true },
        _ => Do::Scroll(0, pages),
    };
    let (part, at) = read::scrolls(win, record.as_ref(), matches!(direction, "left" | "right"), until)?;
    if let Some(part) = &part {
        match act::act_near(win, part, by, true) {
            Err(error) if error.code == "NO_WAY" => {}
            Err(error) => return Err(error),
            Ok(mut answer) => {
                answer["part"] = part.json();
                return Ok(answer);
            }
        }
    }
    if win.minimized() {
        return Err(needs_real(None, None));
    }
    let Some((x, y)) = at else { return Err(fail("NOT_IN_VIEW", NOT_DONE)) };
    // Chromium never hears a posted wheel
    if !takes_messages(win) || win.class().starts_with("Chrome_WidgetWin_") {
        return Err(needs_real(at, None));
    }
    let notches = pages.saturating_mul(5).min(100);
    let (across, down) = match direction {
        "up" => (0, -notches),
        "left" => (-notches, 0),
        "right" => (notches, 0),
        "top" => (0, -100),
        "bottom" => (0, 100),
        _ => (0, notches),
    };
    by_message(win, None, false, || gate::through(win, What::Point(x, y), By::Pointer, |pass| post::wheel(pass, across, down)))
}

#[cfg(test)]
mod tests {
    use super::lacks;

    #[test]
    fn letters_are_missing_only_when_nothing_else_is_there() {
        assert!(lacks("", "red oslo"));
        assert!(lacks("re", "red oslo"));
        assert!(lacks("d oslo", "red oslo"));
        assert!(!lacks("red oslo", "red oslo"));
        assert!(!lacks("ll Anna ll", "Anna"), "the text is all there, among something else");
        assert!(!lacks("(555) 1", "5551"), "a field can write it in its own way");
        assert!(!lacks("der", "red oslo"));
    }
}
