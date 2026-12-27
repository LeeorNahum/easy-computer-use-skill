//! Turns the controls of a window, as the helper read them, into the lines an agent reads, and finds controls among them by
//! the words a person would use.
use crate::text::phrase as p;
use serde_json::Value;

/// Rows of a list shown before the rest is only counted
const ROWS: usize = 30;

/// Kinds an agent acts on. Each gets a reference.
const CONTROLS: &[&str] = &["button", "checkbox", "combobox", "textbox", "link", "option", "menuitem", "radio", "slider", "spinbutton", "tab", "treeitem", "row", "columnheader", "document"];
/// Kinds that hold others and are worth a line when they have a name
const HOLDERS: &[&str] = &["list", "tree", "table", "tablist", "menu", "menubar", "toolbar", "group", "window", "calendar", "statusbar"];
/// Parts of a window's frame, which say nothing about its content
const FRAME: &[&str] = &["titlebar", "scrollbar", "thumb", "separator"];

fn word<'a>(node: &'a Value, key: &str) -> &'a str {
    node[key].as_str().unwrap_or("")
}
fn kind(node: &Value) -> &str {
    word(node, "kind")
}
/// All of its name on one line
pub fn name(node: &Value) -> String {
    let all = if node["full"].is_string() { word(node, "full") } else { word(node, "name") };
    all.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn depth(node: &Value) -> usize {
    node["d"].as_u64().unwrap_or(0) as usize
}
fn can(node: &Value, what: &str) -> bool {
    node["can"].as_array().is_some_and(|can| can.iter().any(|c| c == what))
}
fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most { text.to_string() } else { format!("{}…", text.chars().take(most - 1).collect::<String>().trim_end()) }
}
fn quoted(text: &str) -> String {
    Value::String(text.to_string()).to_string()
}

/// Whether an agent can do something with it
pub fn is_control(node: &Value) -> bool {
    CONTROLS.contains(&kind(node)) || ((kind(node) == "group" || !HOLDERS.contains(&kind(node))) && !FRAME.contains(&kind(node)) && ["press", "toggle", "set"].iter().any(|what| can(node, what)))
}

/// Whether it gets a line of its own. Pages mark whole areas as pressable, and such an area counts only when it has words and
/// holds no control.
fn stands(nodes: &[Value], at: usize) -> bool {
    let node = &nodes[at];
    // A terminal or a document, whose whole text is read by its reference
    if node["text"].is_string() {
        return true;
    }
    // A row without a name is only the place of the controls in it
    let row = ["option", "row", "treeitem"].contains(&kind(node)) && name(node).is_empty();
    if !is_control(node) || (CONTROLS.contains(&kind(node)) && !row) {
        return is_control(node);
    }
    let inside = &nodes[at + 1..at + 1 + under(nodes, at)];
    let has_words = !name(node).is_empty() || !word(node, "help").is_empty() || inside.iter().any(|n| !name(n).is_empty());
    has_words && !inside.iter().any(is_control)
}

/// Whether it belongs to the window's frame
fn frame(node: &Value) -> bool {
    FRAME.contains(&kind(node)) || word(node, "aid") == "SystemMenuBar"
}

/// How many nodes from here lie under this one
fn under(nodes: &[Value], at: usize) -> usize {
    nodes[at + 1..].iter().take_while(|n| depth(n) > depth(&nodes[at])).count()
}

/// Whether something is written or chosen in it
fn is_field(node: &Value) -> bool {
    ["textbox", "combobox", "spinbutton", "slider"].contains(&kind(node))
}

