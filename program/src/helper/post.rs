//! Acts through window messages: mouse and key messages posted to the very window under a point or with the focus. The
//! pointer and the front window stay as they are. A message says nothing about whether the app used it, so what became of it
//! is for the caller to see.
use super::{
    desktop::{Outcome, Win, fail, lock, pause},
    front,
    gate::Pass,
    stage,
};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::ScreenToClient,
    System::Threading::{AttachThreadInput, GetCurrentThreadId},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Button {
    Left,
    Right,
    Middle,
}

const LEFT_DOWN: usize = 0x0001;
const RIGHT_DOWN: usize = 0x0002;
const SHIFT_DOWN: usize = 0x0004;
const CONTROL_DOWN: usize = 0x0008;
const MIDDLE_DOWN: usize = 0x0010;

/// Every message that acts goes out here, and only with a pass
fn post(_: &Pass, win: Win, message: u32, w: usize, l: isize) -> Outcome<()> {
    Ok(unsafe { PostMessageW(Some(win.h()), message, WPARAM(w), LPARAM(l)) }?)
}
/// The second half of a press. The first can have closed the part it went to, and then there is nothing to let go of.
fn post_up(pass: &Pass, win: Win, message: u32, w: usize, l: isize) -> Outcome<()> {
    post(pass, win, message, w, l).or_else(|error| if win.exists() { Err(error) } else { Ok(()) })
}
fn point(x: i32, y: i32) -> isize {
    (((y & 0xffff) << 16) | (x & 0xffff)) as isize
}
/// A point of the screen as this window counts
fn inside(win: Win, x: i32, y: i32) -> (i32, i32) {
    let mut at = POINT { x, y };
    let _ = unsafe { ScreenToClient(win.h(), &mut at) };
    (at.x, at.y)
}

/// The innermost window at a point of the screen, within a top-level one, whatever covers it
pub fn at(top: Win, x: i32, y: i32) -> Win {
    let mut win = top;
    for _ in 0..40 {
        let (cx, cy) = inside(win, x, y);
        let mut child = Win::from(unsafe { ChildWindowFromPointEx(win.h(), POINT { x: cx, y: cy }, CWP_SKIPINVISIBLE) });
        if child.is_none() || child == win {
            // Windows names no part of a window that lets the pointer through, as one does while it is out of sight for a step
            let holds = |part: &Win| {
                let [l, t, w, h] = part.rect();
                (l..l + w).contains(&x) && (t..t + h).contains(&y)
            };
            let direct = |part: &Win| Win::from(unsafe { GetAncestor(part.h(), GA_PARENT) }) == win;
            child = win.children().into_iter().find(|part| part.visible() && direct(part) && holds(part)).unwrap_or(win);
        }
        // Chromium draws in a window of its own that lies over the page and takes no input
        if child.is_none() || child == win || child.class() == "Intermediate D3D Window" {
            break;
        }
        win = child;
    }
    win
}

/// The keys held during a click or another key
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Held {
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
}
impl Held {
    pub fn any(self) -> bool {
        self.control || self.shift || self.alt
    }
    pub fn codes(self) -> Vec<u16> {
        [(self.control, VK_CONTROL), (self.shift, VK_SHIFT), (self.alt, VK_MENU)].into_iter().filter(|(is, _)| *is).map(|(_, key)| key.0).collect()
    }
    fn flags(self) -> usize {
        (if self.control { CONTROL_DOWN } else { 0 }) | (if self.shift { SHIFT_DOWN } else { 0 })
    }
}

/// Where and when this process clicked last
static LAST_CLICK: LazyLock<Mutex<Option<(std::time::Instant, i32, i32)>>> = LazyLock::new(Mutex::default);
/// Two single clicks in quick succession at one place are a double click to an app, so the second waits until they are not
pub fn single_again(x: i32, y: i32) {
    let Some((at, lx, ly)) = *lock(&LAST_CLICK) else { return };
    let (wide, high) = unsafe { (GetSystemMetrics(SM_CXDOUBLECLK), GetSystemMetrics(SM_CYDOUBLECLK)) };
    let left = i64::from(unsafe { GetDoubleClickTime() }) + 30 - at.elapsed().as_millis() as i64;
    if left > 0 && (x - lx).abs() <= wide && (y - ly).abs() <= high {
        pause(left);
    }
}
pub fn clicked_at(x: i32, y: i32) {
    *lock(&LAST_CLICK) = Some((std::time::Instant::now(), x, y));
}

