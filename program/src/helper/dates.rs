//! Date and time fields of classic apps. Windows gives them no value through UI Automation and no way to set one, but their own text is
//! what they show, and keys set them part by part in the order in which the parts stand.
use super::{
    desktop::{Outcome, Win, fail, pause},
    gate::{self, By, What},
    post,
};
use crate::sys;
use windows::{
    Win32::{
        Foundation::{LPARAM, WPARAM},
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW},
        UI::WindowsAndMessaging::{SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETTEXT},
    },
    core::PCWSTR,
};

/// Whether a control is such a field, by its class
pub fn is_one(class: &str) -> bool {
    class.contains("SysDateTimePick32")
}

/// One part of such a field
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Day,
    Month,
    Year,
    Hour,
    Minute,
    Second,
    /// AM or PM
    Half,
    /// The name of the day, which follows from the rest and takes no keys
    Weekday,
}
/// The parts of a format as Windows writes it, such as M/d/yyyy or h:mm:ss tt
fn parts(format: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let (mut quoted, mut at) = (false, 0);
    let letters: Vec<char> = format.chars().collect();
    while at < letters.len() {
        let letter = letters[at];
        let run = letters[at..].iter().take_while(|one| **one == letter).count();
        quoted ^= letter == '\'' && run % 2 == 1;
        let part = match letter {
            _ if quoted => None,
            'd' if run > 2 => Some(Part::Weekday),
            'd' => Some(Part::Day),
            'M' => Some(Part::Month),
            'y' => Some(Part::Year),
            'h' | 'H' => Some(Part::Hour),
            'm' => Some(Part::Minute),
            's' => Some(Part::Second),
            't' => Some(Part::Half),
            _ => None,
        };
        parts.extend(part);
        at += run;
    }
    parts
}

/// A date, a time or both, as far as they were given
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Moment {
    date: Option<(u32, u32, u32)>,
    time: Option<(u32, u32, u32)>,
}
/// Reads 2026-12-31, 09:30, both together, or a date in the order this PC writes one
fn moment(text: &str, order: &[Part]) -> Option<Moment> {
    let mut found = Moment::default();
    let low = text.trim().to_lowercase().replace(['\u{202f}', '\u{a0}'], " ");
    let half = if low.ends_with("pm") { Some(12) } else if low.ends_with("am") { Some(0) } else { None };
    for word in low.trim_end_matches("am").trim_end_matches("pm").split([' ', 't', ',']).filter(|word| !word.is_empty()) {
        let numbers: Vec<u32> = word.split(|sign: char| !sign.is_ascii_digit()).map(|number| number.parse().ok()).collect::<Option<_>>()?;
        if word.contains(':') {
            let (hour, minute) = (*numbers.first()?, *numbers.get(1)?);
            let hour = half.map_or(hour, |half| hour % 12 + half);
            found.time = Some((hour, minute, numbers.get(2).copied().unwrap_or(0))).filter(|(h, m, s)| *h < 24 && *m < 60 && *s < 60);
            found.time?;
            continue;
        }
        let [first, second, third] = numbers.as_slice() else { return None };
        let (year, month, day) = if *first > 999 {
            (*first, *second, *third)
        } else {
            let order: Vec<Part> = order.iter().copied().filter(|part| matches!(part, Part::Day | Part::Month | Part::Year)).collect();
            let at = |part: Part| order.iter().position(|one| *one == part).and_then(|at| numbers.get(at)).copied();
            (at(Part::Year)?, at(Part::Month)?, at(Part::Day)?)
        };
        let year = if year < 100 { year + 2000 } else { year };
        found.date = Some((year, month, day)).filter(|(_, m, d)| (1..=12).contains(m) && (1..=31).contains(d));
        found.date?;
    }
    (found != Moment::default()).then_some(found)
}

/// One of the formats this user has chosen for dates and times
fn format_here(name: &str) -> Option<String> {
    let (key, name) = (sys::wide(r"Control Panel\International"), sys::wide(name));
    let mut buffer = [0u16; 128];
    let mut size = size_of_val(&buffer) as u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
    Some(String::from_utf16_lossy(&buffer[..(size as usize / 2).saturating_sub(1)]))
}
/// What a field shows, which only the field itself can say
pub fn shown_in(part: Win) -> String {
    let mut buffer = [0u16; 256];
    let mut length = 0usize;
    unsafe { SendMessageTimeoutW(part.h(), WM_GETTEXT, WPARAM(buffer.len()), LPARAM(buffer.as_mut_ptr() as isize), SMTO_ABORTIFHUNG, 1000, Some(&mut length)) };
    String::from_utf16_lossy(&buffer[..length.min(buffer.len())])
}

/// Which of this PC's formats a field shows. None for one of the app's own.
fn format_of(shown: &str) -> Option<Vec<Part>> {
    let letters = shown.chars().filter(|letter| letter.is_alphabetic()).count();
    let name = if shown.contains(':') { "sTimeFormat" } else if letters > 2 { "sLongDate" } else { "sShortDate" };
    let found = parts(&format_here(name)?);
    let numbers = shown.split(|sign: char| !sign.is_ascii_digit()).filter(|number| !number.is_empty()).count();
    let written = found.iter().filter(|part| !matches!(part, Part::Half | Part::Weekday)).count();
    // A long date can write its month as a word
    (numbers == written || (name == "sLongDate" && numbers + 1 == written)).then_some(found)
}

