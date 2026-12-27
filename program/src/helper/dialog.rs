//! Windows' own Open, Save and folder dialogs, answered with window messages only, so nothing moves the focus or types into another
//! program. A dialog that cannot be finished stays open and is reported.
use super::{
    desktop::*,
    gate::{self, By, What},
    read,
};
use crate::{common::now_ms, sys::wide, win::DIALOG_CLASS};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};
use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

const LEFT_OPEN: &str = "The dialog is left open.";
/// Presses a button of a task dialog by its number
const TDM_CLICK_BUTTON: u32 = WM_USER + 102;
const EM_SETSEL: u32 = 0xb1;
const EM_REPLACESEL: u32 = 0xc2;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Open,
    Save,
    Folder,
}
/// An Open dialog has the file name combo box numbered 1148. A Save dialog has a file name edit numbered 1001. A folder dialog has a
/// folder edit numbered 1152. Any other dialog is not one of these.
fn kind_of(win: Win) -> Option<Kind> {
    if win.class() != DIALOG_CLASS {
        None
    } else if win.control(1148).is_some() {
        Some(Kind::Open)
    } else if win.children().into_iter().any(|c| c.class() == "Edit" && c.control_id() == 1001) {
        Some(Kind::Save)
    } else if win.children().into_iter().any(|c| c.class() == "Edit" && c.control_id() == 1152) {
        Some(Kind::Folder)
    } else {
        None
    }
}
fn name_box(dialog: Win, kind: Kind) -> Option<Win> {
    let edits = |win: Win| win.children().into_iter().filter(|c| c.class() == "Edit").collect::<Vec<_>>();
    match kind {
        Kind::Open => edits(dialog.control(1148)?).first().copied(),
        Kind::Save => edits(dialog).into_iter().find(|c| c.control_id() == 1001),
        Kind::Folder => edits(dialog).into_iter().find(|c| c.control_id() == 1152),
    }
}
/// The dialog a window is, or the one open over it. A dialog's controls arrive a moment after its window.
fn find(win: Win) -> Outcome<(Win, Kind)> {
    let end = now_ms() + 3000.min(time_left() / 3);
    loop {
        let mut hits: Vec<(Win, Kind)> = std::iter::once(win).chain(Win::all().into_iter().filter(|w| *w != win && w.visible() && w.root() == win.root())).filter_map(|w| Some((w, kind_of(w)?))).collect();
        // The one named, or the one over it that takes input
        if hits.len() > 1 {
            hits.retain(|(w, _)| w.enabled());
        }
        if let Some(hit) = hits.first() {
            return Ok(*hit);
        }
        if now_ms() > end {
            return Err(fail("NO_DIALOG", "No Open, Save or folder dialog of Windows is there."));
        }
        pause(80);
    }
}

/// A network path can take a long time to answer, so its checks run under a time limit
fn exists(path: &str) -> Outcome<bool> {
    let owned = PathBuf::from(path);
    bounded(&format!("Checking {path}"), 3000, move || Ok(owned.exists())).map_err(|_| fail("BAD_PATH", format!("'{path}' did not answer within 3 s. Nothing was done.")))
}
fn size(path: &str) -> Option<u64> {
    let owned = PathBuf::from(path);
    bounded("Reading the file's size", at_most(2000, "").ok()?, move || Ok(fs::metadata(owned).ok().map(|m| m.len()))).ok()?
}
/// Files named the path plus something more
fn siblings(path: &str) -> Option<HashSet<PathBuf>> {
    let start = format!("{}.", Path::new(path).file_name()?.to_string_lossy().to_lowercase());
    let folder = Path::new(path).parent()?.to_path_buf();
    bounded("Listing the folder", 2000, move || {
        let entries = fs::read_dir(folder).map_err(|error| fail("INTERNAL", error.to_string()))?;
        Ok(entries.flatten().filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with(&start)).map(|e| e.path()).collect())
    })
    .ok()
}
fn check_path(path: &str) -> Outcome<()> {
    let bad = |why: &str| Err(fail("BAD_PATH", format!("'{path}' {why} Nothing was done.")));
    let bytes = path.as_bytes();
    let drive = bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && &bytes[1..3] == b":\\";
    let share = path.strip_prefix(r"\\").is_some_and(|rest| rest.split('\\').filter(|p| !p.is_empty()).count() >= 2);
    if !drive && !share {
        return bad("is not a full path.");
    }
    if path[2..].contains(['<', '>', ':', '"', '|', '?', '*']) || path.chars().any(|c| c < ' ') {
        return bad("holds a character Windows does not allow in a path.");
    }
    if path.encode_utf16().count() > 259 {
        return bad("is longer than Windows allows here (259 characters).");
    }
    Ok(())
}

