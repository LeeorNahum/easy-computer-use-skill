//! The one gate before every act. Whatever is about to be done to an app, by UI Automation, by a message or with the real mouse and
//! keyboard, first asks here for a `Pass`, and everything that sends something demands one. Nothing else can make a `Pass`, so a way
//! that leaves out these questions does not compile:
//!
//! - Is the window there, does it answer, and does no dialog keep it from taking anything?
//! - Is the control still the one that was read, in the row that was read, and does it hang in the window?
//! - Is it enabled?
//! - For the pointer: is it in view, and is it what a click there reaches?
//! - For text: can it be typed there, and would a line break send a form?
//!
//! Letting go of a key or button, and putting a window, the front or the pointer back, need no pass.
use super::{
    desktop::{Outcome, Win, acting, fail, pause, time_left},
    post, read,
    uia::{Element, Record},
};
use windows::Win32::{
    Foundation::POINT,
    UI::WindowsAndMessaging::{WS_CAPTION, WindowFromPoint},
};
/// What is to be acted on
#[derive(Clone, Copy)]
pub enum What<'a> {
    Control(&'a Record),
    /// A classic control by its own window
    Part(Win),
    /// A point of the screen, for what only a picture shows
    Point(i32, i32),
    /// Whatever has the focus in the window. Only for keys and text that name no control
    Focus,
    /// The part of a window that Windows says has the keyboard. The same, for messages, which go to that part and have to be right about it
    Taker(Win),
    /// The keyboard, which has to be in this control right now. It was found and asked before, and what is typed into it changes it
    Held(&'a Element),
    Window,
}
/// How it is reached
#[derive(Clone, Copy, PartialEq)]
pub enum By<'a> {
    /// UI Automation or its own message, which reach it wherever it is
    Itself,
    /// A posted click, press or turn of the wheel, which reaches a window that lies under others
    Pointer,
    /// The same into a field to give it the focus, where something in the field would be pressed instead
    PointerInto,
    /// The real mouse, which reaches whatever shows there. `into` as above.
    Mouse { into: bool },
    Keys,
    Text(&'a str),
    /// Text in place of all it holds
    Whole(&'a str),
}

/// How long the window may take to say that it is alive
const ALIVE_MS: i64 = 5200;

/// Leave for one act. It cannot be kept for later, since a window can change at any time: `through` makes it, hands it to the act and takes
/// it back.
pub struct Pass {
    win: Win,
    element: Option<Element>,
    into: Win,
    at: (i32, i32),
}
impl Pass {
    pub fn win(&self) -> Win {
        self.win
    }
    pub fn element(&self) -> Option<&Element> {
        self.element.as_ref()
    }
    /// The window that takes the messages: a classic control's own, the part with the focus, or the window itself
    pub fn into(&self) -> Win {
        self.into
    }
    /// Where the pointer goes
    pub fn at(&self) -> (i32, i32) {
        self.at
    }
}

/// What is said of a question of the page's own
pub fn page_question(asks: &Element) -> String {
    format!("The page asks something, \"{}\", and takes nothing else until it is answered. Read the window to see it.", asks.name())
}
/// Whether no dialog lies over the window. Windows blocks it a moment before its dialog shows, which is waited for, so that it can be named.
pub fn free(win: Win) -> Outcome<()> {
    let blocked = || win.exists() && !win.enabled();
    if !blocked() {
        return Ok(());
    }
    let (root, end) = (win.root(), crate::common::now_ms() + 600);
    while blocked() && crate::common::now_ms() < end && !Win::all().into_iter().any(|w| w != win && w.visible() && w.enabled() && w.root() == root) {
        pause(20);
    }
    Err(fail("WINDOW_BLOCKED", NOT_DONE))
}

const NOT_DONE: &str = "Nothing was done.";
/// Does one act, which can be made of several messages, once everything there is to ask was asked
pub fn through<T>(win: Win, what: What, by: By, act: impl FnOnce(&Pass) -> Outcome<T>) -> Outcome<T> {
    // Whoever asked can tell a refusal from a failure in the middle of the act
    let pass = asked(win, what, by).map_err(|error| error.with("refused", true))?;
    acting(NOT_DONE)?;
    act(&pass)
}
/// Asks the same and does nothing, so that a refusal comes before a window is brought forward or a field is emptied. Gives the point the
/// pointer would go to.
pub fn may(win: Win, what: What, by: By) -> Outcome<(i32, i32)> {
    asked(win, what, by).map(|pass| pass.at)
}

fn asked(win: Win, what: What, by: By) -> Outcome<Pass> {
    if !win.exists() {
        return Err(fail("WINDOW_GONE", NOT_DONE));
    }
    if !win.pumping(time_left().min(ALIVE_MS)) {
        return Err(fail("APP_NOT_RESPONDING", NOT_DONE));
    }
    if !win.enabled() {
        return Err(fail("WINDOW_BLOCKED", NOT_DONE));
    }
    // An alert of a page. Keys go to it by themselves.
    let asks = if matches!(what, What::Focus | What::Taker(_)) { None } else { read::page_asks(win) };
    let blocked = |asks: &Element| fail("WINDOW_BLOCKED", page_question(asks));
    let mut pass = Pass { win, element: None, into: win, at: (0, 0) };
    match what {
        What::Window => {}
        What::Part(part) => {
            if !part.exists() || part.top() != win.top() {
                return Err(fail("ELEMENT_STALE", "The control is no longer in the window."));
            }
            if !part.enabled() {
                return Err(fail("ELEMENT_DISABLED", NOT_DONE));
            }
            if matches!(by, By::Text(_) | By::Whole(_)) && post::read_only(part) {
                return Err(shows_only());
            }
            pass.into = part;
        }
        What::Point(x, y) => {
            pass.at = (x, y);
            if let Some(asks) = asks.filter(|asks| !asks.rect().is_some_and(|[l, t, r, b]| (l..r).contains(&x) && (t..b).contains(&y))) {
                return Err(blocked(&asks));
            }
            if matches!(by, By::Mouse { .. }) {
                shows(win, pass.at)?;
            }
            if let Some(off) = read::disabled_at(win, pass.at)? {
                let name = if off.name.is_empty() { String::new() } else { format!(" \"{}\"", off.name) };
                return Err(fail("ELEMENT_DISABLED", format!("The {}{name} at that point is disabled, so nothing was done.", off.kind)));
            }
        }
        What::Focus | What::Taker(_) => {
            pass.into = post::focus_of(win);
            if let What::Taker(part) = what {
                if post::takes_keys(win) != Some(part) {
                    return Err(fail("NO_FOCUS", "The keyboard went elsewhere in the window, so nothing was sent."));
                }
                pass.into = part;
            }
            match by {
                By::Text(_) | By::Whole(_) if post::read_only(pass.into) => return Err(shows_only()),
                By::Text(text) | By::Whole(text) if breaks_a_line(win, text) && read::with_focus(win)?.is_some_and(|node| one_line(&node.element)) => return Err(would_send()),
                _ => {}
            }
            // A space or a line break presses a button that has the keyboard, and ticks a box
            if let By::Text(text) | By::Whole(text) = by
                && text.contains([' ', '\n', '\r'])
                && let Some(e) = read::with_keyboard(win, pass.into)?.filter(|e| ["button", "checkbox", "radio", "menuitem"].contains(&e.kind()))
            {
                return Err(fail("INVALID_ARGUMENT", format!("The keyboard is on the {} \"{}\", which a space or a line break in the text would press. Name the field that the text is for. Nothing was done.", e.kind(), e.name())));
            }
        }
        What::Held(e) => {
            if let Some(asks) = asks.filter(|asks| !read::lies_in(e, asks)) {
                return Err(blocked(&asks));
            }
            if !read::has_keyboard(win, e)? {
                return Err(fail("NO_FOCUS", "The keyboard is not in that control, so nothing was sent."));
            }
            pass.into = post::focus_of(win);
        }
        What::Control(record) => {
            let e = read::resolve(win, record, read::until())?;
            if let Some(asks) = asks.filter(|asks| !read::lies_in(&e, asks)) {
                return Err(blocked(&asks));
            }
            if !e.enabled() {
                return Err(fail("ELEMENT_DISABLED", format!("The {} is disabled, so nothing was done.", e.kind())));
            }
            match by {
                By::Itself | By::Keys => {}
                By::Pointer | By::PointerInto | By::Mouse { .. } => {
                    let Some([l, t, r, b]) = read::shown_part(win, &e) else { return Err(fail("NOT_IN_VIEW", NOT_DONE)) };
                    pass.at = ((l + r) / 2, (t + b) / 2);
                    if matches!(by, By::Mouse { .. }) {
                        shows(win, pass.at)?;
                    }
                    if let Some(over) = read::covering(win, &e, pass.at, matches!(by, By::PointerInto | By::Mouse { into: true }))? {
                        let name = if over.name.is_empty() { String::new() } else { format!(" \"{}\"", over.name) };
                        return Err(fail("ELEMENT_COVERED", format!("It is the {}{name}.", over.kind)));
                    }
                }
                By::Text(text) | By::Whole(text) => takes(win, record, &e, text, matches!(by, By::Whole(_)))?,
            }
            pass.into = e.hwnd().unwrap_or(win);
            pass.element = Some(e);
        }
    }
    Ok(pass)
}

/// The window that lies at a point of the screen in place of the one that is meant. A menu or list of an app can be a window with no tie to
/// its owner and has no title bar, while another window of the same program has one.
pub fn lies_there(win: Win, (x, y): (i32, i32)) -> Option<Win> {
    let there = Win::from(unsafe { WindowFromPoint(POINT { x, y }) }).top();
    let own = there == win || there.root() == win.root() || (there.app_pid() == win.app_pid() && !there.style().contains(WS_CAPTION));
    (!own || there.is_none()).then_some(there)
}
fn shows(win: Win, at: (i32, i32)) -> Outcome<()> {
    let Some(over) = lies_there(win, at) else { return Ok(()) };
    let title = over.text();
    Err(fail("COVERED", match (over.is_none(), title.is_empty()) {
        (true, _) => "Nothing was pressed. The point is on no window.".into(),
        (_, true) => format!("Nothing was pressed. A window of {} lies over that point.", over.program()),
        _ => format!("Nothing was pressed. \"{title}\" of {} lies over that point.", over.program()),
    }))
}

fn shows_only() -> super::desktop::Failure {
    fail("INVALID_ARGUMENT", "The box only shows its text and cannot be changed. Nothing was done.")
}
fn would_send() -> super::desktop::Failure {
    fail("INVALID_ARGUMENT", "The field takes one line, and a line break in it would send the form. Nothing was typed.")
}
fn breaks_a_line(win: Win, text: &str) -> bool {
    text.contains(['\n', '\r']) && win.class().starts_with("Chrome_WidgetWin_")
}
/// In a page's field for one line, Enter sends the form, also with Shift held
fn one_line(e: &Element) -> bool {
    e.kind() == "textbox" && e.framework() == "Chrome" && !e.takes_lines()
}

/// Whether text can be written there
fn takes(win: Win, record: &Record, e: &Element, text: &str, whole: bool) -> Outcome<()> {
    let kind = e.kind();
    // Letters choose a row of a list by its first ones, and fill nothing
    if ["button", "link", "checkbox", "radio", "tab", "menuitem", "image"].contains(&kind) || (whole && ["option", "row", "treeitem"].contains(&kind)) {
        return Err(fail("INVALID_ARGUMENT", format!("A {kind} takes no text. Nothing was done.")));
    }
    if e.hwnd().is_some_and(post::read_only) || e.only_shows() {
        return Err(shows_only());
    }
    if breaks_a_line(win, text) && one_line(e) {
        return Err(would_send());
    }
    // A date or a time on a page is made of parts, and each takes its own number
    if whole && e.framework() == "Chrome" && kind == "textbox" {
        let parts: Vec<String> = read::inside(win, record, read::until())?.iter().filter(|n| n.record.kind == "spinbutton").map(|n| format!("\"{}\"", n.record.name)).collect();
        if !parts.is_empty() {
            return Err(fail("INVALID_ARGUMENT", format!("The field is made of parts. Fill each one by its name: {}. Nothing was done.", parts.join(", "))));
        }
    }
    Ok(())
}
