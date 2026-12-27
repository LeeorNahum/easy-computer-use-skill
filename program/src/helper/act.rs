//! Acts on a control through UI Automation, which needs neither the front window nor the mouse, and says what was seen
//! of it afterwards.
use super::{
    change,
    desktop::{Ended, Outcome, Win, acting, fail, not_acted, pause, time_left, until_seen},
    gate::{self, By, Pass, What},
    post, read,
    uia::{Client, Element, Record},
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};
use windows::{Win32::UI::Accessibility::*, core::BSTR};

/// How long a result is watched for after an action
const SETTLE_MS: u64 = 500;

/// Characters of a terminal or document that are held against what it shows after a key
const OWN_TEXT: usize = 20_000;

/// What a control is asked to do
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Press,
    /// Opens what a row of File Explorer or a file dialog stands for, as a double click does
    OpenItem,
    /// Ticked or not, or the other way round from now
    Tick(Option<bool>),
    Select,
    /// Chosen as well, where a list lets several rows be chosen
    SelectToo,
    Open(bool),
    Set(String),
    /// Pages across and down, back when negative
    Scroll(i32, i32),
    /// To the end of what scrolls up and down, or to its beginning
    ScrollTo { end: bool },
    IntoView,
}

impl Do {
    pub fn from(p: &Value) -> Outcome<Do> {
        let wrong = |what: &str| fail("INVALID_ARGUMENT", what);
        Ok(match p["do"].as_str().unwrap_or("") {
            "press" => Do::Press,
            "toggle" => Do::Tick(p["value"].as_bool()),
            "select" => Do::Select,
            "expand" => Do::Open(true),
            "collapse" => Do::Open(false),
            "set" => Do::Set(match &p["value"] {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                _ => return Err(wrong("set needs a text or a number.")),
            }),
            "scroll" => {
                let pages = |at: usize| p["value"][at].as_i64().unwrap_or(0).clamp(-50, 50) as i32;
                match (pages(0), pages(1)) {
                    (0, 0) => return Err(wrong("scroll needs pages across or down.")),
                    (x, y) => Do::Scroll(x, y),
                }
            }
            "into_view" => Do::IntoView,
            other => return Err(wrong(&format!("Unknown action '{other}'."))),
        })
    }
}

fn no_way(e: &Element, what: &str) -> super::desktop::Failure {
    fail("NO_WAY", format!("The {} offers no way to {what}.", e.kind()))
}

/// Right before the app is changed, once the way to do it was found. A request that has ended meanwhile changes nothing any more.
fn go() -> Outcome<()> {
    acting("Nothing was done.")
}

/// Chooses a row before a key is sent to it, since apps act on the row that is chosen and not on the one with the focus. Returns whether
/// it was not chosen before.
pub fn choose_row(win: Win, record: &Record, e: &Element) -> Outcome<bool> {
    let other = ["option", "row", "treeitem"].contains(&e.kind()) && e.can().contains(&"select") && !e.state().contains(&"selected");
    if other {
        perform(win, record, &Do::Select)?;
    }
    Ok(other)
}

/// The classic list a row is in, which is what takes keys there
pub fn list_of(e: &Element) -> Option<Win> {
    let client = Client::get().ok()?;
    let mut above = client.parent(e).ok()?;
    for _ in 0..3 {
        let part = above?;
        if let Some(own) = part.hwnd() {
            let class = own.class().to_lowercase();
            return ["listbox", "listview", "treeview"].iter().any(|kind| class.contains(kind)).then_some(own);
        }
        above = client.parent(&part).ok()?;
    }
    None
}

/// Whether UI Automation would only change how a control looks. WPF ticks a box or a radio button that way and runs neither its command nor
/// its click. In a list that takes several rows, it leaves out what the list does with a click.
fn needs_hand(e: &Element) -> bool {
    e.framework() == "WPF" && ((e.can().contains(&"toggle") && ["checkbox", "button", "radio"].contains(&e.kind())) || e.kind() == "radio")
}
fn takes_several(e: &Element) -> bool {
    let list = e.pattern::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).and_then(|p| unsafe { p.CurrentSelectionContainer() }.ok());
    list.and_then(|list| unsafe { list.GetCurrentPatternAs::<IUIAutomationSelectionPattern>(UIA_SelectionPatternId) }.ok()).is_some_and(|list| unsafe { list.CurrentCanSelectMultiple() }.is_ok_and(|yes| yes.as_bool()))
}