/// Clicks where the pass says. False where the click can have been lost.
pub fn click(pass: &Pass, button: Button, count: u32, held: Held) -> Outcome<bool> {
    let (top, (x, y)) = (pass.win(), pass.at());
    let win = at(top, x, y);
    let (cx, cy) = inside(win, x, y);
    let l = point(cx, cy);
    let (down, up, double, state) = match button {
        Button::Left => (WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, LEFT_DOWN),
        Button::Right => (WM_RBUTTONDOWN, WM_RBUTTONUP, WM_RBUTTONDBLCLK, RIGHT_DOWN),
        Button::Middle => (WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MBUTTONDBLCLK, MIDDLE_DOWN),
    };
    // A classic button looks up which window is really under the pointer, so a covered one takes only its own message
    if button == Button::Left && count <= 1 && !held.any() && is_button(win) {
        return press(pass, win);
    }
    single_again(x, y);
    let keys = if held.any() { Some(Shared::with(win, held)?) } else { None };
    post(pass, win, WM_MOUSEMOVE, held.flags(), l)?;
    pause(30);
    for nth in 0..count.clamp(1, 3) {
        // The second press of a double click is a message of its own
        post(pass, win, if nth == 1 { double } else { down }, state | held.flags(), l)?;
        // A classic list has the mouse for itself until the button is up, and a real move of the pointer meanwhile chooses all rows up to there
        if !win.class().to_lowercase().contains("listbox") {
            pause(20);
        }
        post_up(pass, win, up, held.flags(), l)?;
        pause(20);
    }
    clicked_at(x, y);
    if keys.is_some() { settle_held(win) } else { settle(win) }
    drop(keys);
    Ok(true)
}

/// The classic control that the last keys or text went to, for each window. What was chosen in it is still chosen then, whichever control the
/// window gives the keyboard to.
static WORKED: LazyLock<Mutex<HashMap<Win, Win>>> = LazyLock::new(Mutex::default);
pub fn works_in(top: Win, part: Win) -> bool {
    lock(&WORKED).get(&top) == Some(&part)
}
/// Anything else that is done in the window ends it
pub fn now_works_in(top: Win, part: Option<Win>) {
    match part {
        Some(part) => drop(lock(&WORKED).insert(top, part)),
        None => drop(lock(&WORKED).remove(&top)),
    }
}