/// Writes a date or a time into such a field with keys of its own
pub fn set(win: Win, part: Win, text: &str) -> Outcome<()> {
    const WAYS: &str = "Give it as 2026-12-31 or 09:30, or send each part with press_key and Right between them. Nothing was done.";
    let shown = shown_in(part);
    let Some(order) = format_of(&shown) else { return Err(fail("INVALID_ARGUMENT", format!("The field shows \"{shown}\", which is no usual form of a date on this PC. {WAYS}"))) };
    let written = parts(&format_here("sShortDate").unwrap_or_default());
    let Some(wanted) = moment(text, &written) else { return Err(fail("INVALID_ARGUMENT", format!("\"{text}\" is no date or time. {WAYS}"))) };
    if order.contains(&Part::Year) && wanted.date.is_none() || order.contains(&Part::Hour) && wanted.time.is_none() {
        return Err(fail("INVALID_ARGUMENT", format!("The field shows \"{shown}\". {WAYS}")));
    }
    let press = |key: &str| {
        let (key, held) = post::parse(key)?;
        gate::through(win, What::Part(part), By::Keys, |pass| post::key(pass, key, held))
    };
    post::give_focus(part);
    pause(40);
    // Left and Right go round in a circle over the parts that take keys, and the field remembers the one it was on. Nothing says which that is,
    // so the part is raised by one and lowered again, and the one that changed is it.
    let stops: Vec<Part> = order.iter().copied().filter(|one| *one != Part::Weekday).collect();
    let words = |shown: String| shown.split(|sign: char| !sign.is_alphanumeric()).filter(|word| !word.is_empty()).map(String::from).collect::<Vec<_>>();
    let mut at = None;
    // It can be at the end of what the app allows, and the first key after the focus came is sometimes lost
    for (there, back) in [("Up", "Down"), ("Down", "Up"), ("Up", "Down"), ("Down", "Up")] {
        let before = words(shown_in(part));
        press(there)?;
        let after = words(shown_in(part));
        if before == after {
            pause(60);
            continue;
        }
        press(back)?;
        let changed: Vec<Part> = before.iter().zip(&after).zip(&order).filter(|((was, now), one)| was != now && **one != Part::Weekday).map(|(_, one)| *one).collect();
        // A month or year with fewer days takes the day along
        let raised = changed.iter().find(|one| **one != Part::Day).or(changed.first());
        at = raised.and_then(|raised| stops.iter().position(|one| one == raised));
        break;
    }
    let Some(mut at) = at else { return Err(fail("NO_WAY", format!("The field shows \"{shown}\" and does not take keys."))) };
    // The year and the month come before the day, which may not be there in the month that stands there now
    let ((year, month, day), (hour, minute, second)) = (wanted.date.unwrap_or_default(), wanted.time.unwrap_or_default());
    for (wanted, keys) in [
        (Part::Year, year.to_string()),
        (Part::Month, month.to_string()),
        (Part::Day, day.to_string()),
        (Part::Hour, if order.contains(&Part::Half) { (hour + 11) % 12 + 1 } else { hour }.to_string()),
        (Part::Minute, minute.to_string()),
        (Part::Second, second.to_string()),
        (Part::Half, if hour < 12 { "A" } else { "P" }.into()),
    ] {
        let Some(to) = stops.iter().position(|one| *one == wanted) else { continue };
        for _ in 0..(to + stops.len() - at) % stops.len() {
            press("Right")?;
        }
        at = to;
        // As characters, since a field can lose a digit that comes as a key right after another
        gate::through(win, What::Part(part), By::Keys, |pass| post::text(pass, &keys))?;
    }
    // What was typed into the last part counts once another one is entered
    press("Right")
}
/// Whether it shows what was asked. None when that cannot be told from its text.
pub fn holds(part: Win, text: &str) -> Option<bool> {
    let written = parts(&format_here("sShortDate")?);
    let wanted = moment(text, &written)?;
    let shown = shown_in(part);
    if let Some(now) = moment(&shown, &written) {
        return Some((now.date.is_none() || now.date == wanted.date) && (now.time.is_none() || now.time == wanted.time));
    }
    let (year, _, day) = wanted.date?;
    let numbers: Vec<&str> = shown.split(|sign: char| !sign.is_ascii_digit()).collect();
    Some(numbers.contains(&year.to_string().as_str()) && numbers.contains(&day.to_string().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_is_read_part_by_part() {
        assert_eq!(parts("M/d/yyyy"), [Part::Month, Part::Day, Part::Year]);
        assert_eq!(parts("dddd, d. MMMM yyyy"), [Part::Weekday, Part::Day, Part::Month, Part::Year]);
        assert_eq!(parts("h:mm:ss tt"), [Part::Hour, Part::Minute, Part::Second, Part::Half]);
        assert_eq!(parts("d 'de' MMMM"), [Part::Day, Part::Month]);
    }
    #[test]
    fn a_date_is_read_as_people_write_it() {
        let american = parts("M/d/yyyy");
        let date = |text: &str, order: &[Part]| moment(text, order).and_then(|m| m.date);
        assert_eq!(date("2026-12-31", &american), Some((2026, 12, 31)));
        assert_eq!(date("12/31/2026", &american), Some((2026, 12, 31)));
        assert_eq!(date("31.12.26", &parts("dd.MM.yyyy")), Some((2026, 12, 31)));
        assert_eq!(date("31/12/2026", &american), None, "there is no month 31");
        assert_eq!(moment("9:30 PM", &american).and_then(|m| m.time), Some((21, 30, 0)));
        assert_eq!(moment("12:05 AM", &american).and_then(|m| m.time), Some((0, 5, 0)));
        assert_eq!(moment("2026-12-31T09:30", &american), Some(Moment { date: Some((2026, 12, 31)), time: Some((9, 30, 0)) }));
        for wrong in ["", "tomorrow", "25:00", "12/31"] {
            assert_eq!(moment(wrong, &american), None, "{wrong}");
        }
    }
}
