//! UI Automation: the client every read and action uses, and one control of a window with the properties fetched along
//! with it. Calls here can block on the app they ask, so they run on a thread the helper can give up.
use super::desktop::{Failure, Outcome, Win, fail};
use regex_lite::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;
use windows::{
    Win32::{
        Foundation::RECT,
        System::{Com::*, Ole::*, Variant::{VARIANT, VT_BSTR}},
        UI::Accessibility::*,
    },
    core::{BSTR, Interface},
};

/// How long a call may take to reach an app that stopped answering
const CONNECT_MS: u32 = 2_000;
/// The same where the app is known not to take part
const PAST_MS: u32 = 200;
/// How long an app may take over one call
const ANSWER_MS: u32 = 10_000;

/// What an error of Windows means for a control
pub fn refused(error: &windows::core::Error) -> Failure {
    match error.code().0 as u32 {
        // UIA_E_TIMEOUT, and the app's side of the call busy or refusing it
        0x8013_1505 | 0x8001_0001 | 0x8001_010A => fail("APP_NOT_RESPONDING", "The app did not answer in time."),
        // The app's side of the call gone
        UIA_E_ELEMENTNOTAVAILABLE | 0x8001_0108 | 0x8007_06BA => fail("ELEMENT_STALE", "The control is no longer there."),
        UIA_E_ELEMENTNOTENABLED => fail("ELEMENT_DISABLED", "The control is disabled."),
        code => fail("INTERNAL", format!("Windows refused a step ({code:#010x}): {}", error.message())),
    }
}

// ---------- the client ----------

/// The client, and what it fetches with every element: all the properties a read needs, in the one call that finds it
pub struct Client {
    automation: IUIAutomation,
    walker: IUIAutomationTreeWalker,
    wanted: IUIAutomationCacheRequest,
    /// The same for everything under an element as well
    wanted_whole: IUIAutomationCacheRequest,
    any: IUIAutomationCondition,
}
// Everything here lives in the shared apartment, from which any of its threads may use it
unsafe impl Send for Client {}
unsafe impl Sync for Client {}

const FETCHED: &[UIA_PROPERTY_ID] = &[
    UIA_ControlTypePropertyId,
    UIA_NamePropertyId,
    UIA_AutomationIdPropertyId,
    UIA_ClassNamePropertyId,
    UIA_FrameworkIdPropertyId,
    UIA_HelpTextPropertyId,
    UIA_IsEnabledPropertyId,
    UIA_IsOffscreenPropertyId,
    UIA_IsPasswordPropertyId,
    UIA_HasKeyboardFocusPropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_IsKeyboardFocusablePropertyId,
    UIA_BoundingRectanglePropertyId,
    UIA_NativeWindowHandlePropertyId,
    UIA_HeadingLevelPropertyId,
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_IsValuePatternAvailablePropertyId,
    UIA_IsRangeValuePatternAvailablePropertyId,
    UIA_IsScrollPatternAvailablePropertyId,
    UIA_IsScrollItemPatternAvailablePropertyId,
    UIA_IsTextPatternAvailablePropertyId,
    UIA_IsItemContainerPatternAvailablePropertyId,
    UIA_ScrollVerticallyScrollablePropertyId,
    UIA_ToggleToggleStatePropertyId,
    UIA_SelectionItemIsSelectedPropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_ValueValuePropertyId,
    UIA_ValueIsReadOnlyPropertyId,
    UIA_RangeValueValuePropertyId,
];

/// Whether the app of a window shows one of Windows' own message boxes over a WPF window. When that came in the middle of a question, none of the
/// app's windows answers through UI Automation. A dialog for files is another matter, and made of parts that only the app can tell of.
pub fn is_held_by_message(win: Win) -> bool {
    let pid = win.pid();
    let message = |w: &Win| w.pid() == pid && w.class() == "#32770" && w.visible() && w.owner().class().starts_with("HwndWrapper[");
    Win::all().into_iter().filter(message).any(|w| !w.children().iter().any(|part| part.class().starts_with("DirectUI") || part.class().starts_with("DUI")))
}