pub fn is_button(win: Win) -> bool {
    win.class().to_lowercase().contains("button")
}
/// Presses a classic button. False where the press can have been lost.
pub fn press_button(pass: &Pass) -> Outcome<bool> {
    press(pass, pass.into())
}
fn press(pass: &Pass, button: Win) -> Outcome<bool> {
    let top = button.top();
    if Win::foreground() != top {
        return press_asleep(pass, button, top);
    }
    // A person's click moves the focus to the button as well
    give_focus_by_click(button);
    // Posted, so a dialog it opens holds nobody
    post(pass, button, BM_CLICK, 0, 0)?;
    Ok(true)
}
/// The longest wait for the turn to join an app. A field that opens a message when it is left keeps the click that left it, and with that the
/// turn, until somebody answers the message. Its own buttons, and the other windows of the app, must not wait for that.
pub const TURN_MS: i64 = 300;
/// Presses a button of a window that is not in front. The press would wake the window, and a dialog or a form then gives the focus back to
/// whatever had it, where a button that is down at that moment loses its click. So the window is woken first, and the button pressed before
/// the window can go to sleep again. A dialog that the press opens holds this only for a moment.
fn press_asleep(pass: &Pass, button: Win, top: Win) -> Outcome<bool> {
    const LONGEST_MS: u32 = 400;
    const WORKS_MS: i64 = 3000;
    let (mine, theirs) = (unsafe { GetCurrentThreadId() }, button.thread());
    if !button.pumping(1000) || !top.pumping(1000) {
        post(pass, button, BM_CLICK, 0, 0)?;
        return Ok(false);
    }
    let turn = front::join_turn_within(TURN_MS);
    if turn.is_none() && is_awake(top) {
        // The message that holds the turn. It is awake for as long as that lasts, and a button of a window that is awake takes its click as it is.
        let answered = unsafe { SendMessageTimeoutW(button.h(), BM_CLICK, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, LONGEST_MS, None) }.0 != 0 || button.pumping(WORKS_MS);
        let still_held = front::join_turn_within(0).is_none();
        stage::trace(&format!("pressed a button of a message that holds the turn: answered {answered}, still held {still_held}"));
        return Ok(!button.exists() || (answered && still_held));
    }
    unsafe {
        if !AttachThreadInput(mine, theirs, true).as_bool() {
            post(pass, button, BM_CLICK, 0, 0)?;
            return Ok(false);
        }
        no_click_on_focus(button, true);
        let _ = SetActiveWindow(top.h());
        if is_windows_own(button) {
            if !is_radio(button) {
                let _ = SetFocus(Some(button.h()));
            }
        } else {
            focus_as_if_clicked(button);
        }
        no_click_on_focus(button, false);
        let awake = Win::from(GetActiveWindow()) == top && (is_radio(button) || Win::from(GetFocus()) == button);
        let answered = SendMessageTimeoutW(button.h(), BM_CLICK, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, LONGEST_MS, None).0 != 0;
        let error = GetLastError();
        let _ = AttachThreadInput(mine, theirs, false);
        drop(turn);
        if !answered && button.exists() && ![ERROR_SUCCESS, ERROR_TIMEOUT].contains(&error) {
            return Err(windows::core::Error::from(error).into());
        }
        // An app can work for a while on what the button stands for. It takes messages in turn, so once it answers the next one it has the press.
        let answered = answered || button.pumping(WORKS_MS);
        stage::trace(&format!("pressed a button of a window that was not in front: awake {awake}, answered {answered}"));
        Ok(awake && answered)
    }
}
/// Whether a window is the active one of its app, in front or not
fn is_awake(top: Win) -> bool {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(top.thread(), &mut info) }.is_ok() && Win::from(info.hwndActive) == top
}
/// A button of Windows itself, and not one that an app has made out of it, as Windows Forms does
fn is_windows_own(win: Win) -> bool {
    win.class().eq_ignore_ascii_case("button")
}
/// A radio button of Windows itself, which takes the focus in the middle of a click
fn is_radio(win: Win) -> bool {
    const RADIO: [u32; 2] = [0x4, 0x9];
    is_windows_own(win) && RADIO.contains(&(win.style().0 & 0xf))
}
/// Whether a radio button of the newer control library lets the focus press it. The older one does not know the message.
fn no_click_on_focus(button: Win, on: bool) {
    const BM_SETDONTCLICK: u32 = 0x00F8;
    unsafe { SendMessageTimeoutW(button.h(), BM_SETDONTCLICK, WPARAM(on.into()), LPARAM(0), SMTO_ABORTIFHUNG, 1000, None) };
}
/// Scrolls a classic list so that a row shows, with a few above it
pub fn show_row(list: Win, row: usize) -> bool {
    const LB_SETTOPINDEX: u32 = 0x0197;
    let answered = unsafe { SendMessageTimeoutW(list.h(), LB_SETTOPINDEX, WPARAM(row.saturating_sub(2)), LPARAM(0), SMTO_ABORTIFHUNG, 2000, None) };
    answered.0 != 0
}
/// Has a window do what an item of its classic menu bar stands for
pub fn command(pass: &Pass, id: u32) -> Outcome<()> {
    post(pass, pass.win(), WM_COMMAND, id as usize, 0)
}

/// Moves the pointer there for the app alone
pub fn hover(pass: &Pass) -> Outcome<()> {
    let (x, y) = pass.at();
    let win = at(pass.win(), x, y);
    let (cx, cy) = inside(win, x, y);
    post(pass, win, WM_MOUSEMOVE, 0, point(cx, cy))
}

/// Turns the wheel over a point, in notches: down and right when positive
pub fn wheel(pass: &Pass, across: i32, down: i32) -> Outcome<()> {
    let (x, y) = pass.at();
    let win = at(pass.win(), x, y);
    // The wheel's place is on the screen, unlike a click's
    for _ in 0..down.abs().min(100) {
        post(pass, win, WM_MOUSEWHEEL, ((-down.signum() * WHEEL_DELTA as i32) << 16) as u32 as usize, point(x, y))?;
    }
    for _ in 0..across.abs().min(100) {
        post(pass, win, WM_MOUSEHWHEEL, ((across.signum() * WHEEL_DELTA as i32) << 16) as u32 as usize, point(x, y))?;
    }
    settle(win);
    Ok(())
}

