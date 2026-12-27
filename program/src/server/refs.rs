//! The references agents use for controls, such as e14. They are counted once for the whole server, so a reference names
//! its window by itself, and they outlive the helper that read the control.
use serde_json::Value;
use std::collections::HashMap;

/// References kept over all windows
const KEPT: usize = 20_000;

/// A control as the helper described it: rid, kind, name, aid, cls, row and secret
pub type Record = Value;

struct Entry {
    window: u64,
    record: Record,
    used: u64,
}

#[derive(Default)]
pub struct Refs {
    entries: HashMap<u64, Entry>,
    /// The reference of a control, by its window and runtime id
    by_control: HashMap<(u64, String), u64>,
    last: u64,
    clock: u64,
}

fn rid(record: &Record) -> &str {
    record["rid"].as_str().unwrap_or("")
}

/// Whether two readings of one runtime id are of the same control. The helper decides this for an action once more.
fn same(a: &Record, b: &Record) -> bool {
    // What is empty can be left out of a record
    let word = |record: &Record, key: &str| record[key].as_str().unwrap_or("").to_string();
    let same = |key: &str| word(a, key) == word(b, key);
    let holds_value = matches!(a["kind"].as_str(), Some("combobox" | "list" | "slider" | "spinbutton"));
    // What stands around a control is only known for one that is there more than once, which not every read can tell
    let (was, now) = (word(a, "mark"), word(b, "mark"));
    let marked = was == now || now == "?" || [&was, &now].iter().all(|mark| !mark.starts_with('r')) && (was.is_empty() || now.is_empty());
    same("kind") && (a["secret"] == true) == (b["secret"] == true) && same("row") && marked && (same("name") || (holds_value && same("aid")))
}

