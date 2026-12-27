//! Reads the controls of a window in order, within a number of elements and a time, and finds a control again from what
//! is known about it.
use super::{
    desktop::{Outcome, Win, fail, lock, time_left},
    stage,
    uia::{Client, Element, Record},
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

/// Levels below the window. Chromium nests its pages deeply.
const DEEPEST: usize = 120;
/// Live elements kept for later actions, over all windows of the app
const KEPT: usize = 20_000;
/// A row's words are taken from this many elements of it
const ROW_LOOK: usize = 60;
/// Characters of one document or terminal in a read
const TEXT: usize = 100_000;
const ROW_KINDS: [&str; 3] = ["option", "row", "treeitem"];
/// How long a window may take to answer at all. Windows itself counts one as hung after five seconds.
const ANSWERS_MS: i64 = 5200;
/// Left of a request's time for its answer
const ANSWER_MS: i64 = 300;

/// An element as the walk met it
pub struct Met {
    pub element: Element,
    pub depth: usize,
    pub rid: String,
}
pub struct Node {
    pub element: Element,
    pub depth: usize,
    pub record: Record,
}

/// How a read ended
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    Whole,
    /// It held more elements than asked for
    Count,
    /// The time ran out
    Time,
    /// The app failed to give a part
    Failed,
}
impl End {
    pub fn word(self) -> Option<&'static str> {
        match self {
            End::Whole => None,
            End::Count => Some("count"),
            End::Time => Some("time"),
            End::Failed => Some("failed"),
        }
    }
}

/// How the children of an element are fetched
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fetch {
    /// One call for each element, which the read can stop between any two
    Each,
    /// One call for all children of an element
    Together,
    /// One call for everything
    Whole,
}
impl Fetch {
    /// Chromium gives a whole page in one call, many times quicker than piece by piece, and Windows Forms somewhat quicker.
    /// Elsewhere that is no quicker, and an app whose list of children never ends would hang in it.
    fn best_for(root: &Element) -> Fetch {
        if ["Chrome", "WinForm"].contains(&root.framework().as_str()) { Fetch::Whole } else { Fetch::Each }
    }
}

/// When the work of this request has to be done
pub fn until() -> Instant {
    Instant::now() + Duration::from_millis((time_left().min(600_000) - ANSWER_MS).max(0) as u64)
}

/// How often a read that broke off is done again
const AGAIN: usize = 3;
/// How many elements are asked for their last child
const ASKED: usize = 60;

/// Every element under a root, in the order a person reads them, the root first. When Chromium takes an element away just as it is
/// asked for the next one, it says that there is none, and whatever comes after it is left out. Then the read is done again, and the fullest
/// counts.
pub fn walk(client: &Client, root: Element, rid: String, most: usize, until: Instant, fetch: Fetch) -> (Vec<Met>, End) {
    let (mut found, mut end) = walk_once(client, root.clone(), rid.clone(), most, until, fetch);
    let chromium = root.framework() == "Chrome" || root.hwnd().is_some_and(|own| own.class().starts_with("Chrome_WidgetWin_"));
    for _ in 0..AGAIN {
        if !chromium || end != End::Whole || !may_be_cut(client, &found, until) || Instant::now() >= until {
            break;
        }
        let (again, now) = walk_once(client, root.clone(), rid.clone(), most, until, fetch);
        super::stage::trace(&format!("something went away during a read, which gave {} elements and then {}", found.len(), again.len()));
        // The same number twice is no accident of the moment
        let settled = again.len() == found.len();
        if again.len() >= found.len() {
            (found, end) = (again, now);
        }
        if settled {
            break;
        }
    }
    (found, end)
}
/// Whether an element has another last child than the one that came. Those further up are asked first, since most would be missing there.
fn may_be_cut(client: &Client, found: &[Met], until: Instant) -> bool {
    let mut last: HashMap<usize, usize> = HashMap::new();
    let mut above: Vec<usize> = Vec::new();
    for (at, met) in found.iter().enumerate() {
        above.truncate(met.depth);
        if let Some(parent) = above.last() {
            last.insert(*parent, at);
        }
        above.push(at);
    }
    let mut last: Vec<(usize, usize)> = last.into_iter().collect();
    last.sort_by_key(|(parent, _)| (found[*parent].depth, *parent));
    last.iter().take(ASKED).take_while(|_| Instant::now() < until).any(|(parent, child)| match client.last_child(&found[*parent].element) {
        Ok(Some(now)) => now.rid() != found[*child].element.rid(),
        _ => true,
    })
}

fn walk_once(client: &Client, root: Element, rid: String, most: usize, until: Instant, fetch: Fetch) -> (Vec<Met>, End) {
    struct Next {
        element: Element,
        depth: usize,
        /// What it lies in, and its place there, for the few elements without an id
        inside: String,
        at: usize,
    }
    let mut found: Vec<Met> = Vec::new();
    let mut end = End::Whole;
    let root = match fetch {
        Fetch::Whole => match client.whole(&root) {
            Ok(root) => root,
            Err(_) => return (found, End::Failed),
        },
        _ => root,
    };
    // What is still to be read, the next one last. With Each, an entry brings its next sibling when it is taken.
    let mut waiting = vec![Next { element: root, depth: 0, inside: String::new(), at: 0 }];
    // Some apps hand out the same children for ever
    let mut met: HashSet<(usize, String)> = HashSet::new();
    while let Some(Next { element, depth, inside, at }) = waiting.pop() {
        if found.len() >= most {
            return (found, End::Count);
        }
        if Instant::now() >= until {
            return (found, End::Time);
        }
        let own = if depth == 0 { rid.clone() } else { element.rid() };
        let own = if own.is_empty() { format!("{inside}/{at}") } else { own };
        if !met.insert((depth, own.clone())) {
            continue;
        }
        if fetch == Fetch::Each && depth > 0 {
            match client.next(&element) {
                Ok(Some(next)) => waiting.push(Next { element: next, depth, inside, at: at + 1 }),
                Ok(None) => {}
                Err(_) => end = End::Failed,
            }
        }
        if depth < DEEPEST {
            let children = match fetch {
                Fetch::Each => client.first_child(&element).map(|child| child.into_iter().collect()),
                Fetch::Together => client.children(&element),
                Fetch::Whole => client.children_with(&element),
            };
            match children {
                Ok(children) => waiting.extend(children.into_iter().enumerate().rev().map(|(at, element)| Next { element, depth: depth + 1, inside: own.clone(), at })),
                Err(_) => end = End::Failed,
            }
        }
        found.push(Met { element, depth, rid: own });
    }
    (found, end)
}