/// How a classic button was pressed
fn button_message(taken: bool) -> &'static str {
    if taken { "button message" } else { MAY_BE_LOST }
}
/// The same where the press can have been lost, so that only what shows afterward says that it is done
const MAY_BE_LOST: &str = "button message that can be lost";

/// The one call into the app. Returns the name of the pattern used, for the log.
fn perform(win: Win, record: &Record, what: &Do) -> Outcome<&'static str> {
    let by = if let Do::Set(text) = what { By::Whole(text) } else { By::Itself };
    gate::through(win, What::Control(record), by, |pass| performed(pass, what))
}
fn performed(pass: &Pass, what: &Do) -> Outcome<&'static str> {
    let Some(e) = pass.element() else { return Err(fail("INTERNAL", "There is no control.")) };
    let can = e.can();
    let has = |word: &str| can.contains(&word);
    // A classic button of any sort takes a message for a click. UI Automation would hold the app until a dialog the button opens is closed,
    // and then nothing could read that dialog. A radio button that its app draws does nothing at all when it is asked to be chosen.
    let button = e.hwnd().is_some_and(|own| post::is_button(own) && ["button", "checkbox", "radio"].contains(&e.kind()));
    unsafe {
        match what {
            Do::Press if button => {
                Ok(button_message(post::press_button(pass)?))
            }
            Do::Select | Do::SelectToo if button && e.kind() == "radio" => {
                Ok(button_message(post::press_button(pass)?))
            }
            Do::Tick(want) if button && has("toggle") => {
                let Some(p) = e.pattern::<IUIAutomationTogglePattern>(UIA_TogglePatternId) else { return Err(no_way(e, "tick it")) };
                // One with a third state can take two
                let mut taken = true;
                for _ in 0..2 {
                    let before = p.CurrentToggleState()?.0;
                    if want.is_some_and(|want| before == i32::from(want)) {
                        break;
                    }
                    taken = post::press_button(pass)?;
                    let end = Instant::now() + Duration::from_millis(SETTLE_MS);
                    while p.CurrentToggleState()?.0 == before && Instant::now() < end {
                        pause(20);
                    }
                    if want.is_none() || p.CurrentToggleState()?.0 == before {
                        break;
                    }
                }
                Ok(button_message(taken))
            }
            Do::Press | Do::Tick(_) if needs_hand(e) => Err(no_way(e, "press it as a person does")),
            Do::Select | Do::SelectToo if needs_hand(e) && e.kind() == "radio" => Err(no_way(e, "press it as a person does")),
            Do::Press if e.framework() == "WPF" && ["option", "row"].contains(&e.kind()) && takes_several(e) => Err(no_way(e, "press it as a person does")),
            Do::Press => {
                // A click on a row or a tab selects it. Pressing it can mean more, such as opening the file it stands for.
                if ["option", "row", "treeitem", "tab", "radio"].contains(&e.kind()) && has("select") {
                    // A row that is chosen while the keyboard stays elsewhere would have the next key act on something else
                    if e.framework() == "WPF" && e.takes_focus() && !e.ask_focus() {
                        return Err(no_way(e, "give it the keyboard"));
                    }
                    return performed(pass, &Do::Select);
                }
                if has("press") && let Some(p) = e.pattern::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
                    go()?;
                    // WPF hands what was typed into a field to the app when the focus leaves the field, as a person's click makes it do
                    if e.framework() == "WPF" && e.takes_focus() {
                        e.ask_focus();
                    }
                    p.Invoke()?;
                    return Ok("invoke");
                }
                if has("toggle") && let Some(p) = e.pattern::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
                    { go()?; p.Toggle()? };
                    return Ok("toggle");
                }
                if has("select") && let Some(p) = e.pattern::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
                    { go()?; p.Select()? };
                    return Ok("select");
                }
                if has("expand") && let Some(p) = e.pattern::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId) {
                    if e.state().contains(&"expanded") { { go()?; p.Collapse()? } } else { { go()?; p.Expand()? } }
                    return Ok("expand");
                }
                Err(no_way(e, "press it"))
            }
            Do::OpenItem => {
                let Some(p) = e.pattern::<IUIAutomationInvokePattern>(UIA_InvokePatternId).filter(|_| has("press") && e.framework() == "DirectUI") else {
                    return Err(no_way(e, "open it"));
                };
                { go()?; p.Invoke()? };
                Ok("open")
            }
            Do::Tick(want) => {
                let Some(p) = e.pattern::<IUIAutomationTogglePattern>(UIA_TogglePatternId).filter(|_| has("toggle")) else {
                    return Err(no_way(e, "tick it"));
                };
                let on = |p: &IUIAutomationTogglePattern| p.CurrentToggleState().map(|s| s.0);
                match want {
                    None => { go()?; p.Toggle()? },
                    Some(want) => {
                        let want = i32::from(*want);
                        let before = on(&p)?;
                        if before != want {
                            { go()?; p.Toggle()? };
                            // Some apps show the tick a moment later. A box that has not moved is never pressed again, and one with
                            // a third state only once it has reached that.
                            let end = Instant::now() + Duration::from_millis(SETTLE_MS);
                            let mut now = on(&p)?;
                            while now == before && Instant::now() < end {
                                pause(20);
                                now = on(&p)?;
                            }
                            if now != before && now != want {
                                { go()?; p.Toggle()? };
                            }
                        }
                    }
                }
                Ok("toggle")
            }
            Do::Select | Do::SelectToo => {
                let Some(p) = e.pattern::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).filter(|_| has("select")) else {
                    return Err(no_way(e, "select it"));
                };
                go()?;
                // The next key goes to the row, as after a person's click
                if e.framework() == "WPF" && e.takes_focus() {
                    e.ask_focus();
                }
                let several = || p.CurrentSelectionContainer().ok().and_then(|list| list.GetCurrentPatternAs::<IUIAutomationSelectionPattern>(UIA_SelectionPatternId).ok()).is_some_and(|list| list.CurrentCanSelectMultiple().is_ok_and(|yes| yes.as_bool()));
                super::stage::trace(&format!("chosen too: {}, several: {}", *what == Do::SelectToo, several()));
                if *what != Do::SelectToo || (!several() && p.AddToSelection().is_err()) { p.Select()? } else if several() { p.AddToSelection()? }
                // The list, or the box that opens it, is a window of its own in a classic app, a few levels up at most
                let mut above = Client::get()?.parent(e)?;
                for _ in 0..3 {
                    let Some(part) = above else { break };
                    if let Some(own) = part.hwnd() {
                        let class = own.class().to_lowercase();
                        if class.contains("combobox") {
                            post::combo_changed(own);
                            return Ok("select and tell the box's app");
                        }
                        if ["listbox", "listview", "treeview"].iter().any(|kind| class.contains(kind)) && !class.contains("combo") {
                            // The other two tell their app by themselves
                            if class.contains("listbox") {
                                post::list_changed(own);
                            }
                            post::give_focus(own);
                            return Ok("select and tell");
                        }
                    }
                    above = Client::get()?.parent(&part)?;
                }
                Ok("select")
            }
            Do::Open(open) => {
                let Some(p) = e.pattern::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId).filter(|_| has("expand")) else {
                    return Err(no_way(e, "open or close it"));
                };
                if *open { { go()?; p.Expand()? } } else { { go()?; p.Collapse()? } }
                Ok("expand")
            }
            Do::Set(text) => {
                if has("set_number") && let Some(p) = e.pattern::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId) {
                    let number: f64 = text.trim().parse().map_err(|_| fail("INVALID_ARGUMENT", format!("The {} takes a number.", e.kind())))?;
                    let (low, high) = (p.CurrentMinimum()?, p.CurrentMaximum()?);
                    if !(low..=high).contains(&number) {
                        return Err(fail("INVALID_ARGUMENT", format!("The {} takes a number from {low} to {high}.", e.kind())));
                    }
                    go()?;
                    // Many pages take what a field holds only once the focus leaves it
                    if e.framework() == "Chrome" && e.kind() == "spinbutton" {
                        super::stage::attend(pass.win());
                        e.take_focus();
                    }
                    p.SetValue(number)?;
                    return Ok("number");
                }
                let Some(p) = e.pattern::<IUIAutomationValuePattern>(UIA_ValuePatternId).filter(|_| has("set")) else {
                    return Err(no_way(e, "set its value"));
                };
                if let Some(edit) = e.hwnd().filter(|win| post::is_edit(*win)) {
                    post::fill_edit(pass, text)?;
                    post::go_on_in_edit(edit);
                    return Ok("edit");
                }
                go()?;
                if e.framework() == "WPF" && e.takes_focus() {
                    e.ask_focus();
                }
                p.SetValue(&BSTR::from(text.as_str()))?;
                // The box itself, or the text in it
                let combo = |e: &Element| e.hwnd().filter(|own| own.class().to_lowercase().contains("combobox"));
                if let Some(combo) = combo(e).or_else(|| Client::get().ok()?.parent(e).ok()?.as_ref().and_then(combo)) {
                    post::combo_changed(combo);
                }
                e.caret_to_end();
                Ok("value")
            }
            Do::Scroll(x, y) => {
                let Some(p) = e.pattern::<IUIAutomationScrollPattern>(UIA_ScrollPatternId).filter(|_| has("scroll")) else {
                    return Err(no_way(e, "scroll it"));
                };
                let step = |n: i32| match n.signum() {
                    1 => ScrollAmount_LargeIncrement,
                    -1 => ScrollAmount_LargeDecrement,
                    _ => ScrollAmount_NoAmount,
                };
                for at in 0..x.abs().max(y.abs()) {
                    go()?;
                p.Scroll(step(if at < x.abs() { *x } else { 0 }), step(if at < y.abs() { *y } else { 0 }))?;
                }
                Ok("scroll")
            }
            Do::ScrollTo { end } => {
                let Some(p) = e.pattern::<IUIAutomationScrollPattern>(UIA_ScrollPatternId).filter(|_| has("scroll")) else {
                    return Err(no_way(e, "scroll it"));
                };
                // Minus one leaves the other direction as it is
                go()?;
                p.SetScrollPercent(-1.0, if *end { 100.0 } else { 0.0 })?;
                Ok("scroll to")
            }
            Do::IntoView => {
                let Some(p) = e.pattern::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId).filter(|_| has("into_view")) else {
                    return Err(no_way(e, "bring it into view"));
                };
                go()?;
                p.ScrollIntoView()?;
                Ok("into_view")
            }
        }
    }
}