/// Waits until the app has worked off what was posted before, for a moment at most
fn settle(win: Win) {
    win.pumping(1500);
}
/// The same for keys that are held meanwhile. Windows hands an app such a question before the messages posted earlier, so one answer
/// proves nothing. Several with pauses between them do, and an app that is slow to answer is asked more often.
fn settle_held(win: Win) {
    let (mut left, mut asked) = (4, 0);
    while left > 0 && asked < 8 {
        let began = std::time::Instant::now();
        win.pumping(1500);
        if began.elapsed().as_millis() > 20 {
            left = 4;
        }
        left -= 1;
        asked += 1;
        pause(10);
    }
}

// ---------- keys ----------

/// The part of a window that has the keyboard now, by Windows' own word. A window behind others often has it nowhere, and only its app knows
/// which part gets it when the window comes forward. What had it last is no answer: when Notepad's search opens, that is still the text.
pub fn keyboard_in(top: Win) -> Option<Win> {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(top.thread(), &mut info) }.ok()?;
    let focus = Win::from(info.hwndFocus);
    if !focus.is_none() && (focus == top || focus.top() == top) {
        return Some(focus);
    }
    in_menu(top).then_some(top)
}
/// Whether a menu is open that takes all keys of the window's thread, whichever part of it they are sent to
pub fn in_menu(top: Win) -> bool {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(top.thread(), &mut info) }.is_ok() && (info.flags & (GUI_INMENUMODE | GUI_POPUPMENUMODE)).0 != 0
}
/// Whether a part of a window is one of those in which newer Windows apps draw their controls. Messages with keys do not reach these.
pub fn is_island(part: Win) -> bool {
    part.class().contains("InputSite") || part.class().contains("DesktopChildSiteBridge")
}
/// The part that keys can be sent to when no control is named, or None when only the real keyboard is sure to reach the right one
pub fn takes_keys(top: Win) -> Option<Win> {
    match keyboard_in(top) {
        Some(part) => Some(part).filter(|part| part.visible() && !is_island(*part)),
        // A window without parts has nothing to choose from
        None => (!top.children().iter().any(|part| part.visible())).then_some(top),
    }
}
/// The same, or the window itself
pub fn focus_of(top: Win) -> Win {
    keyboard_in(top).unwrap_or(top)
}
/// Whether a classic control has the focus of its app right now, which a window behind others often gives to none of its parts
pub fn has_focus(part: Win) -> bool {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe { GetGUIThreadInfo(part.thread(), &mut info) }.is_ok() && Win::from(info.hwndFocus) == part
}
/// Gives a classic control the focus within its own app. The window stays where it is, which it does not when the control is asked
/// through UI Automation.
///
/// Leaving the field that had it can have the app show a message, which holds whoever moved the focus until it is answered. So this lets go
/// then, and the window is blocked.
pub fn give_focus(part: Win) -> bool {
    if has_focus(part) {
        return true;
    }
    let top = part.top();
    let free = top.enabled();
    super::desktop::unless_held(super::desktop::time_left(), move || focus_with(part, false), || free && top.exists() && !top.enabled()).unwrap_or(false)
}
/// The same before a click. A radio button that gets the focus in another way presses itself, and the click would be a second one. One of
/// Windows itself takes the focus in the middle of the click, so it gets none here. In Windows Forms the one Windows draws can be told not to
/// press itself, and the one it draws itself looks whether the left button is down.
fn give_focus_by_click(part: Win) -> bool {
    if is_radio(part) {
        return false;
    }
    no_click_on_focus(part, true);
    let has = focus_with(part, true);
    no_click_on_focus(part, false);
    has
}
fn focus_with(part: Win, pressed: bool) -> bool {
    let has = || has_focus(part);
    if has() {
        return true;
    }
    if !part.pumping(1000) {
        return false;
    }
    let _turn = front::join_turn_within(TURN_MS);
    unsafe {
        let (mine, theirs) = (GetCurrentThreadId(), part.thread());
        if !AttachThreadInput(mine, theirs, true).as_bool() {
            return false;
        }
        if pressed {
            focus_as_if_clicked(part);
        } else {
            let _ = SetFocus(Some(part.h()));
        }
        let _ = AttachThreadInput(mine, theirs, false);
    }
    has()
}
/// Moves the focus with the left button down for the app, while its input is shared
fn focus_as_if_clicked(part: Win) {
    unsafe {
        let mut keys = [0u8; 256];
        let down = GetKeyboardState(&mut keys).is_ok();
        let before = keys[VK_LBUTTON.0 as usize];
        if down {
            keys[VK_LBUTTON.0 as usize] = 0x80;
            let _ = SetKeyboardState(&keys);
        }
        let _ = SetFocus(Some(part.h()));
        if down {
            keys[VK_LBUTTON.0 as usize] = before;
            let _ = SetKeyboardState(&keys);
        }
    }
}
/// Whether a classic box hides what is typed
pub fn hides_text(win: Win) -> bool {
    const EM_GETPASSWORDCHAR: u32 = 0x00D2;
    let mut sign = 0usize;
    is_edit(win) && unsafe { SendMessageTimeoutW(win.h(), EM_GETPASSWORDCHAR, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 1000, Some(&mut sign)) }.0 != 0 && sign != 0
}