/// The words beside a control without a name: its help text, what stands in it, or its label. Where two labels are as close to it, both are
/// given, so that it goes by neither and an agent sees why.
fn near(nodes: &[Value], at: usize) -> String {
    let help = word(&nodes[at], "help");
    if !help.is_empty() {
        return cut(help, 80);
    }
    let inside = &nodes[at + 1..at + 1 + under(nodes, at)];
    if let Some(said) = inside.iter().map(name).find(|n| !n.is_empty()) {
        return cut(&said, 80);
    }
    // The words on a button are the button's own
    let of_another = |text: usize| (0..text).rev().filter(|above| depth(&nodes[*above]) < depth(&nodes[text])).scan(depth(&nodes[text]), |deepest, above| {
        let open = depth(&nodes[above]) < *deepest;
        if open { *deepest = depth(&nodes[above]) }
        Some((above, open))
    }).filter(|(_, open)| *open).any(|(above, _)| !HOLDERS.contains(&kind(&nodes[above])) && is_control(&nodes[above]) && !(above < at && at <= above + under(nodes, above)));
    let labels = |found: &mut dyn Iterator<Item = usize>| -> Vec<usize> { found.filter(|n| kind(&nodes[*n]) == "text" && !name(&nodes[*n]).is_empty() && !of_another(*n)).collect() };
    let before = labels(&mut (0..at).rev().take(6).take_while(|n| depth(&nodes[*n]) >= depth(&nodes[at])));
    let place = |n: usize| -> Option<[i64; 4]> { let b = nodes[n]["box"].as_array()?; Some([b.first()?.as_i64()?, b.get(1)?.as_i64()?, b.get(2)?.as_i64()?, b.get(3)?.as_i64()?]) };
    let Some([l, t, r, b]) = place(at) else {
        // Without places, a label stands before its field
        return before.first().map(|n| cut(&name(&nodes[*n]), 80)).unwrap_or_default();
    };
    let after = labels(&mut (at + 1 + inside.len()..nodes.len()).take(6).take_while(|n| depth(&nodes[*n]) >= depth(&nodes[at])));
    let mut beside: Vec<(i64, bool, usize)> = Vec::new();
    let mut above: Vec<(i64, usize)> = Vec::new();
    for n in before.iter().chain(&after).copied() {
        let Some([tl, tt, tr, tb]) = place(n) else { continue };
        let middle = (tt + tb) / 2;
        if middle >= t && middle <= b && (tr <= l + 4 || tl >= r - 4) {
            let left = tr <= l + 4;
            beside.push((if left { l - tr } else { tl - r }.max(0), left, n));
        } else if tb <= t + 4 && tl < r && tr > l {
            above.push((t - tb, n));
        }
    }
    beside.sort();
    above.sort();
    // A text that touches another field as closely, on its other side, may be that one's label
    let shared = |n: usize, gap: i64| {
        let Some([tl, tt, tr, tb]) = place(n) else { return false };
        let middle = (tt + tb) / 2;
        (0..nodes.len()).filter(|other| *other != at && is_field(&nodes[*other])).filter_map(place).any(|[ol, ot, or, ob]| middle >= ot && middle <= ob && if tr <= l + 4 { or <= tl + 4 && tl - or < gap } else { ol >= tr - 4 && ol - tr < gap })
    };
    beside.retain(|(gap, _, n)| name(&nodes[*n]).ends_with(':') || !shared(*n, *gap));
    let said = |n: usize| cut(&name(&nodes[n]), 80);
    match beside.as_slice() {
        [] => above.first().map(|(_, n)| said(*n)).unwrap_or_default(),
        [(_, _, one)] => said(*one),
        [(gap, left, one), (other_gap, other_left, other), ..] => {
            // A colon says which way a label points, and otherwise the one that is clearly closer is meant
            let points = |n: usize, left: bool| left && name(&nodes[n]).ends_with(':');
            if left == other_left || points(*one, *left) {
                said(*one)
            } else if points(*other, *other_left) {
                said(*other)
            } else if other_gap > &(gap * 2 + 4) {
                said(*one)
            } else {
                let (first, second) = if *left { (one, other) } else { (other, one) };
                format!("{} or {}", said(*first), said(*second))
            }
        }
    }
}

/// A value too long for one line
fn long_value(node: &Value) -> Option<&str> {
    let value = node["value"].as_str().filter(|_| ["textbox", "document"].contains(&kind(node)))?;
    (value.trim_end().contains(['\n', '\r']) || value.chars().count() > 200).then_some(value)
}