/// What can be seen of a control: its state, its value, and how far it is scrolled
#[derive(Clone, Debug, PartialEq)]
struct Look {
    state: Vec<&'static str>,
    value: Option<String>,
    /// The same to the character, to hold against what was asked
    raw: Option<String>,
    name: String,
    scrolled: Option<(i64, i64)>,
    place: Option<[i32; 4]>,
}
impl Look {
    fn at(e: &Element) -> Look {
        let scrolled = e.can().contains(&"scroll").then(|| e.pattern::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)).flatten().map(|p| unsafe {
            let hundredths = |percent: windows::core::Result<f64>| percent.map_or(-1, |n| (n * 100.0).round() as i64);
            (hundredths(p.CurrentHorizontalScrollPercent()), hundredths(p.CurrentVerticalScrollPercent()))
        });
        Look { state: e.state(), value: e.value(), raw: e.raw_value(), name: e.name(), scrolled, place: e.rect() }
    }
    /// Whether it differs in anything an action can have caused. The focus moves for other reasons too.
    fn moved(&self, now: &Look) -> bool {
        let plain = |look: &Look| look.state.iter().filter(|s| **s != "focused").copied().collect::<Vec<_>>();
        plain(self) != plain(now) || self.value != now.value || self.raw != now.raw || self.name != now.name || self.scrolled != now.scrolled || self.place != now.place
    }
    fn json(&self) -> Value {
        let mut v = json!({ "state": self.state, "name": self.name });
        if let Some(value) = &self.value {
            v["value"] = json!(value);
        }
        if let Some((x, y)) = self.scrolled {
            v["scrolled"] = json!([x as f64 / 100.0, y as f64 / 100.0]);
        }
        v
    }
}