/// The window of the older console, which holds a shell when no other terminal does
pub const CONSOLE: &str = "ConsoleWindowClass";
/// A scan code that belongs to no key
const NO_KEY: isize = 0x55;
/// Turns with every letter for a console, also from one piece of a text to the next
static EVERY_OTHER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Runs the line in a console window. The console makes a character of its own out of the key, which comes after all the letters that still
/// wait, so those have to be worked off before it and it before the next ones.
pub fn run_line(pass: &Pass) -> Outcome<()> {
    settle_held(pass.into());
    key(pass, VK_RETURN, Held::default())?;
    settle_held(pass.into());
    Ok(())
}

/// Types text, one message for each character. A line break is refused here, since as a character it is the same as Enter.
pub fn text(pass: &Pass, text: &str) -> Outcome<()> {
    let win = pass.into();
    if text.contains(['\r', '\n']) {
        return Err(fail("NO_WAY", "A line break cannot go in as a character."));
    }
    let top = win.top();
    let console = win.class() == CONSOLE;
    for (at, unit) in text.encode_utf16().enumerate() {
        // The window can have taken and lost the front in the middle of the text
        stage::ready_for_keys(top)?;
        // A console takes several of one letter for a key that repeats, which PowerShell counts wrong. Two that differ in the place of their
        // key stay two, and no key has that place.
        let place = if console && EVERY_OTHER.fetch_xor(true, std::sync::atomic::Ordering::Relaxed) { NO_KEY << 16 } else { 0 };
        post(pass, win, WM_CHAR, unit as usize, 1 | place)?;
        // An app's queue holds ten thousand messages
        if at % 500 == 499 {
            settle(win);
        }
    }
    settle(win);
    Ok(())
}

const EM_SETSEL: u32 = 0x00B1;
const EM_REPLACESEL: u32 = 0x00C2;

/// Whether a window is a classic edit box, also under the longer class names of Windows Forms and rich text
pub fn is_edit(win: Win) -> bool {
    win.class().to_lowercase().contains("edit")
}

/// Where the choice in a classic edit box begins and ends. It tells only of the first 65,535 characters.
pub fn chosen_in(edit: Win) -> Option<(usize, usize)> {
    const EM_GETSEL: u32 = 0x00B0;
    let mut both = 0usize;
    let answered = unsafe { SendMessageTimeoutW(edit.h(), EM_GETSEL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 1000, Some(&mut both)) };
    (answered.0 != 0 && both != 0xffff_ffff).then_some((both & 0xffff, (both >> 16) & 0xffff))
}
/// All the text of a classic edit box
pub fn text_of(edit: Win) -> Option<String> {
    let ask = |message, size: usize, into: isize| {
        let mut answer = 0usize;
        let answered = unsafe { SendMessageTimeoutW(edit.h(), message, WPARAM(size), LPARAM(into), SMTO_ABORTIFHUNG, 1000, Some(&mut answer)) };
        (answered.0 != 0).then_some(answer)
    };
    let mut buffer = vec![0u16; ask(WM_GETTEXTLENGTH, 0, 0)? + 1];
    let length = ask(WM_GETTEXT, buffer.len(), buffer.as_mut_ptr() as isize)?;
    Some(String::from_utf16_lossy(&buffer[..length.min(buffer.len())]))
}

