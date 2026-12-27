//! Goes down a menu by its words, such as File, Export. A classic menu bar takes the command itself, so nothing opens. Any other
//! menu is opened step by step through UI Automation.
use super::{
    act::{self, Do},
    change,
    desktop::{Outcome, Win, fail, not_acted, pause},
    gate::{self, By, What},
    post,
    read::{self, Node},
    uia::Record,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::*,
    UI::WindowsAndMessaging::*,
};

/// How long a menu may take to show its items
const OPENS_MS: u64 = 1500;

/// Which of the items is meant. The dots of an item that asks more count, since "Print" and "Print..." do different things. They can
/// be left out when only one item fits then.
fn which(items: &[String], word: &str) -> Result<usize, super::desktop::Failure> {
    let whole = |text: &str| crate::text::plain(text.split('\t').next().unwrap_or(""));
    let bare = |text: &str| whole(text).trim_end_matches("...").trim().to_string();
    let fits = |same: &dyn Fn(&str) -> bool| items.iter().enumerate().filter(|(_, item)| same(item)).map(|(at, _)| at).collect::<Vec<_>>();
    let exact = fits(&|item| whole(item) == whole(word));
    let found = if exact.is_empty() { fits(&|item| bare(item) == bare(word)) } else { exact };
    match found.as_slice() {
        [one] => Ok(*one),
        [] => Err(missing(word, items.to_vec())),
        several => Err(fail("SEVERAL_FOUND", format!("\"{word}\" fits {} items of the menu: {}.", several.len(), several.iter().map(|at| format!("\"{}\"", items[*at])).collect::<Vec<_>>().join(", ")))),
    }
}

/// The words a classic menu shows for an item: without its shortcut, and without the sign that underlines a letter
fn shown(text: &str) -> String {
    text.split('\t').next().unwrap_or("").replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&").trim().to_string()
}

fn missing(word: &str, offered: Vec<String>) -> super::desktop::Failure {
    fail("OPTION_NOT_FOUND", format!("The menu has no \"{word}\".")).with("offered", json!(offered.into_iter().filter(|o| !o.is_empty()).take(40).collect::<Vec<_>>()))
}