/// What takes the keys, as it was before them. A change of it is a sign that they arrived, which a change elsewhere in the window is not: a clock
/// goes on by itself.
pub struct Own {
    element: Element,
    look: Look,
    /// What a terminal or a document shows, which is no value of it
    text: Option<String>,
    caret: Option<(usize, usize, String)>,
}
impl Own {
    /// What has the focus in a window that is in front. A page tells it late to whoever asks Windows, so it is asked itself.
    pub fn in_front(win: Win) -> Outcome<Own> {
        let page = if win.class().starts_with("Chrome_WidgetWin_") { read::with_focus(win)?.map(|node| node.element) } else { None };
        match page {
            Some(element) => Ok(Own::of(element)),
            // Right after the window came forward, the focus can still be on its way to where it belongs
            None => {
                let client = Client::get()?;
                let mut had = client.focused()?;
                for _ in 0..6 {
                    pause(40);
                    let now = client.focused()?;
                    if now.rid() == had.rid() {
                        break;
                    }
                    had = now;
                }
                Ok(Own::of(had))
            }
        }
    }
    pub fn of(element: Element) -> Own {
        Own { look: Look::at(&element), text: read::own_text(&element, false, OWN_TEXT), caret: element.is_field().then(|| element.caret()).flatten(), element }
    }
    pub fn rid(&self) -> String {
        self.element.rid()
    }
    /// The text of a newer Windows app it lies in, as in Notepad, or None. Such a one reads keys late, and then several that wait each become
    /// the last one, or lose their Shift. It takes text by message.
    pub fn rich_text(&self) -> Option<Win> {
        self.element.host().filter(|host| host.class().contains("RichEditD2D"))
    }
    /// The same for a field those apps draw themselves, which takes nothing by message
    pub fn drawn_field(&self) -> Option<Element> {
        self.element.host().filter(|host| post::is_island(*host)).map(|_| self.element.clone())
    }
    /// Whether it changed, or is gone. A window, or a page as a whole, takes no text, and its name and its address change by themselves. So
    /// they only say that a key arrived, by how far they are scrolled.
    pub fn moved(&self, typed: bool) -> bool {
        let now = match Client::get().and_then(|client| client.fresh(&self.element)) {
            Ok(now) => now,
            Err(error) => return error.code == "ELEMENT_STALE",
        };
        if self.text != read::own_text(&now, false, OWN_TEXT) {
            return true;
        }
        let look = Look::at(&now);
        let whole = ["window", "pane", "document", "group", "custom"].contains(&self.element.kind()) && !self.element.can().contains(&"set");
        if whole { !typed && self.look.scrolled != look.scrolled } else { self.look.moved(&look) }
    }
    /// Whether the caret, or what is chosen, went somewhere, or stands where the key would put it. Nothing else shows what such a key did.
    pub fn caret_says(&self, key: u16, held: post::Held) -> bool {
        let Some(now) = Client::get().and_then(|client| client.fresh(&self.element)).ok().and_then(|e| e.caret()) else { return false };
        self.caret.as_ref().is_some_and(|was| (was.0, was.1) != (now.0, now.1)) || stands_as(key, held, &now)
    }
    /// Remembers what our text left in a field, so that the rest of its row is still known
    pub fn left(&self, secret: bool) {
        if let Ok(now) = Client::get().and_then(|client| client.fresh(&self.element)) {
            read::put_there(&self.rid(), self.look.value.as_deref().unwrap_or(""), now.value().as_deref().unwrap_or(""), secret);
        }
    }
    /// How much of a typed text a field holds, when it does not hold all of it: the characters that are there, and those of the whole text. A
    /// slow app goes on putting them in after it was asked, so this waits for as long as more come. None when all of it is there, and when
    /// that cannot be told, as when the field cannot be read or the focus went on to the next one.
    pub fn part_of(&self, typed: &str, longest: Duration, here: impl Fn() -> bool) -> Option<(usize, usize)> {
        // A whole page takes letters as commands, and what it holds is its address
        if !self.element.is_field() || (self.element.kind() == "document" && self.element.framework() == "Chrome") {
            return None;
        }
        let held = |look: &Look| look.raw.clone().or_else(|| look.value.clone());
        let was = held(&self.look)?;
        let client = Client::get().ok()?;
        let (end, mut seen, mut grew) = (Instant::now() + longest, was.clone(), Instant::now());
        loop {
            let now = held(&Look::at(&client.fresh(&self.element).ok()?))?;
            let part = part_there(&was, &now, typed)?;
            if now != seen {
                (seen, grew) = (now, Instant::now());
            }
            if grew.elapsed() > Duration::from_millis(STOPPED_MS) || Instant::now() >= end || time_left() < 2500 {
                return here().then_some(part);
            }
            pause(60);
        }
    }
    /// Who it is and what it shows now, for the answer
    pub fn tell(&self, win: Win, answer: &mut Value) {
        let Ok(client) = Client::get() else { return };
        let Ok(now) = client.fresh(&self.element) else { return };
        if let Ok(record) = read::exact(client, win, &now, &now.rid(), Instant::now() + Duration::from_millis(SETTLE_MS)) {
            (answer["ownIs"], answer["now"]) = (record.json(), Look::at(&now).json());
            answer["ownWas"] = json!(self.look.name);
        }
    }
}

