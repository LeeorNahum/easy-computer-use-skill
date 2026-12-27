//! The open windows and the id each has for agents. An id stays with one window of one process for as long as that window is there,
//! also across a restart of the server. Windows gives the handle of a closed window to a new one, which gets an id of its own.
use super::ToolError;
use crate::{common::STATE, ipc::*, sys};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
};
use tokio::{
    sync::{Mutex, MutexGuard},
    time::timeout,
};
#[cfg(windows)]
pub use crate::win::Win;

/// A window an agent can name
#[derive(Clone)]
pub struct Window {
    pub id: u64,
    pub win: Win,
    /// The process that made it, and when that began
    pub pid: u32,
    began: u64,
    /// Its title when it was last looked at
    title: Rc<RefCell<String>>,
    /// The session of the agent that opened it
    pub opened_by: Option<String>,
    /// Actions in it take turns
    turn: Rc<Mutex<()>>,
}
impl Window {
    /// Its name for agents
    pub fn name(&self) -> String {
        format!("w{}", self.id)
    }
    pub fn app_pid(&self) -> u32 {
        self.win.app_pid()
    }
    /// Whether the handle still names this very window
    pub fn exists(&self) -> bool {
        self.win.exists() && self.win.pid() == self.pid && sys::began(self.pid) == self.began
    }
    /// The turn to act in this window. A dialog is a window of its own, so it has its own turn.
    pub async fn turn(&self) -> Result<MutexGuard<'_, ()>, ToolError> {
        let wait = ms(ms_left().saturating_sub(3000));
        timeout(wait, self.turn.lock()).await.map_err(|_| ToolError::new("WINDOW_BUSY", format!("Another agent worked in {} the whole time, so this step was not started.", self.name())))
    }
}

#[derive(Default)]
pub struct Windows {
    next: Cell<u64>,
    known: RefCell<BTreeMap<u64, Window>>,
    /// Those that were known and are gone, the latest last
    closed: RefCell<Vec<(u64, String)>>,
}

impl Windows {
    /// `after` is a number that every new id has to be above, for when what was kept cannot be read
    pub fn read(from: &Value, after: u64) -> Windows {
        let known = from["windows"].as_object().into_iter().flatten().filter_map(|(id, w)| {
            let window = Window { id: id.parse().ok()?, win: Win(w["handle"].as_i64()? as isize), pid: w["pid"].as_u64()? as u32, began: w["began"].as_u64()?, title: Rc::default(), opened_by: w["openedBy"].as_str().map(String::from), turn: Rc::default() };
            window.exists().then_some((window.id, window))
        });
        Windows { next: Cell::new(from["next"].as_u64().unwrap_or(after)), known: RefCell::new(known.collect()), closed: RefCell::default() }
    }
    pub fn write(&self) -> Value {
        let known: serde_json::Map<String, Value> = self.known.borrow().values().map(|w| (w.id.to_string(), json!({ "handle": w.win.0, "pid": w.pid, "began": w.began, "openedBy": w.opened_by }))).collect();
        json!({ "next": self.next.get(), "windows": known })
    }

    /// The window with this handle, which gets an id when it has none yet
    pub fn of(&self, win: Win) -> Window {
        if let Some(window) = self.known.borrow().values().find(|w| w.win == win && w.exists()) {
            *window.title.borrow_mut() = win.text();
            return window.clone();
        }
        let id = self.next.get() + 1;
        self.next.set(id);
        let pid = win.pid();
        let window = Window { id, win, pid, began: sys::began(pid), title: Rc::new(RefCell::new(win.text())), opened_by: None, turn: Rc::default() };
        self.known.borrow_mut().insert(id, window.clone());
        window
    }

    /// The window an agent names, as w12
    pub fn named(&self, name: &str) -> Result<Window, ToolError> {
        let Some(id) = name.trim().trim_start_matches(['w', 'W']).parse::<u64>().ok() else {
            return Err(ToolError::new("INVALID_ARGUMENT", format!("\"{name}\" is not a window id. Take one from list_windows, such as w12.")));
        };
        if let Some(window) = self.known.borrow().get(&id).filter(|w| w.exists()) {
            if window.win.is_easy_browser_use() && !in_a_step(window.win) {
                return Err(ToolError::new("WINDOW_GONE", format!("w{id} is out of sight now, held by Easy Browser Use.")));
            }
            return Ok(window.clone());
        }
        self.forget_closed();
        match self.closed.borrow().iter().find(|(gone, _)| *gone == id) {
            Some((_, title)) => Err(ToolError::new("WINDOW_GONE", format!("w{id} \"{title}\" has closed."))),
            None => Err(ToolError::new("WINDOW_NOT_FOUND", format!("There is no window w{id}."))),
        }
    }

    pub fn opened(&self, window: &Window, session: &str) {
        if let Some(known) = self.known.borrow_mut().get_mut(&window.id) {
            known.opened_by = Some(session.into());
        }
    }

    /// Lets go of windows that are gone. Returns whether there were any.
    pub fn knows(&self, id: u64) -> bool {
        self.known.borrow().contains_key(&id)
    }
    pub fn forget_closed(&self) -> bool {
        let mut known = self.known.borrow_mut();
        let gone: Vec<u64> = known.values().filter(|w| !w.exists()).map(|w| w.id).collect();
        let mut closed = self.closed.borrow_mut();
        for id in &gone {
            let title = known.remove(id).map(|w| w.title.borrow().clone()).unwrap_or_default();
            closed.push((*id, title));
        }
        let over = closed.len().saturating_sub(500);
        closed.drain(..over);
        !gone.is_empty()
    }

    /// Every window a person could see or bring up, the front one first
    pub fn open(&self) -> Vec<Window> {
        self.forget_closed();
        Win::all().into_iter().filter(|w| is_open(*w)).map(|w| self.of(w)).collect()
    }
}

/// A prompt in which Windows itself asks for a password, a PIN or permission
pub enum Prompt {
    /// One that can be worked like any window, and whether this program has the rights to
    Window(Win, bool),
    /// One on a screen of Windows' own, which no program can see or work
    Apart,
}
pub fn security_prompt() -> Option<Prompt> {
    let asks = |win: &Win| win.visible() && !win.cloaked() && !win.text().is_empty() && ["credentialuibroker", "consent"].contains(&crate::win::program_name(win.pid()).to_lowercase().as_str());
    if let Some(win) = Win::all().into_iter().find(asks) {
        return Some(Prompt::Window(win, !sys::is_above(win.pid())));
    }
    (sys::screen_locked() && sys::runs("consent.exe")).then_some(Prompt::Apart)
}

/// Whether an action here has the window out of sight for this moment
fn in_a_step(win: Win) -> bool {
    STATE.join(format!("window-{}.json", win.0)).exists()
}
/// Whether a top-level window is one a person would call open. Tool tips, helpers a program keeps out of sight and the windows Easy
/// Browser Use holds for agents are not.
pub fn is_open(win: Win) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{WS_EX_NOACTIVATE, WS_EX_TRANSPARENT};
    if !win.visible() {
        return false;
    }
    let (class, look) = (win.class(), win.ex_style());
    if ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&class.as_str()) {
        return false;
    }
    if (look.contains(WS_EX_NOACTIVATE | WS_EX_TRANSPARENT) || win.alpha() == Some(0)) && !in_a_step(win) {
        return false;
    }
    let [_, _, width, height] = win.rect();
    let has_name = !win.text().is_empty() || class == crate::win::DIALOG_CLASS;
    has_name && (win.minimized() || width > 1 && height > 1) && !win.cloaked() && (in_a_step(win) || !win.is_easy_browser_use())
}