/// Sends a window message and waits no longer than the request has left, and at most 2 s
fn send(win: Win, message: u32, wparam: usize, lparam: isize) -> Outcome<Option<usize>> {
    let limit = at_most(2000, LEFT_OPEN)?;
    let mut result = 0usize;
    let sent = unsafe { SendMessageTimeoutW(win.h(), message, WPARAM(wparam), LPARAM(lparam), SMTO_ABORTIFHUNG, limit as u32, Some(&mut result)) };
    Ok((sent.0 != 0).then_some(result))
}
fn read_box(edit: Win) -> Outcome<Option<String>> {
    let Some(length) = send(edit, WM_GETTEXTLENGTH, 0, 0)? else { return Ok(None) };
    let mut buffer = vec![0u16; length + 1];
    let read = send(edit, WM_GETTEXT, buffer.len(), buffer.as_mut_ptr() as isize)?;
    Ok(read.map(|n| String::from_utf16_lossy(&buffer[..n.min(length)])))
}
/// Presses a button of a dialog. Posted, not sent: a refused name raises a box, and a sent message would wait on it.
fn press(win: Win, button: MESSAGEBOX_RESULT) -> Outcome<()> {
    gate::through(win, What::Window, By::Itself, |pass| {
        let (message, what) = if button == IDYES && is_task_dialog(pass.win()) { (TDM_CLICK_BUTTON, button.0) } else { (WM_COMMAND, button.0) };
        Ok(unsafe { PostMessageW(Some(pass.win().h()), message, WPARAM(what as usize), LPARAM(0)) }?)
    })
}
fn wait_gone(win: Win, limit: i64) -> bool {
    let end = now_ms() + limit;
    while win.exists() && win.visible() && now_ms() < end {
        pause(40);
    }
    !win.exists() || !win.visible()
}

/// A box over the dialog, such as an error about the name or a question about replacing a file
fn box_over(dialog: Win) -> Option<Win> {
    // A dialog takes nothing while a message of its own waits. The tip of a button under a resting pointer belongs to it as well, and locks
    // nothing.
    let tip = |w: &Win| w.class().to_lowercase().contains("tooltip");
    if dialog.enabled() { None } else { Win::all().into_iter().find(|w| w.visible() && w.owner() == dialog && w.enabled() && !tip(w)) }
}
fn is_task_dialog(win: Win) -> bool {
    win.children().into_iter().any(|c| c.class() == "DirectUIHWND")
}
/// What a box says and the buttons it has
fn box_info(win: Win) -> Value {
    let mut told = json!({ "hwnd": win.0, "title": win.text() });
    // It can take a moment to show its words
    for _ in 0..5 {
        if let Ok((nodes, _)) = read::read(win, None, 60, read::until(), None) {
            let words = |button: bool| nodes.iter().filter(|n| (n.record.kind == "button") == button && ["button", "text"].contains(&n.record.kind.as_str()) && !n.record.name.is_empty()).map(|n| n.record.name.clone()).collect::<Vec<_>>();
            if !words(false).is_empty() {
                told["text"] = json!(words(false));
                told["buttons"] = json!(words(true));
                break;
            }
        }
        pause(150);
    }
    told
}