/// What it holds and the state it is in, for the brackets after its name
pub fn details(node: &Value) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    if let Some(value) = node["value"].as_str() {
        // Lines stay lines, or a note of three looks as if its breaks were lost
        let value = value.trim().lines().map(|line| line.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n");
        if (value.is_empty() || value != name(node)) && !(kind(node) == "link" || kind(node) == "option" || kind(node) == "treeitem") {
            if !value.is_empty() {
                parts.push(p("read.value", &[("value", &quoted(&cut(&value, 200)))]));
            } else if kind(node) == "textbox" {
                parts.push(p("read.empty", &[]));
            }
        }
    }
    for state in node["state"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if state != "out of view" {
            parts.push(state.to_string());
        }
    }
    parts
}

/// A control the way every tool names it: kind, name, and what sets it apart
pub fn label(node: &Value, near: &str) -> String {
    let name = cut(&name(node), 160);
    // An area a page made pressable is what its words say
    if is_control(node) && !CONTROLS.contains(&kind(node)) {
        return format!("clickable {}", quoted(if name.is_empty() { near } else { &name }));
    }
    if !name.is_empty() {
        format!("{} {}", kind(node), quoted(&name))
    } else if near.is_empty() {
        kind(node).to_string()
    } else {
        p("read.nameless", &[("kind", kind(node)), ("near", &quoted(near))])
    }
}

/// The lines of a window. `give` hands out the reference of a control. `whole` shows every row of a list, for a read of one part.
pub fn lines(nodes: &[Value], whole: bool, give: &mut dyn FnMut(&Value) -> String) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    // For each open ancestor that got a line: its depth, and the words it already said
    let mut open: Vec<(usize, String)> = Vec::new();
    let mut at = 0;
    while at < nodes.len() {
        let node = &nodes[at];
        let deep = depth(node);
        open.retain(|(d, _)| *d < deep);
        let below = under(nodes, at);
        if at > 0 && frame(node) {
            at += 1 + below;
            continue;
        }
        let indent = "  ".repeat(open.len().min(8));
        let said = name(node);
        let holder = HOLDERS.contains(&kind(node));
        if stands(nodes, at) {
            let mut details = details(node);
            if long_value(node).is_some() {
                details.retain(|part| !part.starts_with("value "));
            }
            let details = if details.is_empty() { String::new() } else { format!(" ({})", details.join(", ")) };
            let near = if said.is_empty() { near(nodes, at) } else { String::new() };
            out.push(format!("{indent}[{}] {}{details}", give(node), label(node, &near)));
            // What a terminal, a document or a field of several lines holds follows line by line
            if let Some(text) = node["text"].as_str().or(long_value(node)).filter(|t| !t.trim().is_empty()) {
                out.extend(text.lines().map(|line| format!("{indent}  {}", line.trim_end())));
            }
            open.push((deep, format!("{said} {near}")));
        } else if at > 0 && holder && !said.is_empty() && !open.iter().any(|(_, already)| already.contains(&said)) && !(kind(node) == "window" && said == name(&nodes[0])) {
            let rows = nodes[at + 1..at + 1 + below].iter().filter(|n| ["option", "row", "treeitem"].contains(&kind(n))).count();
            let count = if node["more"] == true {
                format!(" ({})", p("read.makes_rows", &[]))
            } else if rows > ROWS && !whole {
                format!(" ({})", p("read.rows", &[("count", &rows.to_string())]))
            } else {
                String::new()
            };
            out.push(format!("{indent}[{}] {} {}{count}", give(node), kind(node), quoted(&cut(&said, 160))));
            open.push((deep, String::new()));
        } else if ["text", "image", "tooltip", "progress"].contains(&kind(node)) || can(node, "text") {
            let words = node["text"].as_str().map(str::to_string).filter(|t| !t.trim().is_empty()).unwrap_or(said);
            // A control's own words stand in its name already
            let repeated = open.iter().any(|(_, already)| !words.is_empty() && already.contains(&words));
            if !words.trim().is_empty() && !repeated {
                let heading = node["heading"].as_u64().map(|level| "#".repeat(level.min(6) as usize) + " ").unwrap_or_default();
                let line = if kind(node) == "image" { p("read.image", &[("name", &quoted(&cut(&words, 160)))]) } else { words };
                let value = node["value"].as_str().filter(|_| kind(node) == "progress").map(|v| format!(" ({v})")).unwrap_or_default();
                out.extend(line.lines().map(|line| format!("{indent}{heading}{}{value}", line.trim_end())));
            }
        }
        // A long list shows its beginning
        if !whole && ["list", "tree", "table"].contains(&kind(node)) {
            let mut rows = 0;
            let mut end = at + 1;
            while end <= at + below {
                if ["option", "row", "treeitem"].contains(&kind(&nodes[end])) {
                    rows += 1;
                    if rows > ROWS {
                        break;
                    }
                }
                end += 1;
            }
            if rows > ROWS {
                let inside = lines_under(nodes, at, end, give);
                let step = "  ".repeat(open.len().min(8));
                out.extend(inside.into_iter().map(|line| format!("{step}{line}")));
                let left = nodes[end..at + 1 + below].iter().filter(|n| ["option", "row", "treeitem"].contains(&kind(n))).count();
                out.push(format!("{step}{}", p("read.more_rows", &[("count", &left.to_string())])));
                at += 1 + below;
                continue;
            }
        }
        at += 1;
    }
    out
}