impl Client {
    fn new() -> Outcome<Client> {
        // Only the newer object has time limits, and the switch that keeps a pattern call from taking the focus
        let bounded: IUIAutomation2 = unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }?;
        unsafe {
            bounded.SetConnectionTimeout(CONNECT_MS)?;
            bounded.SetTransactionTimeout(ANSWER_MS)?;
            bounded.SetAutoSetFocus(false)?;
        }
        let automation: IUIAutomation = bounded.cast()?;
        let wanted = unsafe { automation.CreateCacheRequest() }?;
        unsafe { wanted.SetTreeScope(TreeScope_Element) }?;
        for property in FETCHED {
            unsafe { wanted.AddProperty(*property) }?;
        }
        let wanted_whole = unsafe { wanted.Clone() }?;
        unsafe { wanted_whole.SetTreeScope(TreeScope_Subtree) }?;
        let walker = unsafe { automation.ControlViewWalker() }?;
        let any = unsafe { automation.ControlViewCondition() }?;
        // The first call sets the library up, and fails on every thread but one when several make it at once
        let _ = unsafe { automation.GetRootElement() };
        Ok(Client { automation, walker, wanted, wanted_whole, any })
    }
    pub fn get() -> Outcome<&'static Client> {
        static CLIENT: LazyLock<Outcome<Client>> = LazyLock::new(Client::new);
        CLIENT.as_ref().map_err(Clone::clone)
    }

    pub fn window(&self, win: Win) -> Outcome<Element> {
        // Such an app can only be read past, which each part of a window waits to find out
        let _ = self.automation.cast::<IUIAutomation2>().and_then(|bounded| unsafe { bounded.SetConnectionTimeout(if is_held_by_message(win) { PAST_MS } else { CONNECT_MS }) });
        Ok(Element(unsafe { self.automation.ElementFromHandleBuildCache(win.h(), &self.wanted) }?))
    }
    pub fn focused(&self) -> Outcome<Element> {
        Ok(Element(unsafe { self.automation.GetFocusedElementBuildCache(&self.wanted) }?))
    }
    pub fn at(&self, x: i32, y: i32) -> Outcome<Element> {
        Ok(Element(unsafe { self.automation.ElementFromPointBuildCache(windows::Win32::Foundation::POINT { x, y }, &self.wanted) }?))
    }
    pub fn first_child(&self, e: &Element) -> Outcome<Option<Element>> {
        some(unsafe { self.walker.GetFirstChildElementBuildCache(&e.0, &self.wanted) })
    }
    pub fn last_child(&self, e: &Element) -> Outcome<Option<Element>> {
        some(unsafe { self.walker.GetLastChildElementBuildCache(&e.0, &self.wanted) })
    }
    pub fn next(&self, e: &Element) -> Outcome<Option<Element>> {
        some(unsafe { self.walker.GetNextSiblingElementBuildCache(&e.0, &self.wanted) })
    }
    pub fn parent(&self, e: &Element) -> Outcome<Option<Element>> {
        some(unsafe { self.walker.GetParentElementBuildCache(&e.0, &self.wanted) })
    }
    /// All children in one call. Quicker than one by one, but an app whose list of children never ends would hang in it.
    pub fn children(&self, e: &Element) -> Outcome<Vec<Element>> {
        all(unsafe { e.0.FindAllBuildCache(TreeScope_Children, &self.any, &self.wanted) })
    }
    /// Every menu item under an element, found by the app itself
    pub fn menu_items(&self, e: &Element) -> Outcome<Vec<Element>> {
        let wanted = unsafe { self.automation.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_MenuItemControlTypeId.0)) }?;
        all(unsafe { e.0.FindAllBuildCache(TreeScope_Descendants, &wanted, &self.wanted) })
    }
    /// The same element with everything under it, in one call. The app cannot be stopped in the middle of it.
    pub fn whole(&self, e: &Element) -> Outcome<Element> {
        Ok(Element(unsafe { e.0.BuildUpdatedCache(&self.wanted_whole) }?))
    }
    /// The children that came with an element of whole
    pub fn children_with(&self, e: &Element) -> Outcome<Vec<Element>> {
        all(unsafe { e.0.GetCachedChildren() })
    }
    /// The same element with its properties fetched again
    pub fn fresh(&self, e: &Element) -> Outcome<Element> {
        let now = Element(unsafe { e.0.BuildUpdatedCache(&self.wanted) }?);
        // An app can go on answering for a control it took out, as one that is disabled and says nothing else about itself
        if !now.enabled() && now.framework().is_empty() && !e.framework().is_empty() {
            return Err(fail("ELEMENT_STALE", "The control is no longer there."));
        }
        Ok(now)
    }
}

