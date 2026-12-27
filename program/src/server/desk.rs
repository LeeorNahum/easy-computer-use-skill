//! The tools for windows as a whole: opening an app, managing and picturing a window, answering a file dialog, and the clipboard.
use super::{Answer, Server, ToolError, Window};
use crate::{helper_client::For, ipc::*, win::{self, Win}};
use serde_json::{Value, json};

impl Server {
    /// Another window of an app, such as a dialog that opened, as agents know it
    fn new_window(&self, session: &str, opened: &Value) -> Value {
        let windows = opened.as_array().into_iter().flatten().filter_map(|w| {
            let window = self.windows.of(Win(w["hwnd"].as_i64()? as isize));
            self.windows.opened(&window, session);
            Some(json!({ "window": window.name(), "title": w["title"] }))
        });
        windows.collect()
    }
    fn about(&self, window: &Window) -> Value {
        json!({ "window": window.name(), "app": window.win.program(), "title": window.win.text() })
    }

    pub async fn open_app(&self, session: &str, args: &Value) -> Answer {
        let answer = self.helpers.of(For::Shell).request("open.start", args.clone(), 45_000).await;
        let mut told = match answer {
            Ok(answer) => {
                let window = self.windows.of(Win(answer["hwnd"].as_i64().unwrap_or(0) as isize));
                let mut told = self.about(&window);
                if answer["already"] == true {
                    told["already"] = json!(true);
                } else {
                    self.windows.opened(&window, session);
                }
                if answer["sure"] == false {
                    told["unsure"] = json!(true);
                }
                told
            }
            // It started, and may show its window yet
            Err(error) if error.code == "NO_WINDOW" => json!({ "app": args["name"], "unsure": true, "noWindow": true }),
            Err(error) => return Err(error),
        };
        told["state"] = json!(if told["unsure"] == true { "unsure" } else { "done" });
        self.save();
        Ok(told)
    }

    pub async fn manage_window(&self, session: &str, args: &Value) -> Answer {
        let window = self.windows.named(args["window"].as_str().unwrap_or(""))?;
        let action = args["action"].as_str().unwrap_or("");
        let _turn = window.turn().await?;
        let mut told = self.about(&window);
        told["action"] = json!(action);
        let mut params = json!({ "hwnd": window.win.0, "place": args["place"], "size": args["size"] });
        if action == "move" {
            if let Some(number) = args["display"].as_u64() {
                let displays = win::displays();
                let display = displays.get(number.wrapping_sub(1) as usize).ok_or_else(|| ToolError::new("INVALID_ARGUMENT", format!("There is no display {number}. list_windows names {}.", displays.len())))?;
                // A place counts from the display's own corner then, and without one the window goes to the middle
                let [_, _, w, h] = window.win.seen_rect();
                let size = |n: usize, now: i32| args["size"][n].as_i64().map_or(now, |v| v as i32);
                let [x, y, dw, dh] = display.work;
                let (w, h) = (size(0, w).min(dw), size(1, h).min(dh));
                params["place"] = match (args["place"][0].as_i64(), args["place"][1].as_i64()) {
                    (Some(left), Some(top)) => json!([i64::from(display.rect[0]) + left, i64::from(display.rect[1]) + top]),
                    _ => json!([x + (dw - w) / 2, y + (dh - h) / 2]),
                };
                params["size"] = json!([w, h]);
            } else if args["place"].is_null() && args["size"].is_null() {
                return Err(ToolError::new("INVALID_ARGUMENT", "move needs place, size or display."));
            }
        }
        if action == "front" {
            let answer = self.front_helper_for(&window, true).await.request("front.show", params, 15_000).await?;
            told["front"] = answer["front"].clone();
        } else {
            let answer = self.helper_of(&window).request(&format!("manage.{action}"), params, 8000).await?;
            for key in ["closed"] {
                if !answer[key].is_null() {
                    told[key] = answer[key].clone();
                }
            }
            if answer["opened"].is_array() {
                told["opened"] = self.new_window(session, &answer["opened"]);
            }
        }
        if window.exists() && told["closed"] != true {
            let now = self.describe(&window, session, &win::displays());
            told["place"] = now["place"].clone();
            told["state"] = now["state"].clone();
        }
        self.save();
        Ok(told)
    }