/// Replaces all that a classic edit box holds. Its app hears of this as of typing, which it does not when the text is set.
pub fn fill_edit(pass: &Pass, text: &str) -> Outcome<()> {
    let win = pass.into();
    let answered = unsafe { SendMessageTimeoutW(win.h(), EM_SETSEL, WPARAM(0), LPARAM(-1), SMTO_ABORTIFHUNG, 2000, None) };
    if answered.0 == 0 {
        return Err(fail("APP_NOT_RESPONDING", "The box did not answer in time."));
    }
    const ES_MULTILINE: u32 = 0x0004;
    // An app made with Windows Forms can look at each letter as it is typed. A field with a mask holds nothing for its app otherwise.
    if win.class().starts_with("WindowsForms10.EDIT") && win.style().0 & ES_MULTILINE == 0 && !text.contains(['\n', '\r']) && text.chars().count() <= 300 {
        return letter_by_letter(win, text);
    }
    into_edit(pass, text)
}
/// Writes over what is chosen in a box, one letter after the other, each taken before the next
fn letter_by_letter(win: Win, text: &str) -> Outcome<()> {
    let send = |message: u32, what: usize, more: isize| if unsafe { SendMessageTimeoutW(win.h(), message, WPARAM(what), LPARAM(more), SMTO_ABORTIFHUNG, 3000, None) }.0 == 0 { Err(fail("APP_NOT_RESPONDING", "The box did not take the text in time.")) } else { Ok(()) };
    send(WM_CLEAR, 0, 0)?;
    for unit in text.encode_utf16() {
        send(WM_CHAR, unit as usize, 1)?;
    }
    // A box that completes words has added the rest of one, and has it chosen
    if let (Some((from, to)), Some(held)) = (chosen_in(win), text_of(win))
        && from < to && to == held.encode_utf16().count() && from >= text.encode_utf16().count()
    {
        send(WM_CLEAR, 0, 0)?;
    }
    Ok(())
}

/// Tells the app that the row chosen in a classic list has changed, as the list does by itself only for the mouse and keys
pub fn list_changed(list: Win) {
    const LBN_SELCHANGE: usize = 1;
    let parent = Win::from(unsafe { GetAncestor(list.h(), GA_PARENT) });
    let what = (LBN_SELCHANGE << 16) | (list.control_id() as usize & 0xffff);
    unsafe { SendMessageTimeoutW(parent.h(), WM_COMMAND, WPARAM(what), LPARAM(list.0), SMTO_ABORTIFHUNG, 3000, None) };
}

/// The same for a drop-down list, which has notices of its own
pub fn combo_changed(combo: Win) {
    const CBN_SELCHANGE: usize = 1;
    const CBN_SELENDOK: usize = 9;
    let parent = Win::from(unsafe { GetAncestor(combo.h(), GA_PARENT) });
    for notice in [CBN_SELENDOK, CBN_SELCHANGE] {
        let what = (notice << 16) | (combo.control_id() as usize & 0xffff);
        unsafe { SendMessageTimeoutW(parent.h(), WM_COMMAND, WPARAM(what), LPARAM(combo.0), SMTO_ABORTIFHUNG, 3000, None) };
    }
}
/// Whether a classic edit box only shows its text
pub fn read_only(win: Win) -> bool {
    const ES_READONLY: u32 = 0x0800;
    is_edit(win) && win.style().0 & ES_READONLY != 0
}

