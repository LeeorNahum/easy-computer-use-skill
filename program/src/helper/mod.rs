//! A helper: a process of its own that does what can hang or go wrong in somebody else's program, so the server can end it. There
//! is one for each app agents work in, and one that owns the front window and the real mouse and keyboard. Each speaks one JSON
//! object per line on its input and output, and works on many requests at once.
//!
//! Windows only.
#[cfg(windows)]
mod act;
#[cfg(windows)]
pub mod dates;
mod desktop;
#[cfg(windows)]
mod front;
mod gate;
#[cfg(windows)]
mod stage;
#[cfg(windows)]
mod change;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod dialog;
#[cfg(windows)]
mod manage;
#[cfg(windows)]
mod open;
#[cfg(windows)]
mod picture;
#[cfg(windows)]
mod menu;
#[cfg(windows)]
mod post;
#[cfg(windows)]
mod read;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod uia;
#[cfg(windows)]
mod way;

/// The number of a key an agent names, and of those held with it, as the front helper takes them
pub fn key_codes(spec: &str) -> Result<(u16, Vec<u16>), String> {
    #[cfg(windows)]
    return post::parse(spec).map(|(key, held)| (key.0, held.codes())).map_err(|error| error.message);
    #[cfg(not(windows))]
    Err(format!("{spec} cannot be pressed on this system"))
}

#[cfg(windows)]
pub fn run(args: &[String]) -> i32 {
    desktop::run(args)
}
#[cfg(not(windows))]
pub fn run(_: &[String]) -> i32 {
    eprintln!("the desktop helper runs only on Windows");
    3
}

/// The apps with administrator rights that a helper which is gone left a window of out of sight. Windows does not let a program without
/// those rights put it back.
#[cfg(windows)]
pub fn left_above() -> Vec<(u32, u64)> {
    use crate::{common::*, sys};
    let records = std::fs::read_dir(&*STATE).into_iter().flatten().flatten().filter(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        name.starts_with("window-") && name.ends_with(".json")
    });
    let left = records.filter_map(|entry| {
        let from = read_json(&entry.path())?;
        let (pid, began) = (from["pid"].as_u64()? as u32, from["began"].as_u64()?);
        let there = began != 0 && sys::began(pid) == began;
        (there && sys::is_above(pid) && !sys::is_ours(from["helper"].as_u64()? as u32)).then_some((pid, began))
    });
    let mut left: Vec<(u32, u64)> = left.collect();
    left.extend(front::left_above().map(|pid| (pid, sys::began(pid))));
    left.sort_unstable();
    left.dedup();
    left
}
#[cfg(not(windows))]
pub fn left_above() -> Vec<(u32, u64)> {
    Vec::new()
}

/// Puts back what a helper that is gone left changed on the desktop. On a thread of its own, since a window's program can take
/// its time.
pub fn put_back() {
    #[cfg(windows)]
    std::thread::spawn(|| {
        // One whose program does not answer now may do so later, and a helper can still be ending
        for round in 0..70 {
            let front_again = front::put_back_left();
            if !stage::put_back_left() && !front_again {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(if round < 10 { 100 } else { 1000 }));
        }
    });
}