fn all(found: windows::core::Result<IUIAutomationElementArray>) -> Outcome<Vec<Element>> {
    let found = match found {
        Ok(found) => found,
        Err(error) if error.code().is_ok() => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let count = unsafe { found.Length() }?;
    Ok((0..count).filter_map(|i| unsafe { found.GetElement(i) }.ok().map(Element)).collect())
}

/// Windows answers "no such element" with success and nothing, which the bindings turn into an error without a code
fn some(found: windows::core::Result<IUIAutomationElement>) -> Outcome<Option<Element>> {
    match found {
        Ok(e) => Ok(Some(Element(e))),
        Err(error) if error.code().is_ok() => Ok(None),
        Err(error) => Err(error.into()),
    }
}

// ---------- one control ----------

/// An element of a window's control tree, with the properties it had when it was fetched
#[derive(Clone)]
pub struct Element(pub IUIAutomationElement);
unsafe impl Send for Element {}
unsafe impl Sync for Element {}

/// The text a value holds, and none for a value of another type
fn text_in(value: &VARIANT) -> BSTR {
    unsafe {
        let inner = &value.Anonymous.Anonymous;
        if inner.vt == VT_BSTR { (*inner.Anonymous.bstrVal).clone() } else { BSTR::new() }
    }
}

fn clean(text: &BSTR) -> String {
    // Marks that set the direction of text, and the picture characters icon fonts use, say nothing to a reader
    text.to_string().chars().filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{e000}'..='\u{f8ff}' | '\0')).collect::<String>().trim().to_string()
}

impl Element {
    fn cached(&self, property: UIA_PROPERTY_ID) -> Option<VARIANT> {
        unsafe { self.0.GetCachedPropertyValue(property) }.ok()
    }
    fn yes(&self, property: UIA_PROPERTY_ID) -> bool {
        self.cached(property).and_then(|v| bool::try_from(&v).ok()).unwrap_or(false)
    }
    fn number(&self, property: UIA_PROPERTY_ID) -> Option<i32> {
        self.cached(property).and_then(|v| i32::try_from(&v).ok())
    }
    fn words(&self, property: UIA_PROPERTY_ID) -> String {
        self.cached(property).map(|v| clean(&text_in(&v))).unwrap_or_default()
    }
    /// Has the app open the menu a right-click on it would
    pub fn show_menu(&self) -> windows::core::Result<()> {
        use windows::core::Interface;
        unsafe { self.0.cast::<IUIAutomationElement3>()?.ShowContextMenu() }
    }

    /// The id Windows gives the element for as long as it lives, such as 42.198042.4.17. Empty for the few without one.
    pub fn rid(&self) -> String {
        let Ok(array) = (unsafe { self.0.GetRuntimeId() }) else { return String::new() };
        if array.is_null() {
            return String::new();
        }
        let mut parts = Vec::new();
        unsafe {
            if let (Ok(low), Ok(high)) = (SafeArrayGetLBound(array, 1), SafeArrayGetUBound(array, 1)) {
                for at in low..=high {
                    let mut part = 0i32;
                    if SafeArrayGetElement(array, &at, (&raw mut part).cast()).is_ok() {
                        parts.push(part.to_string());
                    }
                }
            }
            let _ = SafeArrayDestroy(array);
        }
        parts.join(".")
    }

    fn is_date(&self) -> bool {
        super::dates::is_one(&self.class())
    }
    /// What the element is, in the words Easy Browser Use has for the same things
    pub fn kind(&self) -> &'static str {
        let kind = unsafe { self.0.CachedControlType() }.unwrap_or(UIA_CustomControlTypeId);
        #[allow(non_upper_case_globals)]
        match kind {
            UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId => "button",
            UIA_CalendarControlTypeId => "calendar",
            UIA_CheckBoxControlTypeId => "checkbox",
            UIA_ComboBoxControlTypeId => "combobox",
            UIA_EditControlTypeId => "textbox",
            UIA_HyperlinkControlTypeId => "link",
            UIA_ImageControlTypeId => "image",
            UIA_ListItemControlTypeId => "option",
            UIA_ListControlTypeId => "list",
            UIA_MenuControlTypeId => "menu",
            UIA_MenuBarControlTypeId => "menubar",
            UIA_MenuItemControlTypeId => "menuitem",
            UIA_ProgressBarControlTypeId => "progress",
            UIA_RadioButtonControlTypeId => "radio",
            UIA_ScrollBarControlTypeId => "scrollbar",
            UIA_SliderControlTypeId => "slider",
            UIA_SpinnerControlTypeId => "spinbutton",
            UIA_StatusBarControlTypeId => "statusbar",
            UIA_TabControlTypeId => "tablist",
            UIA_TabItemControlTypeId => "tab",
            UIA_TextControlTypeId => "text",
            UIA_ToolBarControlTypeId => "toolbar",
            UIA_ToolTipControlTypeId => "tooltip",
            UIA_TreeControlTypeId => "tree",
            UIA_TreeItemControlTypeId => "treeitem",
            UIA_GroupControlTypeId => "group",
            UIA_ThumbControlTypeId => "thumb",
            UIA_DataGridControlTypeId | UIA_TableControlTypeId => "table",
            UIA_DataItemControlTypeId => "row",
            UIA_DocumentControlTypeId => "document",
            UIA_WindowControlTypeId => "window",
            // A classic date field is one where something is written, though Windows does not say so
            UIA_PaneControlTypeId if self.is_date() => "textbox",
            UIA_PaneControlTypeId => "pane",
            UIA_HeaderControlTypeId => "header",
            UIA_HeaderItemControlTypeId => "columnheader",
            UIA_TitleBarControlTypeId => "titlebar",
            UIA_SeparatorControlTypeId => "separator",
            _ => "custom",
        }
    }
    pub fn name(&self) -> String {
        self.words(UIA_NamePropertyId)
    }
    pub fn aid(&self) -> String {
        self.words(UIA_AutomationIdPropertyId)
    }
    pub fn class(&self) -> String {
        self.words(UIA_ClassNamePropertyId)
    }
    pub fn framework(&self) -> String {
        self.words(UIA_FrameworkIdPropertyId)
    }
    pub fn help(&self) -> String {
        self.words(UIA_HelpTextPropertyId)
    }
    pub fn enabled(&self) -> bool {
        self.yes(UIA_IsEnabledPropertyId)
    }
    pub fn offscreen(&self) -> bool {
        self.yes(UIA_IsOffscreenPropertyId)
    }
    pub fn focused(&self) -> bool {
        self.yes(UIA_HasKeyboardFocusPropertyId)
    }
    /// 1 to 9 for a heading
    pub fn heading(&self) -> Option<i32> {
        self.number(UIA_HeadingLevelPropertyId).map(|n| n - HeadingLevel_None.0).filter(|n| (1..=9).contains(n))
    }
    /// Its own window, for the controls of classic programs
    pub fn hwnd(&self) -> Option<Win> {
        unsafe { self.0.CachedNativeWindowHandle() }.ok().map(Win::from).filter(|w| !w.is_none())
    }
    /// Its left, top, right and bottom edges on screen, and None for an element with no place
    pub fn rect(&self) -> Option<[i32; 4]> {
        let RECT { left, top, right, bottom } = unsafe { self.0.CachedBoundingRectangle() }.ok()?;
        (right > left && bottom > top).then_some([left, top, right, bottom])
    }

    /// What it offers to do
    pub fn can(&self) -> Vec<&'static str> {
        let mut can = Vec::new();
        for (property, word) in [
            (UIA_IsInvokePatternAvailablePropertyId, "press"),
            (UIA_IsTogglePatternAvailablePropertyId, "toggle"),
            (UIA_IsSelectionItemPatternAvailablePropertyId, "select"),
            (UIA_IsExpandCollapsePatternAvailablePropertyId, "expand"),
            (UIA_IsScrollPatternAvailablePropertyId, "scroll"),
            (UIA_IsScrollItemPatternAvailablePropertyId, "into_view"),
            (UIA_IsTextPatternAvailablePropertyId, "text"),
        ] {
            if self.yes(property) {
                can.push(word);
            }
        }
        if self.yes(UIA_IsExpandCollapsePatternAvailablePropertyId) && self.number(UIA_ExpandCollapseExpandCollapseStatePropertyId) == Some(ExpandCollapseState_LeafNode.0) {
            can.retain(|word| *word != "expand");
        }
        if self.yes(UIA_IsValuePatternAvailablePropertyId) && !self.yes(UIA_ValueIsReadOnlyPropertyId) {
            can.push("set");
        } else if self.yes(UIA_IsRangeValuePatternAvailablePropertyId) && matches!(self.kind(), "slider" | "spinbutton") {
            can.push("set_number");
        } else if self.kind() == "textbox" && self.is_date() {
            can.push("set");
        }
        can
    }

    /// Whether its value is a password or a code, which stays out of results and logs
    pub fn secret(&self) -> bool {
        self.yes(UIA_IsPasswordPropertyId) || (self.may_be_secret() && (names_a_secret(&self.name()) || names_a_secret(&self.aid())))
    }
    /// Whether it is a field that can hold a code: also one for numbers
    pub fn may_be_secret(&self) -> bool {
        matches!(self.kind(), "textbox" | "spinbutton")
    }
    /// What it holds. None for a control that holds nothing, and for a secret one whatever it holds.
    pub fn value(&self) -> Option<String> {
        if self.secret() {
            return None;
        }
        if self.yes(UIA_IsValuePatternAvailablePropertyId) {
            return Some(self.words(UIA_ValueValuePropertyId).replace("\r\n", "\n").replace('\r', "\n"));
        }
        if self.kind() == "textbox" && self.is_date() {
            return self.hwnd().map(super::dates::shown_in);
        }
        if self.yes(UIA_IsRangeValuePatternAvailablePropertyId) {
            let number = self.cached(UIA_RangeValueValuePropertyId).and_then(|v| f64::try_from(&v).ok())?;
            return Some(((number * 100.0).round() / 100.0).to_string());
        }
        None
    }
    /// What it holds, to the character
    pub fn raw_value(&self) -> Option<String> {
        if self.secret() || !self.yes(UIA_IsValuePatternAvailablePropertyId) {
            return self.value().filter(|_| self.kind() == "textbox" && self.is_date());
        }
        let mut text = self.cached(UIA_ValueValuePropertyId).map(|v| text_in(&v).to_string())?;
        // Windows gives 4096 characters of a classic edit box and does not say that there are more
        if text.len() >= 4000 && let Some(whole) = self.hwnd().filter(|own| super::post::is_edit(*own)).and_then(super::post::text_of) {
            text = whole;
        }
        Some(text.replace("\r\n", "\n").replace('\r', "\n"))
    }
    /// A field where a person types
    pub fn is_field(&self) -> bool {
        matches!(self.kind(), "textbox" | "document") || (self.kind() == "combobox" && self.can().contains(&"set"))
    }
    /// Whether a box shows its text and cannot be changed. A page's editor can say so of itself although it takes typing.
    pub fn only_shows(&self) -> bool {
        matches!(self.kind(), "textbox" | "document") && ["WPF", "WinForm", "Win32", "XAML"].contains(&self.framework().as_str()) && self.yes(UIA_IsValuePatternAvailablePropertyId) && self.yes(UIA_ValueIsReadOnlyPropertyId)
    }
    /// Whether a page's field takes more than one line
    pub fn takes_lines(&self) -> bool {
        unsafe { self.0.CurrentAriaProperties() }.is_ok_and(|said| said.to_string().contains("multiline=true"))
    }
    /// Its state in words, leaving out what is ordinary
    pub fn state(&self) -> Vec<&'static str> {
        let mut state = Vec::new();
        if self.yes(UIA_IsTogglePatternAvailablePropertyId) {
            let on = self.number(UIA_ToggleToggleStatePropertyId);
            // A button that stays down is pressed, anything else with two states is a tick
            let button = self.kind() == "button";
            match on {
                Some(1) => state.push(if button { "pressed" } else { "checked" }),
                Some(2) => state.push("mixed"),
                _ if !button => state.push("unchecked"),
                _ => {}
            }
        }
        if self.yes(UIA_IsSelectionItemPatternAvailablePropertyId) && self.yes(UIA_SelectionItemIsSelectedPropertyId) {
            state.push("selected");
        }
        if self.yes(UIA_IsExpandCollapsePatternAvailablePropertyId) {
            match self.number(UIA_ExpandCollapseExpandCollapseStatePropertyId) {
                Some(0) => state.push("collapsed"),
                Some(1 | 2) => state.push("expanded"),
                _ => {}
            }
        }
        if self.secret() {
            // Whether it holds something is not known either, since many apps give no value for such a field
            state.push("secret");
        }
        if !self.enabled() {
            state.push("disabled");
        }
        if self.focused() {
            state.push("focused");
        }
        if self.offscreen() {
            state.push("out of view");
        }
        state
    }

    pub fn pattern<T: Interface>(&self, id: UIA_PATTERN_ID) -> Option<T> {
        unsafe { self.0.GetCurrentPatternAs::<T>(id) }.ok()
    }
    /// Whether it is a list that holds only the rows near its place, and makes others as it is scrolled
    pub fn makes_rows(&self) -> bool {
        self.yes(UIA_IsItemContainerPatternAvailablePropertyId) && self.yes(UIA_IsScrollPatternAvailablePropertyId) && self.yes(UIA_ScrollVerticallyScrollablePropertyId)
    }
    /// The row of such a list with exactly this name, made if it was not there yet
    pub fn row_named(&self, name: &str) -> Option<Element> {
        let list = self.pattern::<IUIAutomationItemContainerPattern>(UIA_ItemContainerPatternId)?;
        let row = unsafe { list.FindItemByProperty(None::<&IUIAutomationElement>, UIA_NamePropertyId, &VARIANT::from(BSTR::from(name))) }.ok()?;
        let row = Element(row);
        if let Some(waiting) = row.pattern::<IUIAutomationVirtualizedItemPattern>(UIA_VirtualizedItemPatternId) {
            unsafe { waiting.Realize() }.ok()?;
        }
        Client::get().ok()?.fresh(&row).ok()
    }
    /// Whether it can be scrolled that way now
    pub fn scrolls(&self, across: bool) -> bool {
        self.pattern::<IUIAutomationScrollPattern>(UIA_ScrollPatternId).is_some_and(|p| unsafe { if across { p.CurrentHorizontallyScrollable() } else { p.CurrentVerticallyScrollable() } }.is_ok_and(|b| b.as_bool()))
    }
    /// The part of a document or a terminal that shows, or all of it. A long one is cut at its beginning, since a terminal's
    /// latest lines are its last.
    pub fn words_in(&self, whole: bool, most: usize) -> Option<String> {
        let pattern = self.pattern::<IUIAutomationTextPattern>(UIA_TextPatternId)?;
        let text = if whole {
            self.text(i32::MAX)?
        } else {
            let shown = unsafe { pattern.GetVisibleRanges() }.ok()?;
            let count = unsafe { shown.Length() }.ok()?;
            (0..count).filter_map(|at| unsafe { shown.GetElement(at).and_then(|range| range.GetText(-1)) }.ok()).map(|t| t.to_string()).collect::<Vec<_>>().join("\n")
        };
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
        let text = lines.join("\n").trim_end().to_string();
        let length = text.chars().count();
        Some(if length > most { text.chars().skip(length - most).collect() } else { text })
    }
    /// Whether it can have the focus at all. A person's click on one that cannot leaves the focus where it was.
    pub fn takes_focus(&self) -> bool {
        self.yes(UIA_IsKeyboardFocusablePropertyId)
    }
    /// Gives a WPF control the focus within its own window, which is enough for an app that saves a field when the focus leaves it. Whether
    /// it has it then
    pub fn ask_focus(&self) -> bool {
        if self.focused() {
            return true;
        }
        // WPF moves the focus inside its window only while its window has the keyboard within its own thread. Giving it that leaves the
        // window where it is.
        let client = Client::get();
        let (mut above, mut top) = (Some(self.clone()), None);
        while let (Some(part), Ok(client)) = (&above, &client) {
            if let Some(own) = part.hwnd() {
                top = Some(own.top());
                break;
            }
            above = client.parent(part).ok().flatten();
        }
        // The app can refuse at first, while its window is only getting the keyboard
        for nth in 0..8 {
            // Leaving the field that had the focus can have the app show a message, and until that is answered it answers nothing
            if top.is_some_and(|top| !top.enabled()) {
                return false;
            }
            // Every try needs it anew. WPF brings its window to the front when it is asked, and once the front goes back to whoever had it, the
            // window has no keyboard any more.
            let given = top.is_some_and(super::post::give_focus);
            super::stage::trace(&format!("the window got the keyboard within its thread: {given}"));
            let has = || client.as_ref().is_ok_and(|client| client.fresh(self).is_ok_and(|e| e.focused()));
            // This way says yes also when nothing has moved, as in a minimized window, so only what the control says counts
            let _ = self.ask();
            if top.is_some_and(|top| !top.enabled()) {
                return false;
            }
            let mut there = has();
            if !there {
                // Asked with its window, WPF says yes only when the focus has moved. The window can lose the keyboard again right after, and
                // then nothing in it has it.
                there = self.unless_held(top, |e| unsafe { e.0.SetFocus() }).is_ok() || has();
            }
            super::stage::trace(&format!("the {} \"{}\" was asked to take the focus, try {nth}: {there}", self.kind(), self.name()));
            if there {
                return true;
            }
            super::desktop::pause(50);
        }
        false
    }
    /// The window that a message of the app would block. A page shows its own inside of itself, and goes on answering.
    fn blockable(&self) -> Option<Win> {
        if self.framework() == "Chrome" { None } else { self.host().map(Win::top) }
    }
    /// Asks the app about this element, and lets go when the app shows a message meanwhile, by which its window is blocked
    fn unless_held(&self, top: Option<Win>, ask: impl FnOnce(&Element) -> windows::core::Result<()> + Send + 'static) -> windows::core::Result<()> {
        let (e, free) = (self.clone(), top.filter(|top| top.enabled()));
        let asked = super::desktop::unless_held(super::desktop::time_left(), move || ask(&e).map_err(|error| error.code()), || free.is_some_and(|top| top.exists() && !top.enabled()));
        asked.unwrap_or(Err(windows::Win32::Foundation::E_ABORT)).map_err(Into::into)
    }
    /// Asks for the focus. UI Automation's own way first brings the window forward, so that whoever sits there loses the front for a moment.
    /// The older way, by which screen readers ask, reaches the control alone. WPF and Chromium take it.
    fn ask(&self) -> windows::core::Result<()> {
        const TAKE_FOCUS: i32 = 1;
        let itself = ["WPF", "Chrome"].contains(&self.framework().as_str()) && self.pattern::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId).is_some();
        let asked = self.unless_held(self.blockable(), move |e| match e.pattern::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId).filter(|_| itself) {
            Some(old) => unsafe { old.Select(TAKE_FOCUS) },
            None => unsafe { e.0.SetFocus() },
        });
        super::stage::trace(&format!("asked for the focus, {}: {asked:?}", if itself { "itself" } else { "with its window" }));
        asked
    }
    /// Asks it to take the focus, also when it says that it has it
    pub fn ask_anew(&self) {
        let _ = self.ask();
    }
    /// The nearest window of Windows' own that it lies in, which can be the control itself
    pub fn host(&self) -> Option<Win> {
        let client = Client::get().ok()?;
        let mut above = Some(self.clone());
        while let Some(part) = above {
            if let Some(own) = part.hwnd() {
                return Some(own);
            }
            above = client.parent(&part).ok().flatten();
        }
        None
    }
    /// Gives it the focus within its window and says whether it has it
    pub fn take_focus(&self) -> bool {
        if self.focused() {
            return true;
        }
        let top = self.blockable();
        let _ = self.ask();
        // Leaving the field before showed a message, and the app answers nothing until that is closed
        if top.is_some_and(|top| !top.enabled()) {
            return false;
        }
        let Ok(client) = Client::get() else { return false };
        for _ in 0..12 {
            if client.fresh(self).is_ok_and(|e| e.focused()) {
                return true;
            }
            super::desktop::pause(30);
        }
        false
    }
    /// Where the caret stands: the characters before what is chosen, those up to its end, and the text itself. None in a field that does not
    /// tell, or holds more than can be counted in a moment.
    pub fn caret(&self) -> Option<(usize, usize, String)> {
        const MOST: i32 = 20_000;
        if let Some(edit) = self.hwnd().filter(|own| super::post::is_edit(*own)) {
            let (from, to) = super::post::chosen_in(edit)?;
            return Some((from, to, super::post::text_of(edit)?));
        }
        // Chromium counts a character in an empty field that is none
        if self.raw_value().is_some_and(|held| held.is_empty()) {
            return Some((0, 0, String::new()));
        }
        let pattern = self.pattern::<IUIAutomationTextPattern>(UIA_TextPatternId)?;
        unsafe {
            let (whole, chosen) = (pattern.DocumentRange().ok()?, pattern.GetSelection().ok()?.GetElement(0).ok()?);
            let upto = |end: TextPatternRangeEndpoint| {
                let part = whole.Clone().ok()?;
                part.MoveEndpointByRange(TextPatternRangeEndpoint_End, &chosen, end).ok()?;
                Some(part.GetText(MOST).ok()?.to_string().chars().count())
            };
            let text = whole.GetText(MOST).ok()?.to_string();
            (text.chars().count() < MOST as usize).then_some((upto(TextPatternRangeEndpoint_Start)?, upto(TextPatternRangeEndpoint_End)?, text))
        }
    }
    /// Puts the caret after the last character, where a person would go on typing. Not every field can.
    pub fn caret_to_end(&self) {
        let Some(pattern) = self.pattern::<IUIAutomationTextPattern>(UIA_TextPatternId) else { return };
        unsafe {
            if let Ok(range) = pattern.DocumentRange()
                && range.MoveEndpointByRange(TextPatternRangeEndpoint_Start, &range, TextPatternRangeEndpoint_End).is_ok()
            {
                let _ = range.Select();
            }
        }
    }
    /// Whether its text stands nowhere but in itself, as in a terminal or a document. The words of a web page are elements of their own.
    pub fn holds_text(&self) -> bool {
        self.yes(UIA_IsTextPatternAvailablePropertyId) && self.framework() != "Chrome" && !self.secret() && (matches!(self.kind(), "document" | "custom" | "pane" | "group") || (self.kind() == "text" && self.class().contains("Term"))) && self.value().is_none_or(|v| v.is_empty())
    }
    /// The text of a document or a terminal, up to a number of characters
    pub fn text(&self, most: i32) -> Option<String> {
        let pattern = self.pattern::<IUIAutomationTextPattern>(UIA_TextPatternId)?;
        let whole = unsafe { pattern.DocumentRange() }.ok()?;
        unsafe { whole.GetText(if most == i32::MAX { -1 } else { most }) }.ok().map(|t| t.to_string())
    }
}

