//! Puts the keyboard where a drop was meant to go, in apps that are web pages inside: T3 Code,
//! Orca, VS Code, Cursor. A drop beside the message box goes into the message box, and nothing
//! that acts on a press is pressed.
use crate::paste::log_diag;
use std::{thread::sleep, time::Duration};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
    UI::{Accessibility::*, WindowsAndMessaging::{GetAncestor, GA_ROOT, GetWindowRect}},
};
use windows::core::Interface;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    /// Text can be typed here.
    Box,
    /// A press here would do something.
    Button,
    Ground,
}

fn kind(id: UIA_CONTROLTYPE_ID) -> Option<Spot> {
    match id {
        x if x == UIA_EditControlTypeId => Some(Spot::Box),
        x if [UIA_ButtonControlTypeId, UIA_HyperlinkControlTypeId, UIA_MenuItemControlTypeId, UIA_TabItemControlTypeId, UIA_ListItemControlTypeId, UIA_TreeItemControlTypeId,
            UIA_DataItemControlTypeId, UIA_CheckBoxControlTypeId, UIA_RadioButtonControlTypeId, UIA_SplitButtonControlTypeId, UIA_ComboBoxControlTypeId, UIA_SliderControlTypeId].contains(&x) => Some(Spot::Button),
        _ => None,
    }
}

/// What is under the pointer: the thing itself, or what it is part of.
unsafe fn spot(ui: &IUIAutomation, p: POINT) -> Spot {
    let Ok(walk) = ui.ControlViewWalker() else { return Spot::Ground };
    for wait in 0..5 {
        let Ok(mut e) = ui.ElementFromPoint(p) else { return Spot::Ground };
        let first = e.CurrentControlType().unwrap_or_default();
        // A page only describes itself once something asks, which takes it a moment.
        if wait < 4 && (first == UIA_PaneControlTypeId || first == UIA_WindowControlTypeId) { sleep(Duration::from_millis(90)); continue }
        for _ in 0..6 {
            if let Some(s) = e.CurrentControlType().ok().and_then(kind) { return s }
            match walk.GetParentElement(&e) { Ok(up) => e = up, Err(_) => break }
        }
        return Spot::Ground;
    }
    Spot::Ground
}

unsafe fn typing(ui: &IUIAutomation) -> bool { ui.GetFocusedElement().and_then(|e| e.CurrentControlType()).is_ok_and(|t| t == UIA_EditControlTypeId) }

/// The message box: the lowest wide text field in the window.
fn best(boxes: &[RECT], window: RECT) -> Option<usize> {
    boxes.iter().enumerate()
        .filter(|(_, r)| r.right - r.left >= 160 && r.bottom - r.top >= 12 && r.left >= window.left && r.right <= window.right && r.top >= window.top && r.bottom <= window.bottom)
        .max_by_key(|(_, r)| (r.bottom, r.right - r.left)).map(|(n, _)| n)
}
unsafe fn focus_box(ui: &IUIAutomation, target: HWND) -> windows::core::Result<bool> {
    let edit = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::core::VARIANT::from(UIA_EditControlTypeId.0))?;
    let open = ui.CreatePropertyCondition(UIA_IsKeyboardFocusablePropertyId, &windows::core::VARIANT::from(true))?;
    let all = ui.ElementFromHandle(target)?.FindAll(TreeScope_Descendants, &ui.CreateAndCondition(&edit, &open)?)?;
    let found: Vec<(IUIAutomationElement, RECT)> = (0..all.Length()?).filter_map(|n| { let e = all.GetElement(n).ok()?; let r = e.CurrentBoundingRectangle().ok()?; Some((e, r)) }).collect();
    let mut window = RECT::default();
    GetWindowRect(target, &mut window)?;
    let rects: Vec<RECT> = found.iter().map(|x| x.1).collect();
    let Some(n) = best(&rects, window) else { return Ok(false) };
    found[n].0.SetFocus()?;
    Ok(true)
}

/// Call on a thread of its own, with `target` already in front. `click` presses a point of the window.
pub(crate) fn at(target: HWND, drop: Option<(i32, i32)>, click: impl Fn(i32, i32, i32) -> bool) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let ui: windows::core::Result<IUIAutomation> = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER);
        let Ok(ui) = ui else { return };
        if let Ok(ui) = ui.cast::<IUIAutomation2>() { let _ = (ui.SetConnectionTimeout(700), ui.SetTransactionTimeout(900)); }
        let on = drop.map(|(x, y)| spot(&ui, POINT { x, y }));
        let clicked = match (on, drop) {
            (Some(Spot::Box), Some((x, y))) => click(x, y, 0),
            (Some(Spot::Ground), Some((x, y))) => click(x, y, 48),
            _ => false,
        };
        if clicked { sleep(Duration::from_millis(90)) }
        let mut ready = typing(&ui);
        if !ready { ready = focus_box(&ui, GetAncestor(target, GA_ROOT)).unwrap_or(false); sleep(Duration::from_millis(70)) }
        log_diag(&format!("[DROP_FALLBACK] aimed: on {on:?}, clicked {clicked}, in a text box {ready}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_message_box_is_the_lowest_wide_field() {
        let r = |left, top, right, bottom| RECT { left, top, right, bottom };
        let window = r(0, 0, 1200, 800);
        let search = r(10, 40, 250, 70);
        let message = r(300, 700, 1100, 760);
        let narrow = r(1110, 770, 1180, 790);
        let hidden = r(300, 900, 1100, 960);
        assert_eq!(best(&[search, message, narrow, hidden], window), Some(1));
        assert_eq!(best(&[search], window), Some(0));
        assert_eq!(best(&[narrow], window), None);
    }
    #[test]
    fn nothing_that_acts_gets_pressed() {
        assert_eq!(kind(UIA_ButtonControlTypeId), Some(Spot::Button));
        assert_eq!(kind(UIA_HyperlinkControlTypeId), Some(Spot::Button));
        assert_eq!(kind(UIA_EditControlTypeId), Some(Spot::Box));
        assert_eq!(kind(UIA_GroupControlTypeId), None);
    }
}