/// `ui.menu`: the item at the end of a path of words
pub fn choose(win: Win, p: &Value) -> Outcome {
    let path: Vec<String> = p["path"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
    if path.is_empty() {
        return Err(fail("INVALID_ARGUMENT", "The path of the menu is empty."));
    }
    let bar = unsafe { GetMenu(win.h()) };
    if !bar.is_invalid() && unsafe { GetMenuItemCount(Some(bar)) } > 0 {
        return classic(win, bar, &path);
    }
    by_opening(win, &path)
}

// ---------- a classic menu bar ----------

fn words(menu: HMENU, at: i32) -> String {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetMenuStringW(menu, at as u32, Some(&mut buffer), MF_BYPOSITION) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

fn classic(win: Win, bar: HMENU, path: &[String]) -> Outcome {
    let mut menu = bar;
    for (level, word) in path.iter().enumerate() {
        let count = unsafe { GetMenuItemCount(Some(menu)) };
        let items: Vec<String> = (0..count).map(|at| words(menu, at)).collect();
        let items: Vec<String> = items.iter().map(|item| shown(item)).collect();
        let at = which(&items, word)?;
        let last = level + 1 == path.len();
        let below = unsafe { GetSubMenu(menu, at as i32) };
        // A person cannot get past an entry that is greyed out, so nothing behind it can be meant
        if unsafe { GetMenuState(menu, at as u32, MF_BYPOSITION) } & (MF_GRAYED.0 | MF_DISABLED.0) != 0 {
            return Err(fail("ELEMENT_DISABLED", format!("\"{word}\" in the menu is disabled.")));
        }
        if !last {
            if below.is_invalid() {
                return Err(fail("OPTION_NOT_FOUND", format!("\"{word}\" has no menu of its own.")));
            }
            // The app brings the items up to date when their menu is about to open
            unsafe { SendMessageTimeoutW(win.h(), WM_INITMENUPOPUP, WPARAM(below.0 as usize), LPARAM(at as isize), SMTO_ABORTIFHUNG, 2000, None) };
            menu = below;
            continue;
        }
        let id = unsafe { GetMenuItemID(menu, at as i32) };
        if id == u32::MAX {
            return Err(fail("INVALID_ARGUMENT", format!("\"{word}\" opens a menu. Name the item in it too.")));
        }
        let open = act::windows_of(win);
        let look = change::before(win, None).ok();
        gate::through(win, What::Window, By::Itself, |pass| post::command(pass, id))?;
        let mut answer = ended(win, &open, "menu command");
        if let Some(look) = look.filter(|_| answer["opened"].is_null() && win.exists()) {
            answer["around"] = look.now(None);
        }
        return Ok(answer);
    }
    unreachable!("a path has a last word")
}

/// Watches for a window the item opens, which comes a moment after the menu has closed
fn ended(win: Win, open: &std::collections::HashSet<Win>, way: &str) -> Value {
    let end = Instant::now() + Duration::from_millis(1000);
    loop {
        let opened: Vec<Value> = act::windows_of(win).difference(open).map(|w| json!({ "hwnd": w.0, "title": w.text() })).collect();
        if !opened.is_empty() || Instant::now() >= end || !win.exists() {
            let mut answer = json!({ "state": "done", "way": way, "changed": false });
            if !opened.is_empty() {
                answer["opened"] = json!(opened);
            }
            return answer;
        }
        pause(40);
    }
}

// ---------- any other menu ----------

/// The items that show now, in the window and in the menus that opened beside it
fn items(win: Win, before: &std::collections::HashSet<Win>, until: Instant) -> Vec<(Win, Node)> {
    let mut found: Vec<(Win, Node)> = Vec::new();
    for place in act::windows_of(win).difference(before).copied() {
        let nodes = read::read(place, None, 4000, until, None).map(|(nodes, _)| nodes).unwrap_or_default();
        for node in nodes.into_iter().filter(|n| ["menuitem", "checkbox", "radio"].contains(&n.record.kind.as_str())) {
            // What a menu inside a menu holds can stand in the windows of both
            if node.record.rid.is_empty() || !found.iter().any(|(_, n)| n.record.rid == node.record.rid) {
                found.push((place, node));
            }
        }
    }
    let mut own = read::menu_items(win).unwrap_or_default();
    // The title bar holds a menu of Windows' own
    own.retain(|n| n.record.name != "System");
    if own.is_empty() {
        // The items of some classic menus have no id by which to know them again, and get one only from their place in a whole read
        let nodes = read::read(win, None, 4000, until, None).map(|(nodes, _)| nodes).unwrap_or_default();
        own = nodes.into_iter().filter(|n| n.record.kind == "menuitem" && n.record.name != "System").collect();
    }
    for node in own {
        // An open menu can stand in the window's own list too
        if !found.iter().any(|(_, n)| n.record.rid == node.record.rid) {
            found.push((win, node));
        }
    }
    found
}

fn by_opening(win: Win, path: &[String]) -> Outcome {
    let until = read::until();
    let before = act::windows_of(win);
    let mut opened: Vec<(Win, Record)> = Vec::new();
    // Closes what was opened on the way when the path leads nowhere
    let shut = |opened: &[(Win, Record)]| {
        if let Some((place, first)) = opened.first() {
            let _ = act::act(*place, first, Do::Open(false));
            not_acted(); // opening a menu and closing it again changes nothing
        }
    };
    // Items that were listed when the menu before them was looked for
    let mut known: Option<Vec<(Win, Node)>> = None;
    for (level, word) in path.iter().enumerate() {
        let end = until.min(Instant::now() + Duration::from_millis(if level == 0 { 0 } else { OPENS_MS }));
        let (place, item) = loop {
            let all = known.take().unwrap_or_else(|| items(win, &before, until));
            let mut all: Vec<(Win, Node)> = all.into_iter().filter(|(_, n)| !opened.iter().any(|(_, r)| r.rid == n.record.rid)).collect();
            let names: Vec<String> = all.iter().map(|(_, n)| n.record.name.clone()).collect();
            match which(&names, word) {
                Ok(at) => {
                    let item = all.remove(at);
                    known = Some(all);
                    break item;
                }
                Err(error) if Instant::now() >= end || error.code == "SEVERAL_FOUND" => {
                    shut(&opened);
                    return Err(error);
                }
                Err(_) => {}
            }
            pause(60);
        };
        if !item.element.enabled() {
            shut(&opened);
            return Err(fail("ELEMENT_DISABLED", format!("\"{word}\" in the menu is disabled.")));
        }
        if level + 1 == path.len() {
            let open = act::windows_of(win);
            let mut answer = act::act(place, &item.record, Do::Press)?;
            if answer["opened"].is_null() {
                let later = ended(win, &open, "menu");
                if later["opened"].is_array() {
                    answer["opened"] = later["opened"].clone();
                }
            }
            return Ok(answer);
        }
        match act::act(place, &item.record, Do::Open(true)) {
            Ok(_) => known = None,
            // Some menus list their items while they are closed, and those can be pressed as they are. Others open with a press.
            Err(error) if error.code == "NO_WAY" => {
                let listed = known.as_ref().is_some_and(|all| which(&all.iter().map(|(_, n)| n.record.name.clone()).collect::<Vec<_>>(), &path[level + 1]).is_ok());
                if !listed {
                    known = None;
                    act::act(place, &item.record, Do::Press)?;
                }
            }
            Err(error) => {
                shut(&opened);
                return Err(error);
            }
        }
        opened.push((place, item.record));
    }
    unreachable!("a path has a last word")
}

#[cfg(test)]
mod tests {
    use super::{shown, which};

    fn chosen(items: &[&str], word: &str) -> Result<usize, String> {
        which(&items.iter().map(|i| shown(i)).collect::<Vec<_>>(), word).map_err(|error| error.code)
    }

    #[test]
    fn a_menu_item_is_the_one_whose_words_were_given() {
        assert_eq!(chosen(&["Print", "Print...", "Exit"], "Print..."), Ok(1));
        assert_eq!(chosen(&["Print", "Print…", "Exit"], "print..."), Ok(1));
        assert_eq!(chosen(&["Print", "Print..."], "Print"), Ok(0));
        assert_eq!(chosen(&["Save &As...\tCtrl+Shift+S"], "Save as"), Ok(0), "the dots can be left out when one fits");
        assert_eq!(chosen(&["Find && Replace…"], "Find & Replace"), Ok(0));
        assert_eq!(chosen(&["Export", "Export"], "Export"), Err("SEVERAL_FOUND".into()));
        assert_eq!(chosen(&["Open"], "Close"), Err("OPTION_NOT_FOUND".into()));
    }
}