// ---------- knowing it again ----------

/// Whether a label speaks of a password or a code
pub fn names_a_secret(label: &str) -> bool {
    static NAMES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)pass.?(word|wd|code|phrase)|\bpass\b|pwd|\bpin\b|pin.?code|\botp\b|\b[mt]fa\b|\b(cvc|csc|cvv)\b|(security|verification|confirmation|authenticat(or|ion)|login|sign.?in|one.?time|access|recovery|backup|2fa|sms).?code|\bone.?time\b").unwrap()
    });
    NAMES.is_match(label)
}

/// What a control is known by after its element is gone. The rid is its runtime id, or for the few without one that of what it
/// lies in, with its place there, as 42.1182/7.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Record {
    pub rid: String,
    pub kind: String,
    pub name: String,
    pub aid: String,
    pub cls: String,
    pub row: String,
    pub secret: bool,
    /// Everything that could be read in the row it is or sits in, as one number behind an "r". For a control outside of any row that is
    /// there more than once, the same of what stands around it, behind a "c". Empty for one that is there once.
    pub mark: String,
}

impl Record {
    pub fn of(e: &Element, rid: &str, row: &str) -> Record {
        Record { rid: rid.into(), kind: e.kind().into(), name: short(&e.name()), aid: e.aid(), cls: e.class(), row: row.into(), secret: e.secret(), mark: String::new() }
    }
    pub fn json(&self) -> Value {
        json!({ "rid": self.rid, "kind": self.kind, "name": self.name, "aid": self.aid, "cls": self.cls, "row": self.row, "secret": self.secret, "mark": self.mark })
    }
    pub fn from(v: &Value) -> Record {
        let word = |key: &str| v[key].as_str().unwrap_or("").to_string();
        Record { rid: word("rid"), kind: word("kind"), name: word("name"), aid: word("aid"), cls: word("cls"), row: word("row"), secret: v["secret"] == true, mark: word("mark") }
    }
    /// The very same element is still what it was. Its name may change only where the name can hold the value. An app can use an element
    /// again for another row, so anything that reads differently there counts as another one. That costs a read at most, and the wrong row
    /// can cost somebody's data.
    pub fn still(&self, now: &Record) -> bool {
        let named = self.name == now.name || (self.aid == now.aid && matches!(self.kind.as_str(), "combobox" | "list" | "slider" | "spinbutton"));
        self.kind == now.kind && self.same_secrecy(now) && named && self.mark == now.mark
    }
    /// Another element that can stand in for it: everything but the runtime id is the same, what stands around it included
    pub fn twin(&self, now: &Record) -> bool {
        let known = !(self.name.is_empty() && self.aid.is_empty() && self.row.is_empty());
        known && self.kind == now.kind && self.name == now.name && self.aid == now.aid && self.cls == now.cls && self.same_secrecy(now) && self.row == now.row && self.mark == now.mark
    }
    /// A label beside the field can have made it secret, which the field alone does not show
    fn same_secrecy(&self, now: &Record) -> bool {
        self.secret || !now.secret
    }
}

