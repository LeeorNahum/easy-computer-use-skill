//! What is different after an action: the part of a window around a control, looked at before and after.
use super::{
    desktop::{Outcome, Win, lock, pause},
    read::{self, Fetch},
    uia::{Client, Element, Record},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

/// Levels above a control that belong to its surroundings
const UP: usize = 3;
/// How much of a window one look takes in, and how long it may take
const MOST: usize = 250;
const LOOK_MS: u64 = 350;
/// How long it may take to know what is named to its end, which is a moment unless the PC is busy
const NAMED_MS: u64 = 2000;
/// Lines of a terminal or document that are told
const LINES: usize = 20;
/// How many of each kind of change are told
const TOLD: usize = 6;

/// Looks that wait for a step another helper does, by their number
static WAITING: LazyLock<Mutex<(u64, HashMap<u64, Asked>)>> = LazyLock::new(Mutex::default);

/// What was looked at, and what a click on it is to bring about, when that is known
struct Asked {
    look: Look,
    target: Option<Record>,
    spot: Option<Spot>,
    want: Option<bool>,
}

/// `ui.look`: looks at a window, or around a control, before a step with the real mouse and keyboard
pub fn begin(win: Win, target: Option<Record>, drags: bool, want: Option<bool>) -> Outcome {
    let control = target.as_ref().map(|record| read::resolve(win, record, read::until())).transpose()?;
    let (target_none, target_secret) = (target.is_none(), target.as_ref().is_some_and(|t| t.secret));
    let look = before(win, control.as_ref())?;
    let spot = control.as_ref().filter(|_| drags).and_then(Spot::of);
    // Asked before the lock, since others in this app wait for that while it does not answer
    let secret = target_secret || (target_none && read::secret_focus(win));
    let mut waiting = lock(&WAITING);
    waiting.0 += 1;
    let id = waiting.0;
    // A step that never came to its end leaves its look behind
    waiting.1.retain(|old, _| old + 50 > id);
    waiting.1.insert(id, Asked { look, target, spot, want });
    Ok(json!({ "look": id, "secret": secret }))
}
/// `ui.changes`: what is different since that look
pub fn since(win: Win, id: u64) -> Outcome {
    let Some(Asked { look, target, spot, want }) = lock(&WAITING).1.remove(&id) else { return Ok(json!({})) };
    let (around, own) = apart(look.changes(None, Instant::now() + Duration::from_millis(600)), target.as_ref().map(|t| t.rid.as_str()));
    let there = |record: &Record| match read::resolve(win, record, read::until()) {
        Ok(e) => Some(e),
        // A page can make a card anew where it was dropped
        Err(error) if spot.is_some() => read::resolve(win, &Record::from(error.data.get("like").or(error.data.get("now"))?), read::until()).ok(),
        Err(_) => None,
    };
    let mut now = target.as_ref().and_then(there);
    let mut moved = false;
    if let (Some(spot), Some(target)) = (&spot, &target) {
        let end = Instant::now() + Duration::from_millis(500);
        loop {
            moved = now.as_ref().and_then(Spot::of).is_some_and(|now| spot.left_for(&now));
            if moved || Instant::now() >= end {
                break;
            }
            super::desktop::pause(60);
            now = there(target);
        }
    }
    // It can take a moment to show
    let mut came = None;
    if let (Some(want), Some(e)) = (want, &now) {
        let end = Instant::now() + Duration::from_millis(600);
        loop {
            came = super::act::came_out(e, want);
            if came != Some(false) || Instant::now() >= end {
                break;
            }
            super::desktop::pause(40);
        }
    }
    Ok(json!({ "around": around, "now": now.and_then(|e| super::act::shows(&e)), "changed": own || moved, "asAsked": came }))
}

/// Where a control lies among those beside it, which tells whether it was dragged somewhere
struct Spot {
    holder: String,
    corner: (i32, i32),
    beside: Vec<(String, (i32, i32))>,
}
impl Spot {
    fn of(e: &Element) -> Option<Spot> {
        const BESIDE: usize = 6;
        let client = Client::get().ok()?;
        let corner = |e: &Element| e.rect().map(|[left, top, ..]| (left, top));
        let above = client.parent(e).ok()??;
        let (rid, all) = (e.rid(), client.children(&above).ok()?);
        let at = all.iter().position(|one| one.rid() == rid)?;
        let near = &all[at.saturating_sub(BESIDE)..(at + BESIDE + 1).min(all.len())];
        Some(Spot { holder: above.rid(), corner: corner(e)?, beside: near.iter().filter(|one| one.rid() != rid).filter_map(|one| Some((one.rid(), corner(one)?))).collect() })
    }
    /// Whether it lies in something else now, or somewhere else among the same ones. Where all of them moved alike, only the window moved or
    /// what they lie in was scrolled, and with none beside it that cannot be told.
    fn left_for(&self, now: &Spot) -> bool {
        if self.holder != now.holder {
            return true;
        }
        let by = |was: (i32, i32), is: (i32, i32)| (is.0 - was.0, is.1 - was.1);
        let own = by(self.corner, now.corner);
        let mut others = self.beside.iter().filter_map(|(rid, was)| now.beside.iter().find(|(one, _)| one == rid).map(|(_, is)| by(*was, *is))).peekable();
        own != (0, 0) && others.peek().is_some() && others.all(|other| other != own)
    }
}
/// Takes a control itself out of what changed around it, and says whether it was among that
pub fn apart(mut around: Value, rid: Option<&str>) -> (Value, bool) {
    let Some(changed) = around.get_mut("changed").and_then(Value::as_array_mut) else { return (around, false) };
    let own = changed.iter().position(|c| c["rid"].as_str() == rid).map(|at| changed.remove(at)).is_some();
    if changed.is_empty() {
        around.as_object_mut().expect("changes are an object").remove("changed");
    }
    (around, own)
}

#[derive(Clone)]
struct Seen {
    element: Element,
    record: Record,
    state: Vec<String>,
    value: Option<String>,
    /// What a terminal or a document shows
    text: Option<String>,
}

impl Seen {
    /// What it is and shows, without what stands around it, which changes on its own
    fn shows(&self) -> (&str, &str, bool, &[String], Option<&str>, Option<&str>) {
        (&self.record.kind, &self.record.name, self.record.secret, &self.state, self.value.as_deref(), self.text.as_deref())
    }
}

/// A part of a window as it was at one moment
pub struct Look {
    win: Win,
    root: Element,
    rid: String,
    seen: Vec<(String, Seen)>,
    whole: bool,
    /// The time ran out or the app failed to give a part, so a change can be missing
    cut: bool,
}

/// The focus and what is in view change for many reasons, so they are no change to tell of
fn plain(state: Vec<&'static str>) -> Vec<String> {
    state.into_iter().filter(|s| !matches!(*s, "focused" | "out of view")).map(String::from).collect()
}

fn take(client: &Client, win: Win, root: Element, rid: String) -> Look {
    let until = Instant::now() + Duration::from_millis(LOOK_MS);
    let (nodes, end) = read::nodes_under(client, root.clone(), rid.clone(), MOST, until, Fetch::Each);
    // The frame of a window follows its content and says nothing of its own
    let frame = |n: &&read::Node| ["titlebar", "scrollbar", "thumb", "separator", "window"].contains(&n.record.kind.as_str());
    // A dialog is a window of its own and told of as one, though it hangs under its owner here. A window inside another, such as the
    // content of a Store app or a document in its frame, is part of this one.
    let mut dialog: Option<usize> = None;
    // The menu in the corner of the title bar is the window's own and comes and goes with the frame
    let mut corner: Option<usize> = None;
    let own = |n: &&read::Node| {
        if corner.is_some_and(|depth| n.depth > depth) {
            return false;
        }
        corner = (n.record.aid == "SystemMenuBar").then_some(n.depth);
        if corner.is_some() {
            return false;
        }
        if dialog.is_some_and(|depth| n.depth > depth) {
            return false;
        }
        dialog = (n.depth > 0 && n.record.kind == "window" && n.element.hwnd().is_some_and(|part| part.top() == part)).then_some(n.depth);
        true
    };
    let seen = nodes.iter().filter(own).filter(|n| !frame(n)).map(|n| (n.record.rid.clone(), Seen { element: n.element.clone(), record: n.record.clone(), state: plain(n.element.state()), value: n.element.value(), text: read::own_text(&n.element, false, 20_000) })).collect();
    Look { win, root, rid, seen, whole: end == read::End::Whole, cut: matches!(end, read::End::Time | read::End::Failed) }
}

/// The lines of a text after those it shares with an earlier one. A terminal has moved up by some lines when it is full.
fn new_lines(was: &str, now: &str) -> String {
    let (was, now): (Vec<&str>, Vec<&str>) = (was.lines().collect(), now.lines().collect());
    let shared = (0..was.len()).map(|from| was[from..].iter().zip(&now).take_while(|(a, b)| a == b).count()).max().unwrap_or(0);
    let lines = &now[shared..];
    lines[lines.len().saturating_sub(LINES)..].join("\n")
}

/// Up to this many points of the screen, a window is looked at whole
const SMALL: i64 = 800 * 600;
/// The surroundings of a control, or the whole window without one
pub fn before(win: Win, control: Option<&Element>) -> Outcome<Look> {
    let client = Client::get()?;
    let mut root = match control {
        Some(control) => control.clone(),
        None => client.window(win)?,
    };
    // In a small window, such as a wizard, a button in one corner changes what stands in all the others
    let [_, _, wide, high] = win.seen_rect();
    if control.is_some() && !win.minimized() && i64::from(wide) * i64::from(high) <= SMALL {
        root = client.window(win)?;
    } else if control.is_some() {
        for _ in 0..UP {
            match client.parent(&root) {
                Ok(Some(above)) if above.hwnd() != Some(win) => root = above,
                _ => break,
            }
        }
    }
    let rid = root.rid();
    Ok(take(client, win, root, rid))
}

impl Look {
    /// The same part now
    fn again(&self) -> Option<Look> {
        let client = Client::get().ok()?;
        let root = client.fresh(&self.root).ok()?;
        Some(take(client, self.win, root, self.rid.clone()))
    }

    /// What changed since, watched until something has or the time is up. `except` is the control itself, which the answer
    /// describes on its own. When nothing shows and a look was cut, it says so, since that is not the same as no change.
    pub fn changes(&self, except: Option<&str>, until: Instant) -> Value {
        loop {
            let Some(now) = self.again() else { return json!({ "gone_part": true }) };
            let changes = self.against(&now, except);
            if changes != json!({}) {
                return changes;
            }
            if Instant::now() >= until {
                return if self.cut || now.cut { json!({ "cut": true }) } else { changes };
            }
            pause(60);
        }
    }

    /// What is different at this moment
    pub fn now(&self, except: Option<&str>) -> Value {
        self.again().map_or(json!({}), |now| self.against(&now, except))
    }

    /// Whether this look missed something for want of time
    pub fn cut(&self) -> bool {
        self.cut
    }

    fn against(&self, now: &Look, except: Option<&str>) -> Value {
        let old: HashMap<&str, &Seen> = self.seen.iter().map(|(rid, seen)| (rid.as_str(), seen)).collect();
        let new: HashMap<&str, &Seen> = now.seen.iter().map(|(rid, seen)| (rid.as_str(), seen)).collect();
        let named = |seen: &Seen| !seen.record.name.is_empty() || seen.value.as_deref().is_some_and(|v| !v.is_empty());
        let tell = |seen: &Seen| {
            let mut v = seen.record.json();
            v["state"] = json!(seen.state);
            if let Some(value) = &seen.value {
                v["value"] = json!(value);
            }
            v
        };
        let (mut changed, mut appeared, mut went, mut moved) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (rid, seen) in now.seen.iter().filter(|(rid, _)| Some(rid.as_str()) != except) {
            match old.get(rid.as_str()) {
                // A classic list knows its rows by their place, so when one is taken out, each row below it takes the id of the one before
                Some(was) if was.record.name != seen.record.name && ["option", "row", "treeitem"].contains(&seen.record.kind.as_str()) => {
                    appeared.push((tell(seen), seen));
                    moved.push((tell(was), *was));
                }
                Some(was) if was.shows() != seen.shows() => {
                    let mut v = tell(seen);
                    if was.record.name != seen.record.name {
                        v["was"] = json!(was.record.name);
                    }
                    if let Some(text) = seen.text.as_ref().filter(|text| was.text.as_ref() != Some(text)) {
                        v["newText"] = json!(new_lines(was.text.as_deref().unwrap_or(""), text));
                    }
                    let lost: Vec<&String> = was.state.iter().filter(|s| !seen.state.contains(s)).collect();
                    if !lost.is_empty() {
                        v["lost"] = json!(lost);
                    }
                    changed.push((v, seen));
                }
                // What a cut look did not reach the first time is not new
                None if self.whole && named(seen) => appeared.push((tell(seen), seen)),
                _ => {}
            }
        }
        if now.whole {
            went = self.seen.iter().filter(|(rid, seen)| Some(rid.as_str()) != except && !new.contains_key(rid.as_str()) && named(seen)).map(|(_, seen)| (tell(seen), seen)).collect();
        }
        went.append(&mut moved);
        // An app that draws a line anew gives it a new id and the same words
        let words = |v: &Value| (v["kind"].clone(), v["name"].clone(), v["value"].clone(), v["state"].clone());
        let (gone, come): (Vec<_>, Vec<_>) = (went.iter().map(|(v, _)| words(v)).collect(), appeared.iter().map(|(v, _)| words(v)).collect());
        appeared.retain(|(v, _)| !gone.contains(&words(v)));
        went.retain(|(v, _)| !come.contains(&words(v)));
        let mut out = json!({});
        for (key, mut list) in [("changed", changed), ("new", appeared), ("gone", went)] {
            if list.is_empty() {
                continue;
            }
            if list.len() > TOLD {
                out[format!("more_{key}")] = json!(list.len() - TOLD);
                list.truncate(TOLD);
            }
            // What is named here can be acted on, so it has to be known as well as after a read. This look saw only a part of the window.
            let until = Instant::now() + Duration::from_millis(NAMED_MS);
            let named = list.into_iter().map(|(mut v, seen)| {
                if key != "gone" {
                    // One that could not be read to its end is refused when it is used, and named anew then
                    let known = Client::get().and_then(|client| read::exact(client, self.win, &seen.element, &seen.record.rid, until));
                    if let Err(error) = &known {
                        super::stage::trace(&format!("not known to its end: {} {}", error.code, error.message));
                    }
                    let (row, mark) = known.map_or((seen.record.row.clone(), "?".into()), |record| (record.row, record.mark));
                    (v["row"], v["mark"]) = (json!(row), json!(mark));
                }
                v
            });
            out[key] = named.collect();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::new_lines;

    #[test]
    fn a_terminal_tells_only_its_new_lines() {
        assert_eq!(new_lines("a\nb\nc>", "a\nb\nc>echo hi\nhi\n\nc>"), "c>echo hi\nhi\n\nc>");
        assert_eq!(new_lines("a\nb\nc", "b\nc\nd"), "d", "it moved up by a line");
        assert_eq!(new_lines("", "x"), "x");
    }

    #[test]
    fn what_was_dragged_lies_somewhere_else_only_when_it_moved_by_itself() {
        let spot = |holder: &str, corner, beside: &[(&str, (i32, i32))]| super::Spot { holder: holder.into(), corner, beside: beside.iter().map(|(rid, at)| (rid.to_string(), *at)).collect() };
        let was = spot("todo", (10, 40), &[("b", (10, 80)), ("c", (10, 120))]);
        assert!(was.left_for(&spot("doing", (190, 40), &[])), "another column");
        assert!(was.left_for(&spot("todo", (10, 120), &[("b", (10, 40)), ("c", (10, 80))])), "further down in its own");
        assert!(!was.left_for(&spot("todo", (10, 40), &[("b", (10, 80)), ("c", (10, 120))])));
        assert!(!was.left_for(&spot("todo", (10, 20), &[("b", (10, 60)), ("c", (10, 100))])), "all of them were scrolled");
        assert!(!was.left_for(&spot("todo", (10, 20), &[])), "nothing beside it tells a scroll from a drop");
    }
}
