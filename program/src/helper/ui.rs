//! The requests about the controls of a window: reading them, and acting on one.
use super::{
    act::{self, Do},
    change,
    desktop::{Outcome, Win, fail},
    gate::{self, By, What},
    menu, post::{self, Button, Held},
    read::{self, Fetch},
    stage, way,
    uia::Record,
};
use serde_json::{Value, json};

pub fn handle(op: &str, p: &Value) -> Outcome {
    let win = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
    if !win.exists() {
        return Err(fail("WINDOW_GONE", ""));
    }
    // A prompt of Chrome's that has the front belongs to the window it asks about, so that one is in front as well
    // A list or prompt of Chrome's shows as long as it is there. It would close if it were brought to the front.
    let small = win.is_chrome() && !read::has_page(win);
    let with_its_prompt = small || (win.is_chrome() && Win::foreground() != win && Win::foreground().root() == win.root() && !win.minimized());
    // A covered window of Chrome's own is read as far as it goes
    let covered_chrome = win.is_chrome() && !with_its_prompt && stage::needs_unseen(win, true);
    let acts = !["ui.read", "ui.place", "ui.look", "ui.changes"].contains(&op);
    let minding = acts.then(|| stage::mind_front(win));
    if acts && op != "ui.keys" {
        post::now_works_in(win, None);
    }
    // A covered page takes an action late, and scrolls only while it is drawn
    let answer = if covered_chrome && ["ui.click", "ui.keys", "ui.scroll", "ui.fill"].contains(&op) {
        way::in_covered_chrome(win, op, p)
    } else if ["ui.keys", "ui.fill"].contains(&op) && !win.is_chrome() && stage::is_beside_front(win) {
        // A page that is minimized shows its controls only for the step
        stage::unseen(win, || way::in_covered_chrome(win, op, p))
    } else if !covered_chrome && !with_its_prompt && stage::needs_unseen(win, acts) { stage::unseen(win, || on_window(win, op, p)) } else { on_window(win, op, p) };
    drop(minding);
    if let Err(error) = &answer {
        stage::trace(&format!("{op} ended with {} {}", error.code, error.message));
    }
    answer
}

fn on_window(win: Win, op: &str, p: &Value) -> Outcome {
    match op {
        "ui.read" => {
            let scope = p["scope"].is_object().then(|| Record::from(&p["scope"]));
            let fetch = match p["fetch"].as_str() {
                Some("each") => Some(Fetch::Each),
                Some("together") => Some(Fetch::Together),
                Some("whole") => Some(Fetch::Whole),
                _ => None,
            };
            let most = p["max"].as_u64().unwrap_or(5000) as usize;
            let began = std::time::Instant::now();
            // A slow app gives what it gave by then
            let until = read::until().min(began + std::time::Duration::from_secs(10));
            let (nodes, end) = read::read(win, scope.as_ref(), most, until, fetch)?;
            let took = began.elapsed().as_millis() as u64;
            let mut answer = json!({ "nodes": nodes.iter().map(|node| read::json(node, scope.is_some())).collect::<Vec<_>>(), "complete": end.word().is_none(), "readMs": took });
            if win.is_chrome() && read::has_page(win) && (stage::needs_unseen(win, false) || !stage::draws_page(win)) {
                answer["undrawn"] = json!(true);
            }
            if read::only_frame(win) {
                answer["onlyFrame"] = json!(true);
            }
            if let Some(why) = end.word() {
                answer["why"] = json!(why);
            }
            Ok(answer)
        }
        "ui.act" => act::act(win, &Record::from(&p["target"]), Do::from(p)?),
        "ui.click" => way::click(win, p),
        "ui.keys" => way::keys(win, p),
        "ui.fill" => way::fill(win, p),
        "ui.scroll" => way::scroll(win, p),
        "ui.look" => {
            let target = p["target"].is_object().then(|| Record::from(&p["target"]));
            // What the real mouse and keyboard are about to do counts for what is typed next, as the same by messages does
            let into = target.as_ref().filter(|_| p["works"] == true).and_then(|record| read::resolve(win, record, read::until()).ok()).and_then(|e| e.hwnd()).filter(|own| post::is_edit(*own));
            if into.is_some() || p["works"] != true {
                post::now_works_in(win, into);
            }
            change::begin(win, target, p["drags"] == true, p["want"].as_bool())
        }
        "ui.changes" => change::since(win, p["look"].as_u64().unwrap_or(0)),
        "ui.row" => read::row(win, p["name"].as_str().unwrap_or("")),
        "ui.menu" => menu::choose(win, p),
        "ui.place" => way::place(win, p),
        "ui.post" => posted(win, p),
        _ => Err(fail("INVALID_ARGUMENT", format!("Unknown op '{op}'"))),
    }
}

/// One action by window messages. It says only that the messages went out.
fn posted(win: Win, p: &Value) -> Outcome {
    let place = |v: &Value| Some((v[0].as_i64()? as i32, v[1].as_i64()? as i32));
    let at = || place(&p["at"]).ok_or_else(|| fail("INVALID_ARGUMENT", "It needs a point."));
    let has = |key: &str| p["held"].as_array().is_some_and(|held| held.iter().any(|h| h == key));
    let held = Held { control: has("control"), shift: has("shift"), alt: has("alt") };
    // The control's own window when the caller names one, and otherwise the one with the app's focus
    let what = p["child"].as_i64().map_or(What::Focus, |child| What::Part(Win(child as isize)));
    match p["do"].as_str().unwrap_or("") {
        "click" => {
            let (x, y) = at()?;
            let button = match p["button"].as_str() {
                Some("right") => Button::Right,
                Some("middle") => Button::Middle,
                _ => Button::Left,
            };
            let hit = post::at(win, x, y);
            gate::through(win, What::Point(x, y), By::Pointer, |pass| post::click(pass, button, p["count"].as_u64().unwrap_or(1) as u32, held))?;
            return Ok(json!({ "sent": true, "to": hit.class(), "at": hit.rect() }));
        }
        "hover" => {
            let (x, y) = at()?;
            gate::through(win, What::Point(x, y), By::Pointer, post::hover)?;
        }
        "wheel" => {
            let (x, y) = at()?;
            let turns = |i: usize| p["notches"][i].as_i64().unwrap_or(0) as i32;
            gate::through(win, What::Point(x, y), By::Pointer, |pass| post::wheel(pass, turns(0), turns(1)))?;
        }
        "type" => {
            let text = p["text"].as_str().unwrap_or("");
            gate::through(win, what, By::Text(text), |pass| if post::is_edit(pass.into()) { post::into_edit(pass, text) } else { post::text(pass, text) })?;
        }
        "key" => {
            let (key, held) = post::parse(p["key"].as_str().unwrap_or(""))?;
            gate::through(win, what, By::Keys, |pass| post::key(pass, key, held))?;
        }
        other => return Err(fail("INVALID_ARGUMENT", format!("Unknown action '{other}'."))),
    }
    Ok(json!({ "sent": true }))
}