/// The lines of a list's first rows
fn lines_under(nodes: &[Value], list: usize, end: usize, give: &mut dyn FnMut(&Value) -> String) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = list + 1;
    while at < end {
        let size = 1 + under(&nodes[..end], at);
        if frame(&nodes[at]) {
            at += size;
            continue;
        }
        // Each row with what is in it, as a window of its own, whose first node always shows
        out.extend(lines(&nodes[at..at + size], true, give));
        at += size;
    }
    out
}

// ---------- finding by words ----------

const FIELDS: &[&str] = &["textbox", "combobox", "list", "spinbutton", "slider", "document"];
/// Words that say what kind of thing is meant, so "Send button" finds a control named Send
fn kinds_of(word: &str) -> Option<&'static [&'static str]> {
    Some(match word {
        "button" | "btn" => &["button", "menuitem", "tab", "link", "checkbox"],
        "link" => &["link"],
        "field" | "input" | "box" => FIELDS,
        "textbox" | "searchbox" => &["textbox", "combobox", "document"],
        "checkbox" => &["checkbox"],
        "switch" | "toggle" => &["checkbox", "button"],
        "radio" => &["radio"],
        "dropdown" | "combobox" => &["combobox", "list", "button"],
        "tab" => &["tab", "button"],
        "slider" => &["slider"],
        "menuitem" | "menu" => &["menuitem", "menu", "menubar", "button"],
        "option" | "item" | "row" => &["option", "row", "treeitem", "menuitem"],
        "list" => &["list", "tree", "table"],
        "the" | "a" | "icon" => &[],
        _ => return None,
    })
}

/// Whether it is the item of the window's own menu in the corner of its title bar. It is called System in every window.
fn of_frame(nodes: &[Value], at: usize) -> bool {
    let deep = |at: usize| nodes[at]["d"].as_u64().unwrap_or(0);
    kind(&nodes[at]) == "menuitem" && (0..at).rev().find(|above| deep(*above) < deep(at)).is_some_and(|above| word(&nodes[above], "aid") == "SystemMenuBar")
}