/// Adds text after what a classic edit box holds
pub fn append_edit(pass: &Pass, text: &str) -> Outcome<()> {
    if !end_of_edit(pass.into()) {
        return Err(fail("APP_NOT_RESPONDING", "The box did not answer in time."));
    }
    into_edit(pass, text)
}
/// Puts the caret of a classic edit box after its last character
pub fn end_of_edit(win: Win) -> bool {
    let mut length = 0usize;
    let asked = unsafe { SendMessageTimeoutW(win.h(), WM_GETTEXTLENGTH, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 2000, Some(&mut length)) };
    let put = unsafe { SendMessageTimeoutW(win.h(), EM_SETSEL, WPARAM(length), LPARAM(length as isize), SMTO_ABORTIFHUNG, 2000, None) };
    asked.0 != 0 && put.0 != 0
}
/// Gives a box the focus and leaves the caret, or what is chosen, as it was. A box can choose all it holds when it gets the focus.
pub fn focus_as_it_is(win: Win) {
    let chosen = chosen_in(win);
    if give_focus(win) && let Some((from, to)) = chosen && chosen_in(win) != Some((from, to)) {
        unsafe { SendMessageTimeoutW(win.h(), EM_SETSEL, WPARAM(from), LPARAM(to as isize), SMTO_ABORTIFHUNG, 2000, None) };
    }
}
/// Leaves a box that was filled as a person would, with the focus and the caret at its end. A box can select all it holds when it is
/// given the focus, and what is typed next would then take its place.
pub fn go_on_in_edit(win: Win) {
    give_focus(win);
    end_of_edit(win);
}

/// Puts text at the caret of a classic edit box, line breaks included, as a paste would without the clipboard
pub fn into_edit(pass: &Pass, text: &str) -> Outcome<()> {
    let win = pass.into();
    let words = crate::sys::wide(&text.replace("\r\n", "\n").replace('\n', "\r\n"));
    let answered = unsafe { SendMessageTimeoutW(win.h(), EM_REPLACESEL, WPARAM(1), LPARAM(words.as_ptr() as isize), SMTO_ABORTIFHUNG, 3000, None) };
    if answered.0 == 0 { Err(fail("APP_NOT_RESPONDING", "The box did not take the text in time.")) } else { Ok(()) }
}

/// Presses a key once. Apps ask Windows, not the message, whether Control or Shift is down, so for a moment this thread shares
/// the app's keyboard state and sets it there. The person's own keyboard is not touched.
pub fn key(pass: &Pass, key: VIRTUAL_KEY, held: Held) -> Outcome<()> {
    let win = pass.into();
    let scan = unsafe { MapVirtualKeyW(u32::from(key.0), MAPVK_VK_TO_VSC_EX) };
    let extended = scan & 0xff00 != 0 || matches!(key, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT | VK_INSERT | VK_DELETE | VK_APPS);
    let base = 1 | ((scan & 0xff) << 16) | if extended { 1 << 24 } else { 0 };
    let alt = if held.alt { 1 << 29 } else { 0 };
    let system = held.alt && !held.control;
    let (down, up) = if system { (WM_SYSKEYDOWN, WM_SYSKEYUP) } else { (WM_KEYDOWN, WM_KEYUP) };
    stage::ready_for_keys(win.top())?;
    let state = if held.any() { Some(Shared::with(win, held)?) } else { None };
    let done = if state.is_some() { settle_held } else { settle };
    post(pass, win, down, key.0 as usize, (base | alt) as i32 as isize)?;
    done(win);
    post_up(pass, win, up, key.0 as usize, (base | alt | 0xC000_0000) as i32 as isize)?;
    done(win);
    drop(state);
    Ok(())
}

/// The keyboard state of the app's thread, shared with this one and changed for a moment
struct Shared {
    theirs: u32,
    before: [u8; 256],
    _turn: Option<std::sync::MutexGuard<'static, ()>>,
}
impl Shared {
    fn with(win: Win, held: Held) -> Outcome<Shared> {
        let theirs = win.thread();
        // A thread that does not answer would hold this one with it
        if !win.pumping(1000) {
            return Err(fail("APP_NOT_RESPONDING", "Its window does not answer."));
        }
        let turn = front::join_turn_within(TURN_MS);
        if !unsafe { AttachThreadInput(GetCurrentThreadId(), theirs, true) }.as_bool() {
            return Err(fail("NO_WAY", "Windows does not let the held keys through to this app."));
        }
        let mut before = [0u8; 256];
        let _ = unsafe { GetKeyboardState(&mut before) };
        let mut now = before;
        for (is, keys) in [(held.control, [VK_CONTROL, VK_LCONTROL]), (held.shift, [VK_SHIFT, VK_LSHIFT]), (held.alt, [VK_MENU, VK_LMENU])] {
            for key in keys {
                now[key.0 as usize] = if is { 0x80 } else { 0 };
            }
        }
        let _ = unsafe { SetKeyboardState(&now) };
        Ok(Shared { theirs, before, _turn: turn })
    }
}
impl Drop for Shared {
    fn drop(&mut self) {
        unsafe {
            let _ = SetKeyboardState(&self.before);
            let _ = AttachThreadInput(GetCurrentThreadId(), self.theirs, false);
        }
    }
}

