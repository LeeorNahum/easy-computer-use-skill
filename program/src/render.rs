//! Turns results and errors into the text an agent reads, with the phrases in text/messages.json.
use crate::text::{self, phrase as p};
use serde_json::Value;

fn list(value: &Value) -> impl Iterator<Item = &str> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str)
}
fn join(parts: Vec<String>, with: &str) -> String {
    parts.into_iter().filter(|part| !part.trim().is_empty()).collect::<Vec<_>>().join(with)
}
fn quoted(value: &Value) -> String {
    Value::String(value.as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ")).to_string()
}

/// What an error says of a part of a call, once earlier parts of the same call have acted
pub fn of_a_part(text: &str, part: &str) -> String {
    text.replace("so nothing was done", &format!("so this {part} was not started")).replace("Nothing was done.", &format!("This {part} was not started."))
}
/// Why an action is unsure. Whatever stopped it speaks of itself alone, and something was sent before.
pub fn why_unsure(code: &str, detail: &str) -> String {
    let own = |text: &str| ["Nothing was done.", "Nothing was sent.", "Nothing was pressed."].iter().fold(text.to_string(), |text, claim| text.replace(claim, "")).trim().to_string();
    let detail = own(detail);
    if !detail.is_empty() {
        return detail;
    }
    let message = text::error(code).0;
    own(&message.split(", so nothing was").next().map_or(String::new(), |said| format!("{}.", said.trim_end_matches('.'))))
}

pub fn error_text(code: &str, detail: &str, data: &Value) -> String {
    let (message, hint) = text::error(code);
    let mut parts = vec![format!("{code}: {message}"), detail.trim().to_string(), hint.to_string()];
    let before: Vec<&Value> = data["done"].as_array().into_iter().flatten().filter(|field| field["control"].is_string()).collect();
    if !before.is_empty() {
        parts.iter_mut().for_each(|part| *part = of_a_part(part, "field"));
    }
    // Only a field that is known to hold what was asked is told as set
    let (set, other): (Vec<&Value>, Vec<&Value>) = before.into_iter().partition(|field| field["state"] != "unsure" && field["asAsked"] != false);
    if !set.is_empty() {
        parts.push(p("act.fields_done", &[("items", &set.iter().filter_map(|field| field["control"].as_str()).collect::<Vec<_>>().join(", "))]));
    }
    for field in other {
        let item = field["control"].as_str().unwrap_or("");
        parts.push(match (field["state"] == "unsure", field["arrived"].as_array().map(Vec::as_slice)) {
            (true, Some([there, of])) => p("act.field_arriving", &[("item", item), ("there", &there.to_string()), ("of", &of.to_string())]),
            (true, _) => p("act.field_unsure", &[("item", item), ("why", field["why"].as_str().unwrap_or(""))]).replace("  ", " "),
            _ => p("act.field_not_as_asked", &[("item", item)]),
        });
    }
    if let Some(left) = data["notStarted"].as_u64().filter(|n| *n > 0) {
        parts.push(p("act.fields_left", &[("count", &left.to_string())]));
    }
    // What the message says already is not said again
    if message.contains("nothing was") {
        parts[1] = ["Nothing was done.", "Nothing was sent."].iter().fold(parts[1].clone(), |detail, claim| detail.replace(claim, "")).trim().to_string();
    }
    parts.dedup();
    join(parts, " ")
}

pub fn result(tool: &str, data: &Value) -> String {
    match tool {
        "list_windows" => listed(data),
        "open_app" => opened(data),
        "manage_window" => managed(data),
        "screenshot" => pictured(data),
        "file_dialog" => dialog(data),
        "clipboard" => clipboard(data),
        "status" => status(data),
        "read_window" => read(data),
        "find" => found(data),
        "click" | "press_key" | "scroll" => acted(data, true),
        "fill" => join(data["fields"].as_array().into_iter().flatten().map(|field| acted(field, false)).collect(), "\n"),
        "wait_for" => waited(data),
        "run_steps" => stepped(data),
        _ => data.to_string(),
    }
}

/// The window a result is about
fn head(data: &Value) -> String {
    format!("{} {} {}", data["window"].as_str().unwrap_or(""), data["app"].as_str().unwrap_or(""), quoted(&data["title"])).trim().to_string()
}

/// A place on the screen: its corner, then its size
fn place(v: &Value) -> String {
    let n = |at: usize| v[at].as_i64().unwrap_or(0);
    format!("{},{} {}x{}", n(0), n(1), n(2), n(3))
}
fn words(state: &Value) -> Vec<String> {
    list(state).map(|word| word.replace('_', " ")).collect()
}

fn listed(data: &Value) -> String {
    let windows = data["windows"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let mut lines = vec![p("list.computer", &[("computer", data["computer"].as_str().unwrap_or("")), ("count", &windows.len().to_string())])];
    if data["locked"] == true {
        lines.push(p("list.locked", &[]));
    }
    for window in windows {
        let mut about = words(&window["state"]);
        if let Some(over) = window["over"].as_str() {
            about.push(p("list.over", &[("window", over)]));
        }
        if let Some(number) = window["display"].as_u64() {
            about.push(p("list.on_display", &[("number", &number.to_string())]));
        }
        let by = &window["openedBy"];
        if by["you"] == true {
            about.push(p("list.by_you", &[]));
        } else if by.is_object() {
            about.push(p(if by["there"] == true { "list.by_other" } else { "list.by_gone" }, &[("harness", by["harness"].as_str().unwrap_or("another harness"))]));
        }
        let about = if about.is_empty() { String::new() } else { format!(" ({})", about.join(", ")) };
        // A minimized window has no place worth knowing
        let at = if list(&window["state"]).any(|word| word == "minimized") { String::new() } else { format!(" at {}", place(&window["place"])) };
        lines.push(format!("{}{at}{about}", head(window)));
    }
    for display in data["displays"].as_array().into_iter().flatten() {
        let scale = format!("{:.0}", display["scale"].as_f64().unwrap_or(1.0) * 100.0);
        let main = if display["main"] == true { p("list.main", &[]) } else { String::new() };
        lines.push(p("list.display", &[("number", &display["display"].to_string()), ("place", &place(&display["place"])), ("main", &main), ("scale", &scale)]));
    }
    lines.join("\n")
}

fn opened(data: &Value) -> String {
    if data["noWindow"] == true {
        return p("open.no_window", &[("app", data["app"].as_str().unwrap_or(""))]);
    }
    let said = if data["unsure"] == true { "open.unsure" } else if data["already"] == true { "open.already" } else { "open.opened" };
    format!("{}\n{}", head(data), p(said, &[]))
}

fn managed(data: &Value) -> String {
    let mut parts = Vec::new();
    if data["closed"] == true {
        parts.push(p("manage.closed", &[]));
    } else if let Some(asks) = data["opened"].as_array().and_then(|opened| opened.first()) {
        parts.push(p("manage.asks", &[("window", asks["window"].as_str().unwrap_or("")), ("title", &quoted(&asks["title"]))]));
    } else if data["action"] == "close" {
        parts.push(p("manage.still_open", &[]));
    } else if data["action"] == "front" {
        parts.push(p(if data["front"] == true { "manage.front" } else { "manage.not_front" }, &[]));
    } else if data["place"].is_null() {
        parts.push(p("manage.minimized", &[]));
    } else {
        let state = words(&data["state"]);
        parts.push(p("manage.now", &[("place", &place(&data["place"])), ("state", &if state.is_empty() { String::new() } else { format!(", {}", state.join(", ")) })]));
    }
    format!("{}\n{}", head(data), join(parts, " "))
}

fn pictured(data: &Value) -> String {
    let mut parts = vec![p("shot.size", &[("width", &data["width"].to_string()), ("height", &data["height"].to_string())])];
    if data["blank"] == true {
        parts.push(p("shot.blank", &[]));
    }
    if let Some(path) = data["path"].as_str() {
        parts.push(p("shot.saved", &[("path", path)]));
    }
    let head = if data["window"].is_string() { head(data) } else { String::new() };
    join(vec![head, join(parts, " ")], "\n")
}

fn dialog(data: &Value) -> String {
    let mut parts = vec![p(if data["cancelled"] == true { "dialog.cancelled" } else { "dialog.answered" }, &[])];
    for file in data["files"].as_array().into_iter().flatten() {
        let path = file["path"].as_str().unwrap_or("");
        parts.push(match (file["exists"] == true && file["written"] != false, file["bytes"].as_u64()) {
            (true, Some(bytes)) => p("dialog.file", &[("path", path), ("bytes", &bytes.to_string())]),
            (true, None) => p("dialog.there", &[("path", path)]),
            (false, _) => p("dialog.missing", &[("path", path)]),
        });
    }
    for window in data["opened"].as_array().into_iter().flatten() {
        parts.push(p("act.opened", &[("window", window["window"].as_str().unwrap_or("")), ("title", &quoted(&window["title"]))]));
    }
    join(parts, " ")
}

fn clipboard(data: &Value) -> String {
    match data["action"].as_str() {
        Some("set") => return p("clipboard.set", &[]),
        Some("clear") => return p("clipboard.cleared", &[]),
        _ => {}
    }
    let mut parts = Vec::new();
    if let Some(text) = data["text"].as_str() {
        parts.push(p("clipboard.text", &[("text", text)]));
    }
    let files = list(&data["files"]).collect::<Vec<_>>().join("\n");
    if !files.is_empty() {
        parts.push(p("clipboard.files", &[("files", &files)]));
    }
    if data["picture"].is_object() {
        parts.push(p("clipboard.picture", &[("width", &data["picture"]["width"].to_string()), ("height", &data["picture"]["height"].to_string())]));
    }
    if let Some(path) = data["picture"]["path"].as_str() {
        parts.push(p("shot.saved", &[("path", path)]));
    }
    if parts.is_empty() {
        parts.push(p(if data["empty"] == true { "clipboard.empty" } else { "clipboard.other" }, &[]));
    }
    join(parts, "\n")
}

fn status(data: &Value) -> String {
    let mut lines = vec![p("status.fine", &[("version", data["version"].as_str().unwrap_or("")), ("agents", &data["server"]["agents"].to_string())])];
    if data["locked"] == true {
        lines.push(p("status.locked", &[]));
    }
    for helper in data["helpers"].as_array().into_iter().flatten() {
        if let Some(error) = helper["lastError"].as_str() {
            lines.push(p("status.helper", &[("for", helper["for"].as_str().unwrap_or("")), ("state", error)]));
        }
    }
    lines.join("\n")
}

fn read(data: &Value) -> String {
    let text = data["text"].as_str().unwrap_or("");
    let mut parts = vec![head(data), if text.is_empty() && data["incomplete"].is_null() { p("read.nothing", &[]) } else { text.to_string() }];
    if let Some(more) = data["more"].as_str() {
        parts.push(p("read.cut", &[("count", &data["left"].to_string()), ("more", more)]));
    }
    parts.push(incomplete(data));
    if data["undrawn"] == true {
        parts.push(p("read.undrawn", &[]));
    }
    if data["onlyFrame"] == true {
        parts.push(p("read.only_frame", &[]));
    }
    parts.push(over(data));
    join(parts, "\n")
}
/// The dialog that waits over a window
fn over(data: &Value) -> String {
    let over = &data["over"];
    if over.is_object() { p("act.over", &[("window", over["window"].as_str().unwrap_or("")), ("title", &quoted(&over["title"]))]) } else { String::new() }
}
fn incomplete(data: &Value) -> String {
    match data["incomplete"].as_str() {
        Some("count") => p("read.incomplete_count", &[]),
        Some("time") => p("read.incomplete_time", &[]),
        Some(_) => p("read.incomplete_failed", &[]),
        None => String::new(),
    }
}

fn found(data: &Value) -> String {
    let count = data["count"].as_u64().unwrap_or(0);
    let mut parts = vec![head(data)];
    parts.push(if count == 0 { p("find.none", &[("query", &quoted(&data["query"]))]) } else { data["text"].as_str().unwrap_or("").to_string() });
    if count > 20 {
        parts.push(p("find.more", &[("count", &(count - 20).to_string())]));
    }
    for (key, phrase) in [("moreRows", "find.more_rows"), ("undrawn", "read.undrawn"), ("onlyFrame", "read.only_frame")] {
        if data[key] == true {
            parts.push(p(phrase, &[]));
        }
    }
    parts.push(incomplete(data));
    join(parts, "\n")
}

/// What an action did, from what was seen: the control itself, what is around it, and windows that opened or closed
fn acted(data: &Value, with_window: bool) -> String {
    let control = data["control"].as_str().unwrap_or("");
    let mut parts = Vec::new();
    let state = data["state"].as_str().unwrap_or("done");
    let now = list(&data["now"]).collect::<Vec<_>>().join(", ");
    let around = |key: &str| list(&data["around"][key]).collect::<Vec<_>>().join(", ");
    let (changed, new, went) = (around("changed"), around("new"), around("gone"));
    let (apart, opened): (Vec<&Value>, Vec<&Value>) = data["opened"].as_array().into_iter().flatten().partition(|window| window["apart"] == true);
    let closed_again = data["closedAgain"] == true;
    if let Some([there, of]) = data["arrived"].as_array().map(Vec::as_slice) {
        parts.push(p("act.arriving", &[("there", &there.to_string()), ("of", &of.to_string())]));
    } else if data["noSign"] == true && data["dragged"] == true {
        parts.push(p("act.no_drop", &[]));
    } else if data["noSign"] == true {
        // A window looks different for many reasons, so that alone is no sign
        parts.push(p(if ["changed", "changing"].contains(&data["picture"].as_str().unwrap_or("")) { "act.no_sign_changed" } else { "act.no_sign" }, &[]));
    } else if data["unseen"] == true {
        parts.push(p("act.not_seen", &[]));
    } else if state == "unsure" {
        parts.push(match data["why"].as_str() {
            Some(why) => p("act.unsure", &[("why", why)]),
            None => p("act.not_shown", &[]),
        });
    } else if data["secret"] == true {
        parts.push(p("act.secret", &[]));
    } else if data["already"] == true {
        parts.push(p("act.already", &[]));
    } else if data["asAsked"] == false {
        parts.push(p("act.not_as_asked", &[]));
    } else if data["changed"] != true && changed.is_empty() && new.is_empty() && went.is_empty() && opened.is_empty() && data["shown"].as_array().is_none_or(Vec::is_empty) && !closed_again && data["goneAround"] != true && data["texts"].is_null() && data["menuClosed"] != true && data["closed"] != true && data["chose"].is_null() && data["nearby"] != "only" && data["copied"] != true {
        // Where nothing can be read, its picture says more
        parts.push(p(match data["picture"].as_str() { Some("changed") => "act.picture_changed", Some("changing") => "act.picture_changing", Some("same") => "act.picture_same", _ if data["cut"] == true => "act.cut", _ => "act.nothing" }, &[]));
    } else {
        parts.push(p(if data["nearby"] == "only" { "act.once" } else { "act.done" }, &[]));
    }
    if let Some(chose) = data["chose"].as_str() {
        parts.push(p("act.chose", &[("name", &Value::from(chose).to_string())]));
    }
    if data["titled"].is_string() && data["closed"] != true {
        parts.push(p("act.titled", &[("title", &quoted(&data["titled"]))]));
    }
    if data["menuClosed"] == true {
        parts.push(p("act.menu_closed", &[]));
    }
    if data["copied"] == true {
        parts.push(p("act.copied", &[]));
    }
    if data["goneAround"] == true && data["closed"] != true {
        parts.push(p("act.gone_around", &[]));
    }
    if data["gone"] == true && data["closed"] != true {
        parts.push(p("act.gone", &[("control", control)]));
    }
    if !now.is_empty() && data["secret"] != true {
        parts.push(p("act.now", &[("control", control), ("state", &now)]));
    }
    if let Some(at) = data["scrolled"].as_f64() {
        parts.push(p("act.scrolled", &[("control", control), ("percent", &at.to_string())]));
    }
    if data["reads"].as_str().is_some_and(|name| !name.is_empty()) {
        parts.push(p("act.reads", &[("control", control), ("name", &quoted(&data["reads"]))]));
    }
    for part in data["shown"].as_array().into_iter().flatten() {
        let holds = list(&part["holds"]).collect::<Vec<_>>().join(", ");
        parts.push(p(if holds.is_empty() { "act.shown_empty" } else { "act.shown" }, &[("window", part["window"].as_str().unwrap_or("")), ("items", &holds)]));
    }
    for window in opened {
        parts.push(p("act.opened", &[("window", window["window"].as_str().unwrap_or("")), ("title", &quoted(&window["title"]))]));
        let holds = list(&window["holds"]).collect::<Vec<_>>().join(", ");
        if !holds.is_empty() {
            parts.push(p("act.holds", &[("items", &holds)]));
        }
    }
    for window in apart {
        parts.push(p("act.also_new", &[("window", window["window"].as_str().unwrap_or("")), ("title", &quoted(&window["title"]))]));
    }
    if closed_again {
        parts.push(p("act.closed_again", &[("window", data["window"].as_str().unwrap_or("it"))]));
    }
    if data["leftOpen"] == true {
        parts.push(p("act.left_open", &[]));
    }
    if data["closed"] == true {
        parts.push(p("act.closed", &[]));
    }
    if data["nearby"].is_string() && data["pointing"].is_null() {
        parts.push(p(if data["nearby"] == "also" { "act.also" } else if state == "done" { "act.afterward" } else { "act.nearby" }, &[]));
    }
    for (key, items) in [("act.changed", &changed), ("act.new", &new), ("act.went", &went)] {
        if !items.is_empty() {
            parts.push(p(key, &[("items", items)]));
        }
    }
    parts.push(over(data));
    if let Some(seconds) = data["pointing"].as_i64() {
        parts.push(p("act.pointing", &[("seconds", &seconds.to_string())]));
    }
    if data["tookFront"] == true || data["tookFront"] == "kept" {
        parts.push(p("act.kept_front", &[]));
    }
    let texts = data["texts"].as_array().into_iter().flatten().map(|new| p("act.new_text", &[("in", new["in"].as_str().unwrap_or("")), ("text", new["text"].as_str().unwrap_or(""))]));
    let said = join(std::iter::once(join(parts, " ")).chain(texts).collect(), "\n");
    if with_window { format!("{}\n{said}", head(data)) } else { said }
}

fn stepped(data: &Value) -> String {
    let steps = data["steps"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let mut parts: Vec<String> = Vec::new();
    // The window is named once for as long as the steps stay in it
    let mut last = "";
    for (nth, step) in steps.iter().enumerate() {
        let text = step["text"].as_str().unwrap_or("");
        let said = match text.split_once('\n') {
            Some((head, rest)) if !last.is_empty() && head == last => rest,
            _ => text,
        };
        last = text.split('\n').next().filter(|head| head.starts_with('w')).unwrap_or(last);
        parts.push(format!("{}. {}: {said}", nth + 1, step["tool"].as_str().unwrap_or("")));
    }
    let left = list(&data["left"]).collect::<Vec<_>>().join(", ");
    if !left.is_empty() {
        let nth = steps.len().to_string();
        parts.push(match data["stopped"].as_str() {
            Some("time") => p("steps.out_of_time", &[("left", &left)]),
            _ => p("steps.stopped", &[("nth", &nth), ("left", &left)]),
        });
    }
    join(parts, "\n")
}

fn waited(data: &Value) -> String {
    let seconds = data["seconds"].to_string();
    if data["closed"] == true {
        return p("wait.closed", &[("seconds", &seconds)]);
    }
    if data["opens"] == true {
        return format!("{}\n{}", head(data), p("wait.open", &[("seconds", &seconds)]));
    }
    let said = if data["met"] == true { p("wait.met", &[("seconds", &seconds)]) } else { p("wait.not_yet", &[("seconds", &seconds), ("watch", data["watch"].as_str().unwrap_or(""))]) };
    // A wait for a window that is not there yet has none to name
    let head = if data["window"].is_string() { head(data) } else { String::new() };
    join(vec![head, said, list(&data["seen"]).collect::<Vec<_>>().join("\n")], "\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_changed_picture_does_not_make_text_arrive() {
        let said = |data: Value| result("press_key", &data);
        let text = said(json!({ "state": "unsure", "noSign": true, "picture": "changed" }));
        assert!(text.contains("nothing shows") && text.contains("looks different") && !text.contains("Done"), "{text}");
        let drag = result("click", &json!({ "state": "unsure", "noSign": true, "dragged": true }));
        assert!(drag.contains("nothing shows whether it was dropped") && !drag.contains("Done"), "{drag}");
        assert!(said(json!({ "state": "done", "picture": "same" })).contains("looks the same"));
        assert!(said(json!({ "state": "done", "picture": "changed", "changed": true })).contains("Done."), "what can be read comes first");
    }
    #[test]
    fn a_search_says_what_it_could_not_look_through() {
        let none = |more: Value| { let mut data = json!({ "query": "beta", "count": 0, "text": "" }); for (key, value) in more.as_object().unwrap() { data[key] = value.clone(); } result("find", &data) };
        assert!(none(json!({ "moreRows": true })).contains("holds more rows"));
        assert!(none(json!({ "undrawn": true })).contains("manage_window with action front"));
        assert!(!none(json!({})).contains("rows"));
    }
    #[test]
    fn nothing_was_done_is_said_only_where_it_is_true() {
        let after = error_text("ELEMENT_NOT_FOUND", "", &json!({ "done": [{ "control": "[e1] textbox \"Name\"" }], "notStarted": 0 }));
        assert!(after.contains("so this field was not started") && !after.to_lowercase().contains("nothing was"), "{after}");
        let cut_off = json!({ "control": "[e78] textbox \"Text\"", "state": "unsure", "why": "Part of the text was sent, and the rest was not." });
        let after = error_text("ELEMENT_STALE", "", &json!({ "done": [{ "control": "[e1] textbox \"Name\"", "state": "done" }, cut_off.clone(), { "control": "[e2] textbox \"City\"", "state": "done", "asAsked": false }], "notStarted": 0 }));
        assert!(after.contains("Set before this one: [e1] textbox \"Name\"."), "only what is known to be set: {after}");
        assert!(after.contains("unsure whether [e78] textbox \"Text\" was set. Part of the text was sent, and the rest was not."), "{after}");
        assert!(after.contains("[e2] textbox \"City\" was filled, and it does not hold what was asked"), "{after}");
        assert!(!error_text("ELEMENT_STALE", "", &json!({ "done": [cut_off.clone()] })).contains("Set before"), "nothing is known to be set");
        assert!(error_text("ELEMENT_NOT_FOUND", "", &json!({})).contains("so nothing was done"));
        assert_eq!(error_text("ELEMENT_DISABLED", "e21 is button \"Start\". Nothing was done.", &json!({})).to_lowercase().matches("nothing was done").count(), 1);
        let why = why_unsure("NOT_IN_VIEW", "Nothing was done.");
        assert!(why.contains("no place on the screen") && !why.to_lowercase().contains("nothing was"), "{why}");
        assert_eq!(why_unsure("TIMEOUT", "The app did not answer. Nothing was done."), "The app did not answer.");
    }
}