/// A name as records keep it, long enough to tell two apart
fn short(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

/// Many words as one number, the same in every helper
pub fn mark(kind: char, words: impl Iterator<Item = String>) -> String {
    let mut sum: u64 = 0xcbf2_9ce4_8422_2325;
    for word in words {
        for byte in word.bytes().chain([0]) {
            sum = (sum ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{kind}{sum:x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(kind: &str, name: &str, aid: &str, row: &str) -> Record {
        let mark = if row.is_empty() { String::new() } else { mark('r', std::iter::once(row.to_string())) };
        Record { rid: "42.1".into(), kind: kind.into(), name: name.into(), aid: aid.into(), row: row.into(), mark, ..Default::default() }
    }

    #[test]
    fn a_reused_row_is_another_control() {
        let was = record("button", "Delete", "", "Invoice 12");
        assert!(was.still(&was.clone()));
        assert!(!was.still(&record("button", "Delete", "", "Invoice 13")));
        assert!(!was.still(&record("button", "Open", "", "Invoice 12")));
        assert!(!was.still(&record("link", "Delete", "", "Invoice 12")));
    }
    #[test]
    fn a_row_that_reads_differently_is_another_one() {
        for (a, b) in [("Room 5", "Room 6"), ("7:00 AM", "8:00 AM"), ("Cable 5 m", "Cable 10 m"), ("Trip 2 days", "Trip 3 days"), ("2 min ago: backup failed", "5 min ago: backup failed")] {
            assert!(!record("button", "Delete", "", a).still(&record("button", "Delete", "", b)), "{a} is not {b}");
        }
    }
    #[test]
    fn a_field_stays_secret_and_never_becomes_it() {
        let (open, secret) = (record("textbox", "", "", ""), Record { secret: true, ..record("textbox", "", "", "") });
        assert!(secret.still(&open), "its label made it secret");
        assert!(!open.still(&secret));
        assert!(names_a_secret("Verification code") && names_a_secret("Security code:") && !names_a_secret("Postal address"));
    }
    #[test]
    fn a_name_that_holds_the_value_may_change() {
        assert!(record("combobox", "Arial", "font", "").still(&record("combobox", "Calibri", "font", "")));
        assert!(!record("combobox", "Arial", "font", "").still(&record("combobox", "Calibri", "size", "")));
    }
    #[test]
    fn a_nameless_control_has_no_stand_in() {
        let bare = record("button", "", "", "");
        assert!(!bare.twin(&bare.clone()));
        assert!(record("button", "Save", "", "").twin(&record("button", "Save", "", "")));
    }
}