/// Whether the caret stands where a key puts it, in a text of one line or of several
fn stands_as(key: u16, held: post::Held, (from, to, text): &(usize, usize, String)) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let letters: Vec<char> = text.trim_end_matches(['\r', '\n']).chars().collect();
    let (from, to, all) = (*from, *to, letters.len());
    let breaks = |at: Option<&char>| at.is_none_or(|c| matches!(c, '\r' | '\n'));
    let begins = |at: usize| if held.control { at == 0 } else { at == 0 || breaks(letters.get(at - 1)) };
    let ends = |at: usize| if held.control { at >= all } else { breaks(letters.get(at)) };
    match VIRTUAL_KEY(key) {
        VK_A if held.control => from == 0 && to >= all,
        VK_HOME => begins(from) && (held.shift || from == to),
        VK_END => ends(to) && (held.shift || from == to),
        VK_LEFT => from == 0 && to == 0,
        VK_RIGHT => from >= all && to >= all,
        _ => false,
    }
}

/// How long a field that holds a part of a text may stay as it is before the rest is waited for no longer
const STOPPED_MS: u64 = 900;

/// How many characters of a typed text stand in a field, and how many it has, or None when all of it is there. An app can add to what is typed,
/// such as brackets, spaces or a capital, and that is no part that is missing.
fn part_there(was: &str, now: &str, typed: &str) -> Option<(usize, usize)> {
    let bare = |text: &str| -> Vec<char> { text.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect() };
    let (was, now, whole) = (bare(was), bare(now), bare(typed));
    if whole.is_empty() {
        return None;
    }
    let times = |all: &[char]| all.windows(whole.len()).filter(|part| *part == whole).count();
    // Text that took the place of what was chosen can be the same as before
    if times(&now) > times(&was) || (now.len() <= was.len() && times(&now) > 0) {
        return None;
    }
    // What came in between the beginning and the end that stayed as they were
    let front = was.iter().zip(&now).take_while(|(a, b)| a == b).count();
    let back = was[front..].iter().rev().zip(now[front..].iter().rev()).take_while(|(a, b)| a == b).count();
    let mut came = now[front..now.len() - back].iter();
    let mut there = 0;
    for (at, letter) in typed.chars().enumerate().filter(|(_, c)| !c.is_whitespace()) {
        if !letter.to_lowercase().all(|low| came.any(|c| *c == low)) {
            return Some((there, typed.chars().count()));
        }
        there = at + 1;
    }
    None
}