/// The controls that go by exactly these words: the whole name, the whole label of a control without one, or a name with its kind, as
/// button "Save" or Save button. Only an action on the very control that was meant is right, so nothing looser counts here.
pub fn named(nodes: &[Value], words: &str) -> Vec<usize> {
    let flat = crate::text::plain;
    let words = flat(words);
    let goes_by = |at: usize, wanted: &str| {
        let own = flat(&name(&nodes[at]));
        if own.is_empty() { is_control(&nodes[at]) && flat(&near(nodes, at)) == wanted } else { own == wanted }
    };
    let fits = |at: usize, asked: &str| kinds_of(asked).map_or(kind(&nodes[at]) == asked, |kinds| kinds.contains(&kind(&nodes[at])));
    let all: Vec<usize> = (1..nodes.len()).filter(|at| !frame(&nodes[*at]) && !of_frame(nodes, *at)).collect();
    let controls = |found: Vec<usize>| -> Vec<usize> {
        let acts: Vec<usize> = found.iter().copied().filter(|at| stands(nodes, *at)).collect();
        if acts.is_empty() { found } else { acts }
    };
    let mut found = controls(all.iter().copied().filter(|at| goes_by(*at, &words)).collect());
    if found.is_empty() {
        let split = match words.split_once('"') {
            Some((asked, rest)) if rest.ends_with('"') && rest.len() > 1 => vec![(asked.trim(), &rest[..rest.len() - 1])],
            _ => [words.split_once(' '), words.rsplit_once(' ').map(|(name, asked)| (asked, name))].into_iter().flatten().filter(|(asked, _)| kinds_of(asked).is_some_and(|kinds| !kinds.is_empty())).collect(),
        };
        found = controls(all.iter().copied().filter(|at| split.iter().any(|(asked, wanted)| (asked.is_empty() || fits(*at, asked)) && goes_by(*at, wanted))).collect());
    }
    // The text in a box goes by the box's words, and the box is meant
    found = found.iter().copied().filter(|at| CONTROLS.contains(&kind(&nodes[*at])) || !found.iter().any(|other| is_field(&nodes[*other]) && other < at && at - other <= under(nodes, *other))).collect();
    // A row and the one thing in it can share their words, and then the thing itself is meant
    let inner: Vec<usize> = found.iter().copied().filter(|at| !found.iter().any(|other| other > at && other - at <= under(nodes, *at))).collect();
    if inner.len() == 1 { inner } else { found }
}

