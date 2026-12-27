//! Which part answers each tool, and the tools that need no helper.
use super::{Answer, Server, ToolError, Window};
use crate::{common::*, win};
use serde_json::{Value, json};

impl Server {
    pub async fn tool(&self, session: &str, tool: &str, args: &Value) -> Answer {
        match tool {
            "list_windows" => Ok(self.list_windows(session)),
            "status" => Ok(self.status()),
            "open_app" => self.open_app(session, args).await,
            "manage_window" => self.manage_window(session, args).await,
            "screenshot" => self.screenshot(session, args).await,
            "file_dialog" => self.file_dialog(session, args).await,
            "clipboard" => self.clipboard(args).await,
            "read_window" => self.read_window(args).await,
            "find" => self.find(args).await,
            "click" => self.click(session, args).await,
            "fill" => self.fill(session, args).await,
            "press_key" => self.press_key(session, args).await,
            "scroll" => self.scroll(session, args).await,
            "wait_for" => self.wait_for(args).await,
            "run_steps" => self.run_steps(session, args).await,
            _ => Err(ToolError::new("UNSUPPORTED", format!("{tool} has no part that answers it. It was given {} arguments.", args.as_object().map_or(0, serde_json::Map::len)))),
        }
    }

    /// Everything about one window that Windows knows without asking its program
    pub fn describe(&self, window: &Window, session: &str, displays: &[win::Display]) -> Value {
        let win = window.win;
        let place = win.seen_rect();
        let middle = [place[0] + place[2] / 2, place[1] + place[3] / 2];
        let inside = |d: &win::Display| middle[0] >= d.rect[0] && middle[1] >= d.rect[1] && middle[0] < d.rect[0] + d.rect[2] && middle[1] < d.rect[1] + d.rect[3];
        let mut state = Vec::new();
        for (is, word) in [(win::Win::foreground() == win, "front"), (win.minimized(), "minimized"), (win.maximized(), "maximized"), (win.on_top(), "on_top"), (!win.enabled(), "blocked"), (win.hung(), "not_responding")] {
            if is {
                state.push(word);
            }
        }
        let mut v = json!({ "window": window.name(), "app": win.program(), "title": win.text(), "place": if win.minimized() { Value::Null } else { json!(place) }, "state": state });
        if !win.minimized() && displays.len() > 1 {
            v["display"] = json!(displays.iter().position(inside).map(|at| at + 1));
        }
        let owner = win.owner();
        if !owner.is_none() && owner.visible() && !owner.text().is_empty() {
            v["over"] = json!(self.windows.of(owner).name());
        }
        if let Some(by) = &window.opened_by {
            v["openedBy"] = if by == session { json!({ "you": true }) } else { json!({ "you": false, "harness": self.agent(by).map(|(harness, _)| harness), "there": self.agent(by).is_some_and(|(_, there)| there) }) };
        }
        v
    }

    fn list_windows(&self, session: &str) -> Value {
        let displays = win::displays();
        let windows: Vec<Value> = self.windows.open().iter().map(|w| self.describe(w, session, &displays)).collect();
        self.save();
        let displays: Vec<Value> = displays.iter().enumerate().map(|(at, d)| json!({ "display": at + 1, "place": d.rect, "scale": d.scale, "main": d.main })).collect();
        json!({ "computer": var("COMPUTERNAME"), "windows": windows, "displays": displays, "locked": crate::sys::screen_locked() })
    }

    fn status(&self) -> Value {
        json!({
            "version": *VERSION,
            "program": *ME,
            "installed": *IS_INSTALLED,
            "server": { "pid": std::process::id(), "startedAt": iso(self.started_at), "agents": self.adapters.get() },
            "helpers": self.helpers.state(),
            "supported": crate::helper_client::Helpers::supported(),
            "locked": crate::sys::screen_locked(),
            "update": crate::update::status(),
        })
    }
}