/// Whether the control shows what was asked of it. None when it cannot show that.
fn holds(what: &Do, look: &Look, secret: bool) -> Option<bool> {
    let is = |word: &str| look.state.contains(&word);
    let lines = |text: &str| text.replace("\r\n", "\n").replace('\r', "\n");
    match what {
        Do::Tick(Some(want)) => Some((is("checked") || is("pressed")) == *want && !is("mixed")),
        Do::Select | Do::SelectToo => Some(is("selected")),
        Do::Open(open) => Some(is("expanded") == *open),
        Do::Set(_) if secret => None,
        // Some fields end what they hold with a line break of their own
        Do::Set(text) => look.raw.as_ref().or(look.value.as_ref()).map(|now| lines(now) == lines(text) || lines(now).strip_suffix('\n') == Some(lines(text).as_str()) || matches!((now.parse::<f64>(), text.trim().parse::<f64>()), (Ok(a), Ok(b)) if a == b)),
        _ => None,
    }
}

/// The answer for a control that shows already what is wanted of it
pub fn is_so(e: &Element, what: &Do) -> Option<Value> {
    let look = Look::at(e);
    (holds(what, &look, false) == Some(true)).then(|| json!({ "state": "done", "already": true, "now": look.json() }))
}
/// Whether a control shows what a real click was to bring about: that it is ticked or not, or chosen
pub fn came_out(e: &Element, want: bool) -> Option<bool> {
    let e = Client::get().ok()?.fresh(e).ok()?;
    let what = if e.can().contains(&"toggle") { Do::Tick(Some(want)) } else { Do::Select };
    holds(&what, &Look::at(&e), false)
}

/// What a control shows now, as answers give it
pub fn shows(e: &Element) -> Option<Value> {
    Client::get().ok()?.fresh(e).ok().map(|e| Look::at(&e).json())
}