    pub async fn screenshot(&self, session: &str, args: &Value) -> Answer {
        if let Some(number) = args["display"].as_u64() {
            let displays = win::displays();
            let display = displays.get(number.wrapping_sub(1) as usize).ok_or_else(|| ToolError::new("INVALID_ARGUMENT", format!("There is no display {number}. list_windows names {}.", displays.len())))?;
            if crate::sys::screen_locked() {
                return Err(ToolError::new("SCREEN_LOCKED", ""));
            }
            let mut told = self.helpers.of(For::Shell).request("picture.screen", json!({ "place": display.rect, "path": args["path"] }), 15_000).await?;
            told["display"] = json!(number);
            return Ok(told);
        }
        let (window, control) = self.window_and_control(args)?;
        let params = json!({ "hwnd": window.win.0, "target": control, "path": args["path"] });
        let mut answer = self.helper_of(&window).request("picture.window", params, 15_000).await?;
        if let Some(whole) = answer.as_object_mut().and_then(|a| a.remove("write")) {
            write_picture(args["path"].as_str().unwrap_or(""), whole.as_str().unwrap_or("")).await?;
        }
        let side = |n: usize| answer["place"][n].as_i64().unwrap_or(0) as i32;
        self.reading.pictured(session, &window, [side(0), side(1), side(2), side(3)], answer["scale"].as_f64().unwrap_or(1.0));
        let mut told = self.about(&window);
        for key in ["image", "width", "height", "path", "bytes", "blank"] {
            if !answer[key].is_null() {
                told[key] = answer[key].clone();
            }
        }
        self.save();
        Ok(told)
    }

    pub async fn file_dialog(&self, session: &str, args: &Value) -> Answer {
        let window = self.windows.named(args["window"].as_str().unwrap_or(""))?;
        let _turn = window.turn().await?;
        let before = Win::all();
        let params = json!({ "hwnd": window.win.0, "paths": args["paths"], "replace": args["replace"], "cancel": args["cancel"] });
        let limit = ms_left().min(30_000);
        match self.helper_of(&window).request("dialog.answer", params, limit).await {
            Ok(answer) => {
                let dialog = Win(answer["hwnd"].as_i64().unwrap_or(0) as isize);
                let mut told = json!({ "window": self.windows.of(dialog).name(), "title": window.win.text(), "closed": answer["closed"], "files": answer["files"], "kind": answer["kind"], "cancelled": answer["cancelled"] });
                told.as_object_mut().unwrap().retain(|_, v| !v.is_null());
                // What the app shows in answer, such as an error about the file. It gets to that a moment after the dialog has closed.
                let pid = window.app_pid();
                let shown = || -> Vec<Value> { Win::all().into_iter().filter(|w| !before.contains(w) && w.app_pid() == pid && super::is_open_window(*w)).map(|w| json!({ "hwnd": w.0, "title": w.text() })).collect() };
                let (mut new, end) = (shown(), std::time::Instant::now() + ms(1000));
                while new.is_empty() && answer["closed"] == true && std::time::Instant::now() < end {
                    tokio::time::sleep(ms(30)).await;
                    new = shown();
                }
                if !new.is_empty() {
                    told["opened"] = self.new_window(session, &json!(new));
                }
                self.save();
                Ok(told)
            }
            Err(mut error) => {
                if let Some(over) = error.data["box"]["hwnd"].as_i64() {
                    let name = self.windows.of(Win(over as isize)).name();
                    error.data["box"]["window"] = json!(name);
                }
                if let Some(dialog) = error.data["dialog"].as_i64() {
                    let name = self.windows.of(Win(dialog as isize)).name();
                    error.set("window", json!(name));
                }
                Err(error)
            }
        }
    }

    pub async fn clipboard(&self, args: &Value) -> Answer {
        let action = args["action"].as_str().unwrap_or("");
        let mut told = self.helpers.of(For::Shell).request(&format!("clipboard.{action}"), args.clone(), 15_000).await?;
        told["action"] = json!(action);
        Ok(told)
    }
}

/// Writes a picture that a helper with administrator rights took
async fn write_picture(path: &str, whole: &str) -> Result<(), ToolError> {
    use base64::Engine;
    let bad = |why: String| ToolError::new("BAD_PATH", format!("'{path}' could not be written ({why})."));
    let file = std::path::PathBuf::from(path);
    if !file.is_absolute() {
        return Err(bad("give a full path".into()));
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(whole).map_err(|_| ToolError::new("INTERNAL", "The picture came back broken."))?;
    let written = tokio::task::spawn_blocking(move || {
        if let Some(folder) = file.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        std::fs::write(file, bytes)
    });
    match tokio::time::timeout(ms(10_000), written).await {
        Ok(Ok(Ok(()))) => Ok(()),
        Ok(Ok(Err(error))) => Err(bad(error.to_string())),
        _ => Err(bad("it took too long".into())),
    }
}