/// `dialog.answer`: gives the dialog its path and presses its button, or cancels it
pub fn handle(_: &str, p: &Value) -> Outcome {
    let named = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
    if !named.exists() {
        return Err(fail("WINDOW_GONE", "Nothing was done."));
    }
    let paths: Vec<String> = p["paths"].as_array().into_iter().flatten().filter_map(|v| Some(v.as_str()?.trim().trim_matches('"').replace('/', "\\"))).collect();
    let (cancel, replace) = (p["cancel"] == true, p["replace"] == true);
    let (win, kind) = find(named)?;
    // Every error that goes through here leaves the dialog open and says how it stands, so nothing about it is unknown
    let about = |mut error: Failure| {
        not_acted();
        error = error.with("dialog", win.0 as i64);
        error
    };
    if cancel {
        acting("Cancel was not pressed.")?;
        // A question over it goes first
        if let Some(over) = box_over(win) {
            press(over, IDCANCEL).map_err(about)?;
            wait_gone(over, 1500);
        }
        press(win, IDCANCEL).map_err(about)?;
        return if wait_gone(win, 4000.min(time_left())) { Ok(json!({ "hwnd": win.0, "closed": true, "cancelled": true })) } else { Err(about(fail("DIALOG_OPEN", "It did not close after Cancel."))) };
    }
    if let Some(over) = box_over(win) {
        return Err(about(fail("BOX_OVER_DIALOG", format!("Nothing was done. {LEFT_OPEN}")).with("box", box_info(over))));
    }
    if paths.is_empty() {
        return Err(about(fail("BAD_PATH", format!("Give paths, or cancel. {LEFT_OPEN}"))));
    }
    if kind != Kind::Open && paths.len() > 1 {
        return Err(about(fail("BAD_PATH", format!("This dialog takes one path. {LEFT_OPEN}"))));
    }
    for path in &paths {
        check_path(path).map_err(about)?;
        let there = exists(path)?;
        if kind != Kind::Save && !there {
            return Err(about(fail("BAD_PATH", format!("'{path}' does not exist. {LEFT_OPEN}"))));
        }
        if kind == Kind::Save && there && !replace {
            return Err(about(fail("FILE_EXISTS", format!("'{path}' is there already. {LEFT_OPEN}"))));
        }
    }
    acting("Nothing was done.")?;
    if kind == Kind::Save {
        let folder = Path::new(&paths[0]).parent().unwrap_or(Path::new("")).to_path_buf();
        if !exists(&folder.to_string_lossy())? {
            let shown = folder.display().to_string();
            bounded("Making the folder", 3000, move || fs::create_dir_all(folder).map_err(|error| fail("BAD_PATH", error.to_string()))).map_err(|error| about(fail("BAD_PATH", format!("The folder '{shown}' could not be made ({}). {LEFT_OPEN}", error.message))))?;
        }
    }

    let edit = name_box(win, kind).ok_or_else(|| about(fail("NO_DIALOG", format!("The dialog has no box for a name. {LEFT_OPEN}"))))?;
    let text = if paths.len() > 1 { paths.iter().map(|p| format!("\"{p}\"")).collect::<Vec<_>>().join(" ") } else { paths[0].clone() };
    let typed = wide(&text);
    let mut holds = None;
    // A dialog that is still filling itself can put its own suggestion in the box after this
    for _ in 0..4 {
        // Put in the way typing does it. The dialog goes by what it was told while somebody typed, and a text set in one go is not among
        // that: it stood in the box, and the file was saved under the suggested name.
        let put = gate::through(win, What::Part(edit), By::Whole(&text), |pass| Ok(send(pass.into(), EM_SETSEL, 0, -1)?.is_some() && send(pass.into(), EM_REPLACESEL, 1, typed.as_ptr() as isize)?.is_some()));
        if !put.map_err(about)? {
            break;
        }
        pause(80);
        holds = read_box(edit)?;
        if holds.as_deref() == Some(&text) {
            break;
        }
    }
    if holds.as_deref() != Some(&text) {
        return Err(about(fail("NOT_SET", format!("The name box does not hold the path. {LEFT_OPEN}"))));
    }
    let was_there = kind == Kind::Save && exists(&paths[0])?;
    let (began, before) = (std::time::SystemTime::now(), if kind == Kind::Save { siblings(&paths[0]) } else { None });
    press(win, IDOK).map_err(about)?;
    let mut answered = false;
    let end = now_ms() + time_left() - 3500;
    while !wait_gone(win, 120) {
        if let Some(over) = box_over(win) {
            // The one question this may answer: a save that was asked to replace a file that is there
            let about_it = || box_info(over)["text"].to_string().to_lowercase().contains(&Path::new(&paths[0]).file_name().unwrap_or_default().to_string_lossy().to_lowercase());
            if kind == Kind::Save && replace && was_there && !answered && about_it() {
                answered = true;
                pause(150);
                press(over, IDYES).map_err(about)?;
                wait_gone(over, 2500);
                continue;
            }
            return Err(about(fail("BOX_OVER_DIALOG", "Its button was pressed, and Windows has a question or an objection.").with("box", box_info(over))));
        }
        if now_ms() > end {
            return Err(about(fail("DIALOG_OPEN", "Its button was pressed, and it is still open.").with("outcomeUnknown", true)));
        }
    }
    let files: Vec<Value> = match kind {
        Kind::Save => vec![saved(&paths[0], was_there.then_some(began), before)],
        _ => paths.iter().map(|path| json!({ "path": path, "exists": true })).collect(),
    };
    Ok(json!({ "hwnd": win.0, "closed": true, "kind": match kind { Kind::Open => "open", Kind::Save => "save", Kind::Folder => "folder" }, "files": files }))
}

/// A Save dialog closing means the app took the name. The file can come later, so this waits a little for it and says what is there.
fn saved(path: &str, replaces_since: Option<std::time::SystemTime>, before: Option<HashSet<PathBuf>>) -> Value {
    let end = now_ms() + 4000.min(time_left() - 600);
    let written = || {
        let owned = PathBuf::from(path);
        let meta = bounded("Looking at the file", 1500, move || Ok(fs::metadata(owned).ok())).ok()??;
        // One that was there before counts once it was written again
        replaces_since.is_none_or(|since| meta.modified().is_ok_and(|at| at + std::time::Duration::from_secs(2) >= since)).then_some(meta.len())
    };
    let mut last = None;
    loop {
        let now = written();
        if now.is_some() && now == last && now != Some(0) || now_ms() > end {
            if let Some(bytes) = now {
                return json!({ "path": path, "exists": true, "bytes": bytes });
            }
            break;
        }
        last = now;
        pause(150);
    }
    // Windows adds the dialog's file type to a name whose ending differs, so notes.md can land as notes.md.txt
    if let (Some(before), Some(now)) = (before, siblings(path))
        && let [other] = now.difference(&before).collect::<Vec<_>>()[..]
    {
        let shown = other.to_string_lossy().into_owned();
        return json!({ "path": shown, "asked": path, "exists": true, "bytes": size(&shown) });
    }
    json!({ "path": path, "exists": replaces_since.is_some(), "written": false })
}