impl Refs {
    /// Goes on after a number that an earlier server gave, so that no reference ever names something else
    pub fn after(last: u64) -> Refs {
        Refs { last, ..Refs::default() }
    }
    /// The last number given
    pub fn last(&self) -> u64 {
        self.last
    }
    /// A number that nothing else has or had, for the rest of a read or a wait
    pub fn number(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    /// The reference for a control that was just read: the one it has, or a new one when Windows gave its id to
    /// something else
    pub fn give(&mut self, window: u64, record: &Record) -> String {
        self.clock += 1;
        let key = (window, rid(record).to_string());
        if !key.1.is_empty()
            && let Some(number) = self.by_control.get(&key)
            && let Some(entry) = self.entries.get_mut(number)
            && same(&entry.record, record)
        {
            // One that a whole read found only once is known by itself. What stands around it can change all the time, and an answer that saw
            // only a part of the window cannot tell that it is the only one.
            let (known, single) = (entry.record["mark"].clone(), entry.record["single"].clone());
            let alone = known.as_str().unwrap_or("").is_empty();
            entry.record = record.clone();
            // One that was read only in part stays as well known as it was
            if record["mark"] == "?" || (alone && record["mark"].as_str().is_some_and(|mark| mark.starts_with('c'))) {
                (entry.record["mark"], entry.record["single"]) = (known, single);
            }
            entry.used = self.clock;
            return format!("e{number}");
        }
        self.last += 1;
        self.entries.insert(self.last, Entry { window, record: record.clone(), used: self.clock });
        if !key.1.is_empty() {
            self.by_control.insert(key, self.last);
        }
        let given = format!("e{}", self.last);
        self.trim();
        given
    }

    /// The window and the record behind a reference
    pub fn find(&mut self, reference: &str) -> Option<(u64, Record)> {
        let number: u64 = reference.strip_prefix('e')?.parse().ok()?;
        self.clock += 1;
        let entry = self.entries.get_mut(&number)?;
        entry.used = self.clock;
        Some((entry.window, entry.record.clone()))
    }

    /// Lets go of the references of windows that are gone
    pub fn keep_only(&mut self, there: &dyn Fn(u64) -> bool) {
        self.entries.retain(|_, entry| there(entry.window));
        self.by_control.retain(|(at, _), _| there(*at));
    }

    /// Lets go of the references used longest ago, a quarter at a time
    fn trim(&mut self) {
        if self.entries.len() <= KEPT {
            return;
        }
        let mut used: Vec<u64> = self.entries.values().map(|entry| entry.used).collect();
        used.sort_unstable();
        let oldest = used[KEPT / 4];
        self.entries.retain(|_, entry| entry.used > oldest);
        self.by_control.retain(|_, number| self.entries.contains_key(number));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn control(rid: &str, name: &str, row: &str) -> Record {
        json!({ "rid": rid, "kind": "button", "name": name, "aid": "", "cls": "", "row": row, "secret": false })
    }

    #[test]
    fn a_control_keeps_its_reference() {
        let mut refs = Refs::default();
        let first = refs.give(1, &control("42.1", "Save", ""));
        assert_eq!(first, refs.give(1, &control("42.1", "Save", "")));
        assert_ne!(first, refs.give(2, &control("42.1", "Save", "")), "the same id in another window");
        assert_eq!(refs.find(&first).unwrap().0, 1);
    }
    #[test]
    fn what_is_empty_can_be_left_out() {
        let mut refs = Refs::default();
        let first = refs.give(1, &json!({ "rid": "42.1", "kind": "textbox", "name": "Note" }));
        assert_eq!(first, refs.give(1, &json!({ "rid": "42.1", "kind": "textbox", "name": "Note", "row": "", "secret": false, "aid": "" })));
    }
    #[test]
    fn a_reused_row_gets_a_new_reference_and_the_old_one_keeps_its_record() {
        let mut refs = Refs::default();
        let old = refs.give(1, &control("42.1", "Delete", "Invoice 12"));
        let new = refs.give(1, &control("42.1", "Delete", "Invoice 13"));
        assert_ne!(old, new);
        assert_eq!(refs.find(&old).unwrap().1["row"], "Invoice 12");
    }
    #[test]
    fn what_was_there_once_does_not_hang_on_its_surroundings() {
        let mut refs = Refs::default();
        let seen = |mark: &str| json!({ "rid": "42.1", "kind": "textbox", "name": "Next", "mark": mark, "single": mark.is_empty() });
        let first = refs.give(1, &seen(""));
        assert_eq!(first, refs.give(1, &seen("c1f")), "an answer names it again");
        assert_eq!(refs.find(&first).unwrap().1["mark"].as_str().unwrap_or(""), "");
        assert_eq!(first, refs.give(1, &seen("?")), "one that was read only in part is the same one");
        assert_eq!(refs.find(&first).unwrap().1["mark"].as_str().unwrap_or(""), "");
        let row = refs.give(1, &json!({ "rid": "42.2", "kind": "button", "name": "Delete", "mark": "r1" }));
        assert_ne!(row, refs.give(1, &json!({ "rid": "42.2", "kind": "button", "name": "Delete", "mark": "r2" })), "its row reads differently now");
    }
    #[test]
    fn controls_without_an_id_are_told_apart() {
        let mut refs = Refs::default();
        assert_ne!(refs.give(1, &control("", "Save", "")), refs.give(1, &control("", "Save", "")));
    }
    #[test]
    fn references_end_with_their_window_and_old_ones_are_let_go() {
        let mut refs = Refs::default();
        let gone = refs.give(1, &control("42.1", "Save", ""));
        refs.keep_only(&|window| window != 1);
        assert!(refs.find(&gone).is_none());
        let first = refs.give(2, &control("42.0", "First", ""));
        for i in 1..=KEPT {
            refs.give(2, &control(&format!("42.{i}"), "Row", ""));
        }
        assert!(refs.find(&first).is_none());
        assert!(refs.entries.len() <= KEPT);
        assert!(refs.find(&format!("e{}", refs.last)).is_some());
    }
    #[test]
    fn what_is_no_reference_is_not_found() {
        let mut refs = Refs::default();
        for word in ["", "e", "e0", "14", "ex", "w3"] {
            assert!(refs.find(word).is_none(), "{word}");
        }
    }
}