/// The words of a row: its own name, or those of the text in it when it has none. WPF can name every row by its type, which says nothing of
/// what stands in it.
fn row_words(row: &Element, name: &str, inside: &[Met]) -> String {
    if named_by_parts(row, inside) {
        let said = telling(inside).into_iter().map(|(m, [name, value])| if is_filled(&m.element) { value } else { name });
        return said.collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
    }
    let texts: Vec<String> = inside.iter().take(ROW_LOOK).filter(|m| m.element.kind() == "text").map(|m| m.element.name()).filter(|said| !said.trim().is_empty()).collect();
    let typed = !texts.is_empty() && texts.iter().all(|said| !said.contains(name) && !name.contains(said.as_str())) && inside.first().is_some_and(|m| m.element.framework() == "WPF");
    let said = if name.is_empty() || typed { texts.join(" ") } else { name.to_string() };
    said.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

/// What this program has put into fields, by their ids: what stood there before, and what it left there
static OURS: LazyLock<Mutex<HashMap<String, (String, String)>>> = LazyLock::new(Mutex::default);

/// Remembers what this program has put into a field, so that the rest of its row is still known afterward. The other helpers of the app are not
/// told of a `secret` field, or of one that is not known to be none.
pub fn put_there(rid: &str, before: &str, now: &str, secret: bool) {
    let first = lock(&OURS).get(rid).filter(|(_, left)| left == before).map_or_else(|| before.to_string(), |(first, _)| first.clone());
    if !secret && first.len() + now.len() <= TOLD {
        super::desktop::tell_what_was_written(json!([rid, first, now]));
    }
    wrote(rid, first, now.to_string());
}
fn wrote(rid: &str, first: String, left: String) {
    let mut ours = lock(&OURS);
    if ours.len() > 2000 {
        ours.clear();
    }
    ours.insert(rid.to_string(), (first, left));
}
/// The real mouse and keyboard belong to a helper of their own, and one that was idle ends. So each tells the server what it wrote, and hears
/// from it what the others did, or a row would be another one to it.
/// Longer texts are not told.
const TOLD: usize = 4000;
pub fn told(wrote_by_all: &Value) {
    for one in wrote_by_all.as_array().into_iter().flatten() {
        if let (Some(rid), Some(first), Some(left)) = (one[0].as_str(), one[1].as_str(), one[2].as_str()) {
            wrote(rid, first.to_string(), left.to_string());
        }
    }
}
/// Whether something is written into it
fn is_filled(e: &Element) -> bool {
    matches!(e.kind(), "textbox" | "combobox" | "spinbutton" | "slider") || (e.kind() == "document" && e.can().contains(&"set"))
}
/// What an element says that tells the thing it stands for from the next one. What this program wrote into a field does not count, or
/// filling one field of a row would make its others unknown. What anybody else wrote does, since rows can differ in nothing else.
fn says(e: &Element) -> [String; 2] {
    let value = e.value().unwrap_or_default();
    let value = if is_filled(e) { lock(&OURS).get(&e.rid()).filter(|(_, left)| *left == value).map(|(before, _)| before.clone()).unwrap_or(value) } else { value };
    [e.name(), value]
}
/// Everything under something with what it says, without the parts of a field, which only say once more what it holds, and without scroll bars,
/// which say how far something is scrolled and can take the words beside them for their name. On a page, whatever
/// has a field in it can have what is typed there in its own name, as the cells of a table do, so that name does not count.
fn telling(inside: &[Met]) -> Vec<(&Met, [String; 2])> {
    let inside = &inside[..inside.len().min(ROW_LOOK)];
    let fields: Vec<bool> = inside.iter().map(|m| is_filled(&m.element)).collect();
    let mut field: Option<usize> = None;
    let mut all = Vec::new();
    for (at, m) in inside.iter().enumerate() {
        if field.is_some_and(|depth| m.depth > depth) {
            continue;
        }
        let scrolls = m.element.kind() == "scrollbar";
        field = (fields[at] || scrolls).then_some(m.depth);
        if scrolls {
            continue;
        }
        let around = !fields[at] && m.element.framework() == "Chrome" && (at + 1..inside.len()).take_while(|next| inside[*next].depth > m.depth).any(|next| fields[next]);
        all.push((m, if around { [String::new(), String::new()] } else { says(&m.element) }));
    }
    all
}
/// Whether the name of a row is made of what stands in it, its fields among that, as a page has it
fn named_by_parts(row: &Element, inside: &[Met]) -> bool {
    row.framework() == "Chrome" && inside.iter().take(ROW_LOOK).any(|m| is_filled(&m.element))
}
/// The mark of a row: what it says, and everything in it
fn row_mark(row: &Element, inside: &[Met]) -> String {
    let own = if named_by_parts(row, inside) { [String::new(), String::new()] } else { says(row) };
    super::uia::mark('r', own.into_iter().chain(telling(inside).into_iter().flat_map(|(_, said)| said)))
}
/// The mark of what stands around a control, from everything under something it lies in, or none when that says nothing else
fn around_mark(under: &[Met], rid: &str) -> Option<String> {
    let mut own: Option<usize> = None;
    let others: Vec<String> = telling(under).into_iter().filter(|(m, _)| {
        if own.is_some_and(|depth| m.depth > depth) {
            return false;
        }
        own = (m.rid == rid).then_some(m.depth);
        own.is_none()
    }).flat_map(|(_, said)| said).collect();
    others.iter().any(|said| !said.trim().is_empty()).then(|| super::uia::mark('c', others.into_iter()))
}
/// The mark of a control that lies directly in its window, where nothing else holds its row together: what it says itself, and the two parts
/// before and after it. The whole window would hold a clock or a count that has nothing to do with it.
fn beside_mark(all: &[&Element], rid: &str) -> Option<String> {
    let all: Vec<&&Element> = all.iter().filter(|e| e.kind() != "scrollbar").collect();
    let at = all.iter().position(|e| e.rid() == rid)?;
    Some(super::uia::mark('c', all[at.saturating_sub(2)..(at + 3).min(all.len())].iter().flat_map(|e| says(e))))
}
/// The mark of a control that lies in a page beside others like it, where nothing holds what belongs together: a page leaves out the boxes it
/// is laid out with. What stands between one and the next one like it is its card or its line, so that far is looked, both ways. The whole page
/// would hold a clock or a count that has nothing to do with it. `parts` are all that lie directly in the page, and `at` the one with the control.
fn page_reach(parts: &[(&str, String)], at: usize) -> std::ops::Range<usize> {
    let like = |other: &usize| *other != at && parts[*other] == parts[at];
    let next = (0..parts.len()).filter(like).map(|other| other.abs_diff(at)).min().unwrap_or(3).clamp(3, 20);
    at.saturating_sub(next - 1)..(at + next).min(parts.len())
}
fn page_mark(near: &[&[Met]], rid: &str) -> Option<String> {
    let others: Vec<String> = near.iter().flat_map(|part| {
        let mut own: Option<usize> = None;
        telling(part).into_iter().filter(|(m, _)| {
            if own.is_some_and(|depth| m.depth > depth) {
                return false;
            }
            own = (m.rid == rid).then_some(m.depth);
            own.is_none()
        }).flat_map(|(_, said)| said).collect::<Vec<_>>()
    }).collect();
    others.iter().any(|said| !said.trim().is_empty()).then(|| super::uia::mark('c', others.into_iter()))
}
fn is_page(e: &Element) -> bool {
    e.kind() == "document" && e.framework() == "Chrome"
}
/// What an agent could mistake for one another: it sees the kind, the name and the row. Ids do not count, since a classic control without a
/// name has the number of its window for one, and stays when the row around it becomes another.
fn looks(r: &Record) -> String {
    format!("{}\n{}\n{}\n{}", r.kind, r.name, r.row, r.mark)
}
fn times(records: &[Record]) -> HashMap<String, u32> {
    let mut times = HashMap::new();
    for record in records {
        *times.entry(looks(record)).or_default() += 1;
    }
    times
}

/// Gives each element its record, with the row it sits in. `whole` says that this is everything in the window, so that what is there once
/// is known to be.
fn nodes(found: Vec<Met>, whole: bool, end: End) -> Vec<Node> {
    let cut = end != End::Whole;
    let mut rows: Vec<(usize, String, String)> = Vec::new();
    let mut records = Vec::with_capacity(found.len());
    for (at, met) in found.iter().enumerate() {
        rows.retain(|(row, ..)| *row < met.depth);
        let mut record = Record::of(&met.element, &met.rid, rows.last().map(|(_, words, _)| words.as_str()).unwrap_or(""));
        if ROW_KINDS.contains(&record.kind.as_str()) {
            let inside = found[at + 1..].iter().take(ROW_LOOK).take_while(|m| m.depth > met.depth).count();
            let inside = &found[at + 1..at + 1 + inside];
            // A read that ended in the middle of a row does not know it
            let ended = cut && inside.len() < ROW_LOOK && at + 1 + inside.len() == found.len();
            rows.push((met.depth, row_words(&met.element, &record.name, inside), if ended { "?".into() } else { row_mark(&met.element, inside) }));
        }
        record.mark = rows.last().map(|(.., mark)| mark.clone()).unwrap_or_default();
        records.push(record);
    }
    // A field without a name goes by the words beside it, and those can say that it holds a code
    for at in 0..found.len() {
        if records[at].secret || !records[at].name.is_empty() || !found[at].element.may_be_secret() {
            continue;
        }
        let beside = |other: usize| records[other].kind == "text" && found[other].depth.abs_diff(found[at].depth) <= 1 && super::uia::names_a_secret(&records[other].name);
        if (at.saturating_sub(3)..(at + 3).min(found.len())).any(beside) {
            records[at].secret = true;
        }
    }
    // One of several that look alike is known by what stands around it, and so is any when it is not known how many there are
    let first = times(&records);
    for at in 1..found.len() {
        if !records[at].mark.is_empty() || (whole && first[&looks(&records[at])] == 1) || found[at].element.can().is_empty() {
            continue;
        }
        let mut depth = found[at].depth;
        for above in (0..at).rev() {
            if found[above].depth >= depth {
                continue;
            }
            if found[above].element.kind() == "window" {
                let deep = found[above].depth + 1;
                let all: Vec<&Element> = found[above + 1..].iter().take_while(|m| m.depth >= deep).filter(|m| m.depth == deep).map(|m| &m.element).collect();
                if depth == deep && let Some(mark) = beside_mark(&all, &found[at].rid) {
                    records[at].mark = if cut { "?".into() } else { mark };
                }
                break;
            }
            if is_page(&found[above].element) {
                let deep = found[above].depth + 1;
                let end = above + 1 + found[above + 1..].iter().take_while(|m| m.depth >= deep).count();
                let begins: Vec<usize> = (above + 1..end).filter(|one| found[*one].depth == deep).collect();
                let Some(mine) = begins.iter().rposition(|begin| *begin <= at) else { break };
                let parts: Vec<(&str, String)> = begins.iter().map(|begin| (found[*begin].element.kind(), found[*begin].element.name())).collect();
                let reach = page_reach(&parts, mine);
                let near: Vec<&[Met]> = reach.clone().map(|part| &found[begins[part]..begins.get(part + 1).copied().unwrap_or(end).min(begins[part] + 1 + ROW_LOOK)]).collect();
                if let Some(mark) = page_mark(&near, &found[at].rid) {
                    records[at].mark = if cut && reach.end == begins.len() && end == found.len() { "?".into() } else { mark };
                }
                break;
            }
            depth = found[above].depth;
            let under = found[above + 1..].iter().take(ROW_LOOK).take_while(|m| m.depth > depth).count();
            if let Some(mark) = around_mark(&found[above + 1..above + 1 + under], &found[at].rid) {
                let ended = cut && under < ROW_LOOK && above + 1 + under == found.len();
                records[at].mark = if ended { "?".into() } else { mark };
                break;
            }
        }
    }
    found.into_iter().zip(records).map(|(met, record)| Node { element: met.element, depth: met.depth, record }).collect()
}

/// The window's own element, once its program is known to answer
fn window(client: &Client, win: Win) -> Outcome<Element> {
    if !win.exists() {
        return Err(fail("WINDOW_GONE", ""));
    }
    if !win.pumping(time_left().min(ANSWERS_MS)) {
        return Err(fail("APP_NOT_RESPONDING", "Its window does not answer."));
    }
    client.window(win).map_err(|error| {
        // It answers nobody who has asked it before. Whoever asks for the first time gets past it.
        if super::uia::is_held_by_message(win) && !super::desktop::has_acted() {
            super::desktop::retire();
            return error.with("anew", true);
        }
        error
    })
}

/// The window, or one part of it, as nodes, and how the read ended
pub fn read(win: Win, scope: Option<&Record>, most: usize, until: Instant, fetch: Option<Fetch>) -> Outcome<(Vec<Node>, End)> {
    let client = Client::get()?;
    let (root, rid) = match scope {
        Some(record) => (resolve(win, record, until)?, record.rid.clone()),
        None => {
            let root = window(client, win)?;
            let rid = root.rid();
            (root, rid)
        }
    };
    let fetch = fetch.unwrap_or_else(|| Fetch::best_for(&root));
    let (found, end) = walk(client, root.clone(), rid.clone(), most, until, fetch);
    let (mut nodes, mut end) = (nodes(found, scope.is_none() && end == End::Whole, end), end);
    // Chromium gives its page only a moment after it was first asked or drawn anew
    let patience = until.min(Instant::now() + Duration::from_millis(2000));
    while scope.is_none() && end == End::Whole && (only_frame(win) || (!nodes.iter().any(|n| n.record.kind == "document") && page_comes(win))) && Instant::now() < patience {
        super::desktop::pause(80);
        let (found, now) = walk(client, client.fresh(&root).unwrap_or_else(|_| root.clone()), rid.clone(), most, until, fetch);
        (nodes, end) = (self::nodes(found, now == End::Whole, now), now);
    }
    // A dialog hangs under the window it blocks, and is read and worked as a window of its own
    if scope.is_none() && !win.enabled() {
        let mut dialog: Option<usize> = None;
        nodes.retain(|n| {
            if dialog.is_some_and(|depth| n.depth > depth) {
                return false;
            }
            dialog = (n.depth > 0 && n.record.kind == "window" && n.element.hwnd().is_some_and(|part| part != win && part.top() == part)).then_some(n.depth);
            dialog.is_none()
        });
    }
    // A part does not show the row it sits in
    if let (Some(record), Some(root)) = (scope, nodes.first_mut()) {
        (root.record.row, root.record.mark) = (record.row.clone(), record.mark.clone());
        if record.mark.starts_with('r') && !ROW_KINDS.contains(&record.kind.as_str()) {
            for node in nodes.iter_mut().skip(1).filter(|node| !node.record.mark.starts_with('r')) {
                (node.record.row, node.record.mark) = (record.row.clone(), record.mark.clone());
            }
        }
    }
    keep(win, &nodes);
    Ok((nodes, end))
}

/// Whether an app from the Store has only the frame of its window there now. Its content is a window of its own, which comes a moment
/// later and is taken away while the frame is minimized.
pub fn only_frame(win: Win) -> bool {
    win.class() == "ApplicationFrameWindow" && !win.children().iter().any(|part| part.class() == "Windows.UI.Core.CoreWindow")
}
/// Whether a page is to be expected in a Chromium window: it draws one, or it came to the front and is about to
fn page_comes(win: Win) -> bool {
    stage::draws_page(win) || (Win::foreground() == win && !win.minimized() && win.class().starts_with("Chrome_WidgetWin_") && has_page(win))
}

/// Whether a window of Chromium's has a page, drawn or not. One that opened behind another has no part for it yet, and only the
/// small windows for menus and questions cannot be resized.
pub fn has_page(win: Win) -> bool {
    win.style().contains(windows::Win32::UI::WindowsAndMessaging::WS_THICKFRAME) || win.children().iter().any(|part| part.class() == "Chrome_RenderWidgetHostHWND")
}

/// Everything under an element, whose id is known
pub fn nodes_under(client: &Client, root: Element, rid: String, most: usize, until: Instant, fetch: Fetch) -> (Vec<Node>, End) {
    let (found, end) = walk(client, root, rid, most, until, fetch);
    (nodes(found, false, end), end)
}
/// The record of one element with everything that tells it from others, read from where it stands now
pub fn exact(client: &Client, win: Win, element: &Element, rid: &str, until: Instant) -> Outcome<Record> {
    let (row, mark) = row_of(client, win, element, until)?;
    let mark = if mark.is_empty() { around(client, win, element, rid, until)? } else { mark };
    let mut live = lock(&LIVE);
    let now = live.clock;
    live.elements.insert((win, rid.to_string()), (element.clone(), now));
    drop(live);
    Ok(Record { mark, ..Record::of(element, rid, &row) })
}

/// `ui.row`: a row by its exact name in a list that makes its rows as it is scrolled, which no read shows before
pub fn row(win: Win, name: &str) -> Outcome {
    let client = Client::get()?;
    let (nodes, _) = read(win, None, KEPT, until(), None)?;
    for list in nodes.iter().filter(|n| n.element.makes_rows()) {
        if let Some(element) = list.element.row_named(name) {
            if element.can().contains(&"into_view")
                && let Some(item) = element.pattern::<windows::Win32::UI::Accessibility::IUIAutomationScrollItemPattern>(windows::Win32::UI::Accessibility::UIA_ScrollItemPatternId)
            {
                let _ = unsafe { item.ScrollIntoView() };
            }
            let element = client.fresh(&element).unwrap_or(element);
            let record = exact(client, win, &element, &element.rid(), until())?;
            let node = Node { element, depth: 1, record };
            let told = json(&node, false);
            keep(win, &[node]);
            return Ok(json!({ "row": told }));
        }
    }
    Ok(json!({}))
}

/// The menu items of a window itself, without those that opened in windows of their own
pub fn menu_items(win: Win) -> Outcome<Vec<Node>> {
    let client = Client::get()?;
    let root = window(client, win)?;
    let found = client.menu_items(&root)?;
    let nodes: Vec<Node> = found.into_iter().map(|element| Node { record: Record::of(&element, &element.rid(), ""), element, depth: 1 }).filter(|n| !n.record.rid.is_empty()).collect();
    keep(win, &nodes);
    Ok(nodes)
}

/// The control on top at a point of the screen, when it can be pressed. None when the window is not the one that shows there, since
/// then nothing tells what lies on top inside it.
pub fn pressable_at(win: Win, (x, y): (i32, i32)) -> Outcome<Option<Record>> {
    let at = windows::Win32::Foundation::POINT { x, y };
    let shows = Win::from(unsafe { windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(at) });
    if shows.is_none() || shows.top() != win {
        return Ok(None);
    }
    let client = Client::get()?;
    let mut part = Some(client.at(x, y)?);
    // The words on a button lie in it
    for _ in 0..5 {
        let Some(e) = part else { break };
        if ["press", "toggle", "select", "expand"].iter().any(|what| e.can().contains(what)) {
            let rid = e.rid();
            if !e.enabled() || rid.is_empty() {
                return Ok(None);
            }
            let record = exact(client, win, &e, &rid, until())?;
            keep(win, &[Node { element: e, depth: 0, record: record.clone() }]);
            return Ok(Some(record));
        }
        part = client.parent(&e)?.filter(|above| above.hwnd() != Some(win));
    }
    Ok(None)
}

/// The control that lies on top at a point of a window, whatever lies over the window, when it is disabled. Windows hands a click on a
/// disabled part to nobody or to what is around it, while a message sent to it would work it.
pub fn disabled_at(win: Win, at: (i32, i32)) -> Outcome<Option<Record>> {
    let part = super::post::at(win, at.0, at.1);
    let client = Client::get()?;
    if part != win && !part.enabled() {
        let e = client.window(part)?;
        return Ok(Some(Record::of(&e, &e.rid(), "")));
    }
    Ok(control_at(win, at)?.filter(|n| !n.element.enabled()).map(|n| n.record))
}
/// The control on top at a point of a window, whatever lies over the window. The words beside a box to tick work the box.
pub fn control_at(win: Win, at: (i32, i32)) -> Outcome<Option<Node>> {
    let (nodes, _) = read(win, None, KEPT, until(), None)?;
    let holds = |n: &&Node| n.element.rect().is_some_and(|[l, t, r, b]| (l..r).contains(&at.0) && (t..b).contains(&at.1)) && !n.element.offscreen();
    // The smallest part there that is a control, since what lies in a control belongs to it
    let area = |n: &Node| n.element.rect().map_or(i64::MAX, |[l, t, r, b]| i64::from(r - l) * i64::from(b - t));
    let found = nodes.iter().enumerate().filter(|(_, n)| holds(n)).filter(|(_, n)| !["window", "pane", "document", "group", "text", "image", "custom"].contains(&n.record.kind.as_str())).min_by_key(|(_, n)| area(n)).map(|(at, _)| at);
    let words = nodes.iter().filter(holds).filter(|n| n.record.kind == "text" && !n.record.name.is_empty()).min_by_key(|n| area(n));
    let boxes = |words: &Node| {
        let mut all = nodes.iter().enumerate().filter(|(_, n)| ["checkbox", "radio"].contains(&n.record.kind.as_str()) && n.record.name == words.record.name).map(|(at, _)| at);
        all.next().filter(|_| all.next().is_none())
    };
    let its = words.filter(|words| found.is_none_or(|at| area(&nodes[at]) > area(words))).and_then(boxes);
    Ok(its.or(found).and_then(|at| nodes.into_iter().nth(at)))
}

/// The part of a control that shows, since the last row of a list can be cut by its edge, and the middle of a button in it then lies outside.
/// Something that lies beside all it hangs in, such as an open list, shows whole.
pub fn shown_part(win: Win, e: &Element) -> Option<[i32; 4]> {
    let whole = e.rect().filter(|_| !e.offscreen())?;
    let client = Client::get().ok()?;
    let (mut seen, mut at) = (whole, e.clone());
    for _ in 0..DEEPEST {
        let Some(above) = client.parent(&at).ok().flatten() else { break };
        if above.kind() == "window" || above.hwnd() == Some(win) {
            break;
        }
        if let Some([l, t, r, b]) = above.rect() {
            let cut = [seen[0].max(l), seen[1].max(t), seen[2].min(r), seen[3].min(b)];
            if cut[2] <= cut[0] || cut[3] <= cut[1] {
                return Some(whole);
            }
            seen = cut;
        }
        at = above;
    }
    Some(seen)
}

/// Whether nobody can see a control. WPF does not say so of one that is scrolled out of view.
pub fn is_hidden(win: Win, e: &Element) -> bool {
    e.offscreen() || (e.framework() == "WPF" && is_scrolled_away(win, e))
}
/// Whether a control lies outside of what scrolls around it
fn is_scrolled_away(win: Win, e: &Element) -> bool {
    let (Some([l, t, r, b]), Ok(client)) = (e.rect(), Client::get()) else { return false };
    let mut at = e.clone();
    for _ in 0..DEEPEST {
        let Some(above) = client.parent(&at).ok().flatten() else { break };
        if above.kind() == "window" || above.hwnd() == Some(win) {
            break;
        }
        if above.can().contains(&"scroll") && above.rect().is_some_and(|[left, top, right, bottom]| r <= left || l >= right || b <= top || t >= bottom) {
            return true;
        }
        at = above;
    }
    false
}

/// Which of the parts lies over a point of the one at `which`: a later part that holds the point and that a click would reach. With
/// `inside`, a part of the control itself that can be pressed counts too, such as a link in a text.
fn on_top(parts: &[(usize, [i32; 4], bool, bool)], which: usize, (x, y): (i32, i32), inside: bool) -> Option<usize> {
    let depth = parts[which].0;
    let end = which + 1 + parts[which + 1..].iter().take_while(|part| part.0 > depth).count();
    let holds = |[l, t, r, b]: [i32; 4]| (l..r).contains(&x) && (t..b).contains(&y);
    let own = (which + 1..end).filter(|at| inside && parts[*at].2);
    let later = (end..parts.len()).filter(|at| parts[*at].2 || parts[*at].3);
    own.chain(later).filter(|at| holds(parts[*at].1)).last()
}
/// The control or text a click at a point would reach in place of the one that is meant
pub fn covering(win: Win, e: &Element, at: (i32, i32), inside: bool) -> Outcome<Option<Record>> {
    let client = Client::get()?;
    let rid = e.rid();
    let presses = |e: &Element| ["press", "toggle", "select", "expand"].iter().any(|what| e.can().contains(what));
    let shows = Win::from(unsafe { windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(windows::Win32::Foundation::POINT { x: at.0, y: at.1 }) });
    if !shows.is_none() && shows.top() == win {
        // The app itself says what is there
        let found = client.at(at.0, at.1)?;
        let (mut part, mut pressed) = (Some(found.clone()), None);
        for _ in 0..DEEPEST {
            let Some(one) = part else { break };
            if one.rid() == rid {
                return Ok(pressed.filter(|_| inside).map(|one: Element| Record::of(&one, &one.rid(), "")));
            }
            if pressed.is_none() && presses(&one) {
                pressed = Some(one.clone());
            }
            part = client.parent(&one)?;
        }
        // What the control lies in is no cover
        let mut above = client.parent(e)?;
        for _ in 0..DEEPEST {
            let Some(one) = above else { break };
            if one.rid() == found.rid() {
                // A button that is not hit where it lies is cut off there, and the click would reach what is around it. A page can lay an unseen
                // box over what stands for it, and there it works.
                let missed = presses(e) && e.framework() != "Chrome";
                return Ok(missed.then(|| Record::of(&found, &found.rid(), "")));
            }
            above = client.parent(&one)?;
        }
        let named = pressed.unwrap_or(found);
        return Ok(Some(Record::of(&named, &named.rid(), "")));
    }
    let (nodes, _) = read(win, None, KEPT, until(), None)?;
    let Some(which) = nodes.iter().position(|node| node.record.rid == rid) else { return Ok(None) };
    let mut parts: Vec<_> = nodes.iter().map(|node| (node.depth, node.element.rect().filter(|_| !node.element.offscreen()).unwrap_or_default(), presses(&node.element), matches!(node.record.kind.as_str(), "text" | "image"))).collect();
    while let Some(over) = on_top(&parts, which, at, inside) {
        // What is scrolled out of view covers nothing, though WPF names a place for it
        if !is_hidden(win, &nodes[over].element) {
            return Ok(Some(nodes[over].record.clone()));
        }
        parts[over].1 = [0; 4];
    }
    Ok(None)
}

/// A question of the page's own, such as an alert, while it waits for an answer. Chromium draws it inside the window, and the page behind it
/// takes nothing.
pub fn page_asks(win: Win) -> Option<Element> {
    if !win.class().starts_with("Chrome_WidgetWin_") {
        return None;
    }
    let client = Client::get().ok()?;
    let root = client.window(win).ok()?;
    let below = |e: &Element| client.children(e).unwrap_or_default();
    let asked: Vec<Element> = below(&root).iter().filter(|e| e.kind() == "pane").flat_map(below).filter(|e| e.kind() == "window").collect();
    let until = Instant::now() + Duration::from_millis(300);
    asked.into_iter().find(|e| inside_of(client, e, until).is_ok_and(|parts| parts.iter().any(|m| m.element.class().contains("JavaScript"))))
}
/// Whether an element is a part of another one
pub fn lies_in(e: &Element, outer: &Element) -> bool {
    let Ok(client) = Client::get() else { return false };
    let (rid, mut at) = (outer.rid(), Some(e.clone()));
    for _ in 0..DEEPEST {
        let Some(one) = at else { return false };
        if one.rid() == rid {
            return true;
        }
        at = client.parent(&one).ok().flatten();
    }
    false
}

/// The control that has the focus within its window, read as things are now
pub fn with_focus(win: Win) -> Outcome<Option<Node>> {
    let (nodes, _) = read(win, None, KEPT, until(), None)?;
    // The document has it too while something in it does
    Ok(nodes.into_iter().filter(|n| n.element.focused()).last())
}
/// What gets the keys that name no control. `into` is the part of the window that they are sent to.
pub fn with_keyboard(win: Win, into: Win) -> Outcome<Option<Element>> {
    let client = Client::get()?;
    if into != win && into.exists() && !win.class().starts_with("Chrome_WidgetWin_") && super::post::is_button(into) {
        return client.window(into).map(Some);
    }
    if Win::foreground() == win {
        return client.focused().map(Some);
    }
    Ok(with_focus(win)?.map(|node| node.element))
}
/// Whether the keyboard is in a control right now. A control can say so of itself while the letters go elsewhere, as the search box of
/// Notepad does, so Windows is asked as well: which of its windows has the keyboard, and in front also which control.
pub fn has_keyboard(win: Win, e: &Element) -> Outcome<bool> {
    let client = Client::get()?;
    let now = client.fresh(e)?;
    let inside = |part: Win, outer: Win| part == outer || unsafe { windows::Win32::UI::WindowsAndMessaging::IsChild(outer.h(), part.h()) }.as_bool();
    let web = win.class().starts_with("Chrome_WidgetWin_");
    let has = super::post::focus_of(win);
    if !web {
        // Such a part takes keys only in front
        if super::post::is_island(has) && Win::foreground() != win {
            return Ok(false);
        }
        // A classic control is a window itself, and any other one lies in the window that has the keyboard then
        if let Some(own) = now.hwnd().filter(|own| *own != win) {
            return Ok(inside(has, own));
        }
        if let Some(host) = now.host().filter(|host| has != win && *host != win && !inside(has, *host) && !inside(*host, has)) {
            stage::trace(&format!("no keyboard for the {} \"{}\": it is in {} and not in {}", now.kind(), now.name(), has.class(), host.class()));
            return Ok(false);
        }
    }
    if Win::foreground() == win {
        let has = client.focused()?;
        let its = has.rid() == now.rid() || lies_in(&has, &now);
        if !its {
            stage::trace(&format!("no keyboard for the {} \"{}\": the {} \"{}\" has it", now.kind(), now.name(), has.kind(), has.name()));
        }
        return Ok(its);
    }
    Ok(now.focused())
}
/// The page of a Chromium window
pub fn document(win: Win) -> Outcome<Option<Node>> {
    let (nodes, _) = read(win, None, KEPT, until(), None)?;
    Ok(nodes.into_iter().find(|n| n.record.kind == "document"))
}

/// Whether the part with the focus holds a secret
pub fn secret_focus(win: Win) -> bool {
    with_focus(win).is_ok_and(|node| node.is_some_and(|n| n.record.secret))
}

/// The part that scrolls around a control, or the largest one of the window, and a point to turn the wheel at when there is none
pub fn scrolls(win: Win, control: Option<&Record>, across: bool, until: Instant) -> Outcome<(Option<Record>, Option<(i32, i32)>)> {
    let client = Client::get()?;
    let middle = |e: &Element| e.rect().map(|[l, t, r, b]| ((l + r) / 2, (t + b) / 2));
    let moves = |e: &Element| e.can().contains(&"scroll") && e.scrolls(across);
    if let Some(record) = control {
        let e = resolve(win, record, until)?;
        let at = middle(&e);
        let mut part = e;
        for _ in 0..DEEPEST {
            if moves(&part) {
                let rid = part.rid();
                let found = exact(client, win, &part, &rid, until)?;
                lock(&LIVE).elements.insert((win, rid), (part, u64::MAX / 2));
                return Ok((Some(found), at));
            }
            match client.parent(&part)? {
                Some(above) if above.hwnd() != Some(win) => part = above,
                _ => break,
            }
        }
        return Ok((None, at));
    }
    let (nodes, _) = read(win, None, KEPT, until, None)?;
    let area = |n: &&Node| n.element.rect().map_or(0, |[l, t, r, b]| i64::from(r - l) * i64::from(b - t));
    let part = nodes.iter().filter(|n| moves(&n.element)).max_by_key(area);
    let at = part.or(nodes.first()).and_then(|n| middle(&n.element));
    Ok((part.map(|n| n.record.clone()), at))
}

/// The rows, options and other parts inside a control
pub fn inside(win: Win, record: &Record, until: Instant) -> Outcome<Vec<Node>> {
    Ok(read(win, Some(record), KEPT, until, None)?.0.into_iter().skip(1).collect())
}

/// The text of a document or a terminal. A label has some too, which is its name and no more.
pub fn own_text(e: &Element, whole: bool, most: usize) -> Option<String> {
    if !e.holds_text() {
        return None;
    }
    e.words_in(whole, most).filter(|text| text.split_whitespace().ne(e.name().split_whitespace()))
}

/// `whole` gives all the text of a document or terminal, and otherwise only what shows
pub fn json(node: &Node, whole: bool) -> Value {
    let mut v = json!({ "d": node.depth });
    let mut put = |key: &str, value: Value| {
        if !(value.is_null() || value == json!([]) || value == json!("") || value == json!(false)) {
            v[key] = value;
        }
    };
    let e = &node.element;
    if let Value::Object(record) = node.record.json() {
        for (key, value) in record {
            put(&key, value);
        }
    }
    // The record keeps a name short, a read gives all of it
    let name = e.name();
    if name.chars().count() > 200 {
        put("full", json!(name));
    }
    // An empty field says so
    if let Some(value) = e.value().filter(|_| !node.record.secret) {
        v["value"] = json!(value);
    }
    let mut put = |key: &str, value: Value| {
        if !(value.is_null() || value == json!([]) || value == json!("")) {
            v[key] = value;
        }
    };
    put("text", json!(own_text(e, whole, TEXT)));
    put("state", json!(e.state()));
    put("can", json!(e.can()));
    put("box", json!(e.rect()));
    put("help", json!(e.help()));
    put("heading", json!(e.heading()));
    put("more", if e.makes_rows() { json!(true) } else { Value::Null });
    v
}

// ---------- finding a control again ----------

struct Kept {
    elements: HashMap<(Win, String), (Element, u64)>,
    clock: u64,
}
static LIVE: LazyLock<Mutex<Kept>> = LazyLock::new(|| Mutex::new(Kept { elements: HashMap::new(), clock: 0 }));

/// Keeps the elements for later actions, and lets go of those read longest ago
fn keep(win: Win, nodes: &[Node]) {
    let mut live = lock(&LIVE);
    live.clock += 1;
    let now = live.clock;
    for node in nodes {
        live.elements.insert((win, node.record.rid.clone()), (node.element.clone(), now));
    }
    if live.elements.len() > KEPT {
        let mut ages: Vec<u64> = live.elements.values().map(|(_, at)| *at).collect();
        ages.sort_unstable();
        let oldest = ages[ages.len() - KEPT / 2];
        live.elements.retain(|_, (_, at)| *at >= oldest);
    }
}

/// Everything under something, as far as a mark looks. A mark of only a part of it would never fit again, so running out of time is an error.
fn inside_of(client: &Client, above: &Element, until: Instant) -> Outcome<Vec<Met>> {
    let (mut found, end) = walk(client, above.clone(), String::new(), ROW_LOOK + 1, until, Fetch::best_for(above));
    if matches!(end, End::Time | End::Failed) {
        return Err(fail("APP_NOT_RESPONDING", "It took too long to read."));
    }
    found.drain(..found.len().min(1));
    Ok(found)
}
/// The words of the row an element sits in now, and the mark of the row it is or sits in
fn row_of(client: &Client, win: Win, element: &Element, until: Instant) -> Outcome<(String, String)> {
    let mut mark = if ROW_KINDS.contains(&element.kind()) { row_mark(element, &inside_of(client, element, until)?) } else { String::new() };
    let mut at = element.clone();
    for _ in 0..DEEPEST {
        let Some(above) = client.parent(&at)? else { break };
        if ROW_KINDS.contains(&above.kind()) {
            let inside = inside_of(client, &above, until)?;
            if mark.is_empty() {
                mark = row_mark(&above, &inside);
            }
            return Ok((row_words(&above, &above.name(), &inside), mark));
        }
        if Instant::now() >= until {
            return Err(fail("APP_NOT_RESPONDING", "It took too long to read."));
        }
        if above.kind() == "window" || above.hwnd() == Some(win) {
            break;
        }
        at = above;
    }
    Ok((String::new(), mark))
}
/// The mark of what stands around a control outside of any row, from the nearest thing it lies in that says something else
fn around(client: &Client, win: Win, element: &Element, rid: &str, until: Instant) -> Outcome<String> {
    let mut at = element.clone();
    for _ in 0..DEEPEST {
        let Some(above) = client.parent(&at)? else { break };
        if above.kind() == "window" {
            let all = client.children(&above)?;
            return Ok(if at.rid() == rid { beside_mark(&all.iter().collect::<Vec<_>>(), rid).unwrap_or_default() } else { String::new() });
        }
        if is_page(&above) {
            let all = client.children(&above)?;
            let Some(mine) = all.iter().position(|one| one.rid() == at.rid()) else { break };
            let reach = page_reach(&all.iter().map(|one| (one.kind(), one.name())).collect::<Vec<_>>(), mine);
            let near = all[reach].iter().map(|one| {
                let mut part = vec![Met { element: one.clone(), depth: 0, rid: one.rid() }];
                part.extend(inside_of(client, one, until)?);
                Ok(part)
            }).collect::<Outcome<Vec<_>>>()?;
            return Ok(page_mark(&near.iter().map(Vec::as_slice).collect::<Vec<_>>(), rid).unwrap_or_default());
        }
        if let Some(mark) = around_mark(&inside_of(client, &above, until)?, rid) {
            return Ok(mark);
        }
        if above.hwnd() == Some(win) {
            break;
        }
        at = above;
    }
    Ok(String::new())
}

/// Whether an element still hangs in its window. A classic app keeps a control it took out under a window that nobody sees. WPF and Store apps
/// go on answering for a control that was taken out, or whose row was, and
/// pressing it does once more what it did before. So everything above it has to count it among its parts, all the way up.
fn attached(client: &Client, win: Win, e: &Element) -> bool {
    if e.hwnd().is_some_and(|own| own != win && (!own.exists() || own.top().root() != win.root())) {
        return false;
    }
    if !["WPF", "XAML"].contains(&e.framework().as_str()) {
        return true;
    }
    let mut at = e.clone();
    for _ in 0..DEEPEST {
        if at.kind() == "window" || at.hwnd() == Some(win) {
            return true;
        }
        let Ok(Some(above)) = client.parent(&at) else { return false };
        let rid = at.rid();
        if !client.children(&above).is_ok_and(|all| all.iter().any(|one| one.rid() == rid)) {
            return false;
        }
        at = above;
    }
    false
}

/// The element in the place of a record, when it still is what the record says. Both are known in the same way: one that was there once, or in
/// a row, is not known by what stands around it.
fn still_it(client: &Client, win: Win, element: Element, record: &Record, until: Instant) -> Outcome<Element> {
    let (row, mark) = row_of(client, win, &element, until)?;
    let mark = if mark.is_empty() && record.mark.starts_with('c') { around(client, win, &element, &record.rid, until)? } else { mark };
    let now = Record { mark, ..Record::of(&element, &record.rid, &row) };
    if record.still(&now) {
        return Ok(element);
    }
    stage::trace(&format!("refused, it read {} and reads {} now", record.json(), now.json()));
    // It is named with a reference of its own, which has to be known as well as any other
    let now = if now.mark.is_empty() { exact(client, win, &element, &record.rid, until).unwrap_or(now) } else { now };
    Err(fail("ELEMENT_STALE", "The control in that place is another one now.").with("now", now.json()))
}
/// The element a record stands for, with its properties fetched now. A control that became something else is refused, and
/// the refusal holds what is there. One that is gone is never replaced: another that looks the same is only named.
pub fn resolve(win: Win, record: &Record, until: Instant) -> Outcome<Element> {
    let client = Client::get()?;
    let root = window(client, win)?;
    let live = lock(&LIVE).elements.get(&(win, record.rid.clone())).map(|(e, _)| e.clone());
    if let Some(element) = live.and_then(|e| client.fresh(&e).ok()).filter(|e| attached(client, win, e)) {
        return still_it(client, win, element, record, until);
    }
    let rid = root.rid();
    let fetch = Fetch::best_for(&root);
    let (found, end) = walk(client, root, rid, KEPT, until, fetch);
    let nodes = nodes(found, end == End::Whole, end);
    keep(win, &nodes);
    if let Some(node) = nodes.iter().find(|n| n.record.rid == record.rid) {
        return still_it(client, win, node.element.clone(), record, until);
    }
    let twins: Vec<&Node> = nodes.iter().filter(|n| record.twin(&n.record)).collect();
    match (twins.as_slice(), end) {
        ([one], _) => Err(fail("ELEMENT_STALE", "The control is gone.").with("like", one.record.json())),
        ([], End::Whole) => Err(fail("ELEMENT_STALE", "The control is no longer in the window.")),
        ([_, _, ..], _) => Err(fail("ELEMENT_STALE", "The control is gone from where it was, and more than one looks the same.")),
        _ => Err(fail("ELEMENT_STALE", "The control is gone from where it was, and the window could not be read whole to look for it.")),
    }
}

#[cfg(test)]
mod tests {
    use super::{on_top, page_reach};

    #[test]
    fn a_control_in_a_page_is_known_as_far_as_the_next_one_like_it() {
        let parts: Vec<(&str, String)> = ["text clock", "text A", "button Edit", "button Copy", "button Delete", "text B", "button Edit", "button Copy", "button Delete", "text foot"].iter().map(|one| one.split_once(' ').unwrap()).map(|(kind, name)| (kind, name.to_string())).collect();
        assert_eq!(page_reach(&parts, 4), 1..8, "its whole card, and no clock above it");
        assert_eq!(page_reach(&parts, 8), 5..10);
        assert_eq!(page_reach(&parts, 9), 7..10, "one of its kind goes by the two beside it");
        let pair: Vec<(&str, String)> = (0..4).map(|_| ("button", String::new())).collect();
        assert_eq!(page_reach(&pair, 1), 0..4);
    }

    #[test]
    fn a_click_is_kept_from_what_lies_on_top() {
        // depth, place, can be pressed, is text or a picture
        let field = (1, [0, 0, 100, 20], false, false);
        let link = (2, [40, 0, 60, 20], true, false);
        let words = (2, [0, 0, 100, 20], false, true);
        let button = (1, [40, 0, 90, 20], true, false);
        let beside = (1, [120, 0, 160, 20], true, false);
        let window = (0, [0, 0, 300, 300], false, false);
        assert_eq!(on_top(&[window, field, beside], 1, (50, 10), true), None);
        assert_eq!(on_top(&[window, field, button], 1, (50, 10), true), Some(2), "a button drawn later lies over the field");
        assert_eq!(on_top(&[window, button, field], 1, (50, 10), false), None, "a field that cannot be pressed takes no click from it");
        assert_eq!(on_top(&[window, field, words, link], 1, (50, 10), true), Some(3), "a link in the field would be pressed");
        assert_eq!(on_top(&[window, field, words, link], 1, (50, 10), false), None, "a part of the control is the control");
        assert_eq!(on_top(&[window, field, button], 1, (10, 10), true), None);
    }
}