/// The visible top-level windows of an app: those of its process, and those that belong to this window though another process shows them, as
/// Chromium has it with its file dialogs
pub fn windows_of(win: Win) -> HashSet<Win> {
    let (pid, root) = (win.pid(), win.root());
    // The shadow of a menu is a window too
    let told = |w: &Win| !w.class().to_lowercase().contains("tooltip") && w.class() != "SysShadow";
    Win::all().into_iter().filter(|w| (w.pid() == pid || w.root() == root) && w.visible() && told(w)).collect()
}

/// Does one thing to one control, once. The answer's state is not_started, done or unsure.
pub fn act(win: Win, target: &Record, what: Do) -> Outcome {
    act_near(win, target, what, false)
}
/// The same, and `near` also tells what changed around the control
pub fn act_near(win: Win, target: &Record, what: Do, near: bool) -> Outcome {
    let until = read::until();
    let element = read::resolve(win, target, until)?;
    let before = Look::at(&element);
    if holds(&what, &before, target.secret) == Some(true) {
        return Ok(json!({ "state": "done", "already": true, "now": before.json() }));
    }
    // Whoever presses a radio button wants it chosen
    let wants = if matches!(what, Do::Press) && element.kind() == "radio" && element.can().contains(&"select") { Do::Select } else { what.clone() };
    let around = near.then(|| change::before(win, Some(&element)).ok()).flatten();
    let open = windows_of(win);
    let new_windows = || windows_of(win).difference(&open).copied().collect::<Vec<Win>>();

    // Windows can hold a press until the dialog it opened is closed, so a new window ends the wait as well
    let (pressed, asked) = (target.clone(), what.clone());
    let new = || Some(new_windows()).filter(|new| !new.is_empty());
    let (mut way, mut held, mut opened) = (None, false, Vec::new());
    // Leaving a field can have a WPF app show a message, and then nothing was done yet
    let wpf = element.framework() == "WPF";
    // An entry of an open menu is pressed as it is, since the menu can close when the entry is asked to take the focus.
    if wpf && element.kind() != "menuitem" && element.takes_focus() && !element.focused() && !needs_hand(&element) && matches!(what, Do::Press | Do::Select | Do::SelectToo | Do::Set(_)) {
        gate::may(win, What::Control(target), if let Do::Set(text) = &what { By::Whole(text) } else { By::Itself })?;
        element.ask_focus();
        gate::free(win)?;
    }
    match until_seen("The app", time_left() - 800, wpf, move || perform(win, &pressed, &asked), new) {
        Ok(Ended::Returned(used)) => way = Some(used),
        Ok(Ended::Seen(new)) => (held, opened) = (true, new),
        // The gate refused it, or the control has no such way
        Err(error) if error.data["refused"] == true => return Err(error),
        Err(error) if matches!(error.code.as_str(), "NO_WAY" | "INVALID_ARGUMENT") => {
            not_acted();
            return Err(error);
        }
        // A press can close the window it is in, and Windows then says only that the control is gone
        Err(_) if !win.exists() => return Ok(json!({ "state": "done", "changed": true, "gone": true })),
        // Any other failure can come after the app acted
        Err(error) => {
            let now = if error.code == "TIMEOUT" { None } else { Client::get()?.fresh(&element).ok().map(|e| Look::at(&e)) };
            let shows = now.as_ref().and_then(|look| holds(&wants, look, target.secret)) == Some(true);
            return Ok(json!({ "state": if shows { "done" } else { "unsure" }, "why": error.message, "now": now.map(|look| look.json()) }));
        }
    }

    // A dialog can stop the app from answering about the control, so that is only asked when nothing opened
    let settled = until.min(Instant::now() + Duration::from_millis(SETTLE_MS));
    let mut now = None;
    let mut gone = false;
    let mut nearby = json!({});
    // What was set is read back even when a list of suggestions opened
    while opened.is_empty() || (!held && now.is_none() && !gone && !matches!(what, Do::Press | Do::OpenItem | Do::Open(_))) {
        let mut seen = false;
        match Client::get()?.fresh(&element) {
            Ok(e) => {
                let look = Look::at(&e);
                seen = holds(&wants, &look, target.secret) == Some(true) || before.moved(&look);
                now = Some(look);
            }
            Err(error) if error.code == "ELEMENT_STALE" => (gone, seen) = (true, true),
            Err(_) => {}
        }
        if let Some(around) = &around {
            nearby = around.now(Some(&target.rid));
            seen |= nearby != json!({});
        }
        if seen && opened.is_empty() {
            opened = new_windows();
        }
        if seen || !opened.is_empty() || Instant::now() >= settled {
            break;
        }
        pause(40);
        opened = new_windows();
    }
    let changed = now.as_ref().is_some_and(|look| before.moved(look)) || gone || !opened.is_empty();
    let shown = now.as_ref().and_then(|look| holds(&wants, look, target.secret));
    // The app took the call. A control that can show the outcome and does not may still do so later, so that is unsure.
    let state = if shown == Some(false) && !changed { "unsure" } else { "done" };
    let mut answer = json!({ "state": state, "way": way, "changed": changed, "delivered": way != Some(MAY_BE_LOST) });
    if let Some(look) = now.as_ref().filter(|_| !gone) {
        answer["now"] = look.json();
    }
    if let Some(as_asked) = shown {
        answer["asAsked"] = json!(as_asked);
    }
    // A page can ask something because of this, and shows nothing of it until that is answered
    if state == "unsure" && let Some(asks) = read::page_asks(win) {
        answer["why"] = json!(gate::page_question(&asks));
    }
    if let (Do::Set(_), Some(look)) = (&what, now.as_ref().filter(|_| !gone)) {
        read::put_there(&target.rid, before.value.as_deref().unwrap_or(""), look.value.as_deref().unwrap_or(""), target.secret);
    }
    if nearby != json!({}) {
        answer["around"] = nearby;
    } else if around.as_ref().is_some_and(change::Look::cut) {
        answer["around"] = json!({ "cut": true });
    }
    if gone {
        answer["gone"] = json!(true);
    }
    if held {
        answer["held"] = json!(true);
    }
    if !opened.is_empty() {
        answer["opened"] = opened.iter().map(|w| json!({ "hwnd": w.0, "title": w.text() })).collect();
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::{part_there, post::Held, stands_as};
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    #[test]
    fn a_key_for_the_caret_is_done_when_the_caret_stands_there() {
        let is = |key: VIRTUAL_KEY, control: bool, shift: bool, from: usize, to: usize, text: &str| stands_as(key.0, Held { control, shift, ..Held::default() }, &(from, to, text.to_string()));
        assert!(is(VK_A, true, false, 0, 5, "hello") && is(VK_A, true, false, 0, 0, "") && !is(VK_A, true, false, 1, 5, "hello"));
        assert!(is(VK_END, false, false, 5, 5, "hello") && !is(VK_END, false, false, 0, 5, "hello") && is(VK_END, false, true, 0, 5, "hello"));
        assert!(is(VK_END, false, false, 3, 3, "one\ntwo") && !is(VK_END, true, false, 3, 3, "one\ntwo") && is(VK_HOME, false, false, 4, 4, "one\ntwo"));
        assert!(is(VK_LEFT, false, false, 0, 0, "x") && !is(VK_LEFT, false, false, 1, 1, "x") && !is(VK_ESCAPE, false, false, 0, 0, "x"));
    }

    #[test]
    fn a_part_of_a_typed_text_is_counted() {
        assert_eq!(part_there("", "hel", "hello"), Some((3, 5)));
        assert_eq!(part_there("hello ", "hello he", "hello"), Some((2, 5)), "the same word stood there before");
        assert_eq!(part_there("a  z", "a two w z", "two words"), Some((5, 9)), "in the middle of a text");
        assert_eq!(part_there("", "", "hello"), Some((0, 5)));
        assert_eq!(part_there("", "1234567890", "123456789012"), Some((10, 12)), "a field that takes no more");
    }
    #[test]
    fn what_an_app_adds_to_a_text_is_no_part_that_is_missing() {
        assert_eq!(part_there("", "hello", "hello"), None);
        assert_eq!(part_there("abc", "abd", "abd"), None, "it took the place of what was chosen");
        assert_eq!(part_there("aa", "aaa", "a"), None);
        assert_eq!(part_there("", "(555) 123-4567", "5551234567"), None);
        assert_eq!(part_there("", "Hello world.", "hello world"), None);
        assert_eq!(part_there("", "if (a) {\n    b()\n}", "if (a) {\nb()"), None);
        assert_eq!(part_there("say ", "say one\ntwo", "one\ntwo"), None);
    }
}