/// The nodes that fit the words, best first. Loose fits count only when nothing holds the words together.
pub fn find(nodes: &[Value], query: &str) -> Vec<usize> {
    let query = crate::text::plain(query);
    // button "Save" names kind and name, "Save" the name alone
    let (kind_word, exact) = match query.split_once('"') {
        Some((before, rest)) if rest.ends_with('"') && rest.len() > 1 => (Some(before.trim().to_string()), rest[..rest.len() - 1].to_string()),
        _ => (None, String::new()),
    };
    let strict = kind_word.is_some();
    let wanted = if strict { exact } else { query.clone() };
    if wanted.is_empty() {
        return Vec::new();
    }
    let (asked, words): (Vec<&str>, Vec<&str>) = if strict {
        (kind_word.as_deref().filter(|k| !k.is_empty()).into_iter().collect(), wanted.split(' ').collect())
    } else {
        wanted.split(' ').partition(|w| kinds_of(w).is_some())
    };
    let fits = |node: &Value| asked.iter().all(|w| kinds_of(w).is_none_or(|kinds| kinds.is_empty() || kinds.contains(&kind(node))) && (kinds_of(w).is_some() || *w == kind(node)));
    let phrase = words.join(" ");
    let mut found: Vec<(usize, u32)> = Vec::new();
    for (at, node) in nodes.iter().enumerate() {
        if at == 0 || FRAME.contains(&kind(node)) || of_frame(nodes, at) || (!strict && ["pane", "custom", "group"].contains(&kind(node)) && !stands(nodes, at) && (kind(node) != "group" || name(node).is_empty())) {
            continue;
        }
        let low = crate::text::plain(&name(node));
        let more = crate::text::plain(&format!("{low} {} {}", word(node, "help"), if low.is_empty() { near(nodes, at) } else { String::new() }));
        let holds = crate::text::plain(&format!("{more} {} {}", word(node, "value"), word(node, "text")));
        let rank = if low == wanted {
            6
        } else if !phrase.is_empty() && low == phrase {
            5
        } else if low.starts_with(&wanted) || (!phrase.is_empty() && low.starts_with(&phrase)) {
            4
        } else if low.contains(&wanted) || (!phrase.is_empty() && more.contains(&phrase)) {
            3
        } else if holds.contains(&wanted) {
            2
        } else if (!words.is_empty() && words.iter().all(|w| holds.contains(w))) || (words.is_empty() && fits(node)) {
            1
        } else {
            0
        };
        if rank == 0 || (strict && !fits(node)) {
            continue;
        }
        // The control before the words in it, and the kind that was asked for before another
        let score: u32 = rank * 4 + if is_control(node) { 2 } else { 0 } + if fits(node) { 1 } else { 0 };
        let score = if !asked.is_empty() && !fits(node) { score.saturating_sub(8).max(1) } else { score };
        found.push((at, score));
    }
    // Words inside a control that was found too are that control
    let hits: Vec<usize> = found.iter().map(|(at, _)| *at).collect();
    found.retain(|(at, _)| is_control(&nodes[*at]) || !hits.iter().any(|hit| hit < at && is_control(&nodes[*hit]) && at - hit <= under(nodes, *hit)));
    found.sort_by_key(|(at, score)| (std::cmp::Reverse(*score), *at));
    if found.iter().any(|(_, score)| *score >= 8) {
        found.retain(|(_, score)| *score >= 8);
    }
    found.into_iter().map(|(at, _)| at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn node(d: usize, kind: &str, name: &str) -> Value {
        json!({ "rid": format!("{d}.{kind}.{name}"), "d": d, "kind": kind, "name": name })
    }
    fn with(mut node: Value, more: Value) -> Value {
        for (key, value) in more.as_object().unwrap() {
            node[key] = value.clone();
        }
        node
    }
    fn read(nodes: &[Value], whole: bool) -> Vec<String> {
        let mut next = 0;
        lines(nodes, whole, &mut |_| {
            next += 1;
            format!("e{next}")
        })
    }
    fn window() -> Vec<Value> {
        vec![
            node(0, "window", "Notes"),
            node(1, "titlebar", ""),
            node(2, "button", "Close"),
            node(1, "pane", ""),
            node(2, "text", "Name"),
            with(node(2, "textbox", ""), json!({ "value": "", "can": ["set"] })),
            with(node(2, "button", "Save"), json!({ "can": ["press"], "state": ["disabled"] })),
            node(3, "text", "Save"),
            with(node(2, "checkbox", "Bold"), json!({ "state": ["checked"] })),
            node(2, "text", "All saved"),
        ]
    }

    #[test]
    fn a_window_reads_as_a_person_sees_it() {
        assert_eq!(read(&window(), false), ["Name", "[e1] textbox with no name, by \"Name\" (empty)", "[e2] button \"Save\" (disabled)", "[e3] checkbox \"Bold\" (checked)", "All saved"]);
    }
    #[test]
    fn a_long_list_shows_its_beginning_and_a_count() {
        let mut nodes = vec![node(0, "window", "W"), node(1, "list", "Rows")];
        nodes.extend((1..=200).map(|i| node(2, "option", &format!("Row {i}"))));
        nodes.push(node(1, "button", "Save"));
        let short = read(&nodes, false);
        assert_eq!(short.len(), 1 + ROWS + 1 + 1);
        assert_eq!(short[1], "  [e2] option \"Row 1\"");
        assert!(short[ROWS + 1].contains("170"), "{}", short[ROWS + 1]);
        assert!(short.last().unwrap().ends_with("button \"Save\""));
        assert_eq!(read(&nodes[1..202], true).len(), 200, "a read of the list itself shows every row");
    }
    #[test]
    fn a_pressable_area_shows_only_when_it_is_the_control() {
        let area = |d, name: &str| with(node(d, "group", name), json!({ "can": ["press"] }));
        let nodes = [node(0, "window", "W"), area(1, ""), area(2, ""), node(3, "button", "Start"), area(1, ""), area(1, ""), node(2, "text", "Open project")];
        assert_eq!(read(&nodes, false), ["[e1] button \"Start\"", "[e2] clickable \"Open project\""]);
    }
    #[test]
    fn a_secret_shows_only_that_it_is_filled() {
        let nodes = [node(0, "window", "W"), with(node(1, "textbox", "Password"), json!({ "state": ["secret"], "secret": true }))];
        assert_eq!(read(&nodes, false), ["[e1] textbox \"Password\" (secret)"]);
    }
    #[test]
    fn an_action_takes_only_whole_names() {
        let nodes = [node(0, "window", "W"), node(1, "button", "Erase all"), node(1, "button", "Save"), node(2, "text", "Save"), node(1, "text", "Name"), with(node(1, "textbox", ""), json!({ "can": ["set"] })), node(1, "button", "Delete"), node(1, "button", "Delete")];
        assert_eq!(named(&nodes, "Erase"), Vec::<usize>::new(), "part of a name is not the name");
        assert_eq!(named(&nodes, "erase all"), [1]);
        assert_eq!(named(&nodes, "Save"), [2]);
        assert_eq!(named(&nodes, "Save button"), [2]);
        assert_eq!(named(&nodes, "button \"Save\""), [2]);
        assert_eq!(named(&nodes, "Name"), [5], "a field by its label");
        assert_eq!(named(&nodes, "Delete"), [6, 7]);
    }
    #[test]
    fn a_field_goes_by_the_label_that_is_its_own() {
        let at = |node: Value, l: i64| with(node, json!({ "box": [l, 100, l + 60, 120] }));
        let field = || with(node(1, "textbox", ""), json!({ "can": ["set"] }));
        let after = [node(0, "window", "W"), at(field(), 10), at(node(1, "text", "Width"), 72), at(field(), 150), at(node(1, "text", "Height"), 212)];
        assert_eq!(named(&after, "Width"), [1], "its label stands after it, and nearer to it than to the next field");
        assert_eq!(named(&after, "Height"), [3]);
        let even = [node(0, "window", "W"), at(node(1, "text", "Width"), 0), at(field(), 70), at(node(1, "text", "Height"), 140)];
        assert!(!named(&even, "Width").contains(&2) && !named(&even, "Height").contains(&2), "both are as close, so the field goes by neither");
        assert_eq!(near(&even, 2), "Width or Height");
        let colon = [node(0, "window", "W"), at(node(1, "text", "Width:"), 0), at(field(), 70), at(node(1, "text", "mm"), 140)];
        assert_eq!(named(&colon, "Width:"), [2]);
        let above = [node(0, "window", "W"), with(node(1, "text", "Street"), json!({ "box": [10, 70, 60, 90] })), at(field(), 10), with(node(1, "text", "City"), json!({ "box": [10, 130, 60, 150] })), with(field(), json!({ "box": [10, 160, 70, 180], "can": ["set"] }))];
        assert_eq!((named(&above, "Street"), named(&above, "City")), (vec![2], vec![4]));
    }
    #[test]
    fn a_box_is_meant_and_not_the_text_in_it() {
        let nodes = [node(0, "window", "W"), with(node(1, "combobox", "Color"), json!({ "can": ["expand", "set"] })), with(node(2, "text", "Color"), json!({ "can": ["set"] })), with(node(2, "button", "Open"), json!({ "can": ["press"] }))];
        assert_eq!(named(&nodes, "Color"), [1]);
    }
    #[test]
    fn the_words_of_a_button_label_no_field() {
        let nodes = [node(0, "window", "W"), with(node(1, "button", "Save"), json!({ "can": ["press"] })), node(2, "text", "Save"), with(node(1, "textbox", ""), json!({ "can": ["set"] }))];
        assert_eq!(named(&nodes, "Save"), [1]);
    }
    #[test]
    fn words_find_the_control_a_person_means() {
        let nodes = window();
        let first = |query: &str| find(&nodes, query).first().map(|at| (kind(&nodes[*at]).to_string(), name(&nodes[*at])));
        assert_eq!(first("save"), Some(("button".into(), "Save".into())));
        assert_eq!(first("Save button"), Some(("button".into(), "Save".into())));
        assert_eq!(first("name field"), Some(("textbox".into(), "".into())));
        assert_eq!(first("checkbox \"Bold\""), Some(("checkbox".into(), "Bold".into())));
        assert_eq!(first("button \"Bold\"").map(|f| f.0), Some("checkbox".into()));
        assert_eq!(first("all saved"), Some(("text".into(), "All saved".into())));
        assert_eq!(first("nothing like it"), None);
        assert_eq!(find(&nodes, "save").len(), 2, "the button once, and the line that holds the word");
    }
}