/// The key a word names, with those held: Enter, Control+Shift+P, F5, a letter, a sign
pub fn parse(spec: &str) -> Outcome<(VIRTUAL_KEY, Held)> {
    let wrong = || fail("INVALID_ARGUMENT", format!("\"{spec}\" is not a key. Write it as Enter, Control+S or Alt+F4."));
    let mut held = Held::default();
    let mut parts: Vec<&str> = spec.split('+').map(str::trim).collect();
    // The plus sign itself, alone or as Control++
    if let [before @ .., "", ""] = parts.as_slice() {
        parts = before.iter().copied().chain(["+"]).collect();
    }
    let last = parts.pop().filter(|k| !k.is_empty()).ok_or_else(wrong)?;
    for part in parts {
        match part.to_lowercase().as_str() {
            "control" | "ctrl" => held.control = true,
            "shift" => held.shift = true,
            "alt" => held.alt = true,
            _ => return Err(wrong()),
        }
    }
    let low = last.to_lowercase();
    let key = match low.as_str() {
        "enter" | "return" => VK_RETURN,
        "escape" | "esc" => VK_ESCAPE,
        "tab" => VK_TAB,
        "space" => VK_SPACE,
        "backspace" => VK_BACK,
        "delete" | "del" => VK_DELETE,
        "insert" => VK_INSERT,
        "home" => VK_HOME,
        "end" => VK_END,
        "pageup" | "page up" => VK_PRIOR,
        "pagedown" | "page down" => VK_NEXT,
        "up" | "arrowup" => VK_UP,
        "down" | "arrowdown" => VK_DOWN,
        "left" | "arrowleft" => VK_LEFT,
        "right" | "arrowright" => VK_RIGHT,
        "menu" | "contextmenu" | "apps" => VK_APPS,
        "printscreen" => VK_SNAPSHOT,
        "pause" => VK_PAUSE,
        "capslock" => VK_CAPITAL,
        _ => {
            if let Some(number) = low.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=24).contains(n)) {
                VIRTUAL_KEY(VK_F1.0 + number - 1)
            } else {
                let mut letters = last.chars();
                let (Some(letter), None) = (letters.next(), letters.next()) else { return Err(wrong()) };
                let mut units = [0u16; 2];
                let units = letter.encode_utf16(&mut units);
                let found = unsafe { VkKeyScanW(units[0]) };
                if units.len() > 1 || found == -1 {
                    return Err(wrong());
                }
                // A sign can need Shift itself. A capital letter in a shortcut is only how people write it.
                if found & 0x100 != 0 && !letter.is_alphabetic() {
                    held.shift = true;
                }
                VIRTUAL_KEY(found as u16 & 0xff)
            }
        }
    };
    Ok((key, held))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(spec: &str) -> Option<(u16, bool, bool, bool)> {
        parse(spec).ok().map(|(key, h)| (key.0, h.control, h.shift, h.alt))
    }

    #[test]
    fn keys_are_read_as_people_write_them() {
        assert_eq!(read("Enter"), Some((VK_RETURN.0, false, false, false)));
        assert_eq!(read("Ctrl+Shift+P"), Some((0x50, true, true, false)));
        assert_eq!(read("control + s"), Some((0x53, true, false, false)));
        assert_eq!(read("Control+S"), read("control+s"));
        assert_eq!(read("Alt+F4"), Some((VK_F4.0, false, false, true)));
        assert_eq!(read("F24"), Some((VK_F24.0, false, false, false)));
        for wrong in ["", "Foo+S", "F25", "Control+", "Hello"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
        assert_eq!(read("Control++").map(|k| k.1), Some(true));
        assert!(read("+").is_some_and(|k| !k.1));
    }
    #[test]
    fn a_point_left_of_the_main_display_stays_negative() {
        assert_eq!(point(-5, 10) as u32, 0x000A_FFFB);
    }
}
