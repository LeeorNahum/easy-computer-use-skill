//! Moving, sizing, minimizing and closing a window, and saying what became of it.
use super::{
    act::windows_of,
    desktop::*,
    gate::{self, By, What},
};
use serde_json::{Value, json};
use windows::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

/// `manage.<action>`. The front helper brings windows forward.
pub fn handle(op: &str, p: &Value) -> Outcome {
    let win = Win(p["hwnd"].as_i64().unwrap_or(0) as isize);
    if !win.exists() {
        return Err(fail("WINDOW_GONE", "Nothing was done."));
    }
    if win.hung() {
        return Err(fail("APP_NOT_RESPONDING", "Nothing was done."));
    }
    let action = op.split('.').nth(1).unwrap_or("");
    acting("Nothing was done.")?;
    let show = |how: SHOW_WINDOW_CMD| drop(unsafe { ShowWindowAsync(win.h(), how) });
    let mut result = json!({});
    match action {
        "minimize" => {
            // The one in front hands the front to the next window, as when a person minimizes it. Otherwise Windows goes on naming it as
            // the front one, and what a person types goes nowhere.
            show(if Win::foreground() == win { SW_MINIMIZE } else { SW_SHOWMINNOACTIVE });
            wait_for(1500, || win.minimized());
        }
        "maximize" => {
            // SW_SHOWMAXIMIZED takes the front, so the place it would have is set on its own
            let mut at = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let front = Win::foreground();
            unsafe { GetWindowPlacement(win.h(), &mut at) }?;
            at.showCmd = SW_SHOWMAXIMIZED.0 as u32;
            unsafe { SetWindowPlacement(win.h(), &at) }?;
            wait_for(1500, || win.maximized());
            settle(win, front);
        }
        "restore" => {
            show(SW_SHOWNOACTIVATE);
            wait_for(1500, || !win.minimized() && !win.maximized());
        }
        "move" => place(win, p)?,
        "close" => {
            let before = windows_of(win);
            // Everything else here also works on a window that a dialog blocks, since that is the way to get at the dialog
            gate::through(win, What::Window, By::Itself, |pass| Ok(unsafe { PostMessageW(Some(pass.win().h()), WM_CLOSE, WPARAM(0), LPARAM(0)) }?))?;
            // It closes, or asks about unsaved work in a window of its own or inside this one
            let mut asked = Vec::new();
            wait_for(at_most(4000, "Closing was asked for.")?, || {
                asked = windows_of(win).difference(&before).copied().filter(|w| w.enabled()).collect::<Vec<Win>>();
                !win.exists() || !win.visible() || !asked.is_empty()
            });
            result["closed"] = json!(!win.exists() || !win.visible());
            if !asked.is_empty() && win.exists() {
                result["opened"] = json!(asked.iter().map(|w| json!({ "hwnd": w.0, "title": w.text() })).collect::<Vec<_>>());
            }
            return Ok(result);
        }
        _ => return Err(fail("INVALID_ARGUMENT", format!("Unknown action '{action}'."))),
    }
    // Windows moves it there in steps
    let mut last = win.seen_rect();
    wait_for(700, || {
        pause(40);
        let now = win.seen_rect();
        std::mem::replace(&mut last, now) == now
    });
    Ok(result)
}

/// Waits until something holds, for so long
fn wait_for(limit: i64, mut holds: impl FnMut() -> bool) -> bool {
    let end = crate::common::now_ms() + limit.min(time_left());
    loop {
        if holds() {
            return true;
        }
        if crate::common::now_ms() > end {
            return false;
        }
        pause(20);
    }
}
/// A window that took the front though nobody asked for that gives it back
fn settle(win: Win, front: Win) {
    if front != win && !front.is_none() && Win::foreground() == win {
        super::front::return_to(front, 800);
    }
}

/// Puts the window as a person sees it at a place, without the invisible border Windows adds
fn place(win: Win, p: &Value) -> Outcome<()> {
    let pair = |v: &Value| Some([v[0].as_i64()? as i32, v[1].as_i64()? as i32]);
    let (corner, size) = (pair(&p["place"]), pair(&p["size"]));
    if win.minimized() || win.maximized() {
        let _ = unsafe { ShowWindowAsync(win.h(), SW_SHOWNOACTIVATE) };
        wait_for(1500, || !win.minimized() && !win.maximized());
    }
    // More than once, since a window that comes to a display with another scale changes its size and its border by itself
    for _ in 0..3 {
        let (whole, seen) = (win.rect(), win.seen_rect());
        let border = [seen[0] - whole[0], seen[1] - whole[1], whole[2] - seen[2], whole[3] - seen[3]];
        let [x, y] = corner.unwrap_or([seen[0], seen[1]]);
        let [w, h] = size.unwrap_or([seen[2], seen[3]]);
        if [x, y, w, h] == seen {
            break;
        }
        unsafe { SetWindowPos(win.h(), None, x - border[0], y - border[1], w + border[2], h + border[3], SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS) }?;
        wait_for(600, || win.seen_rect() == [x, y, w, h]);
    }
    Ok(())
}

