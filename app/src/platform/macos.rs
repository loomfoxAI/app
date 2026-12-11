//! macOS only: the Dock icon's badge, and which key AppKit is handling.

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSEventType};
use objc2_foundation::NSString;

pub fn set_dock_badge(count: Option<usize>) {
    // Screenshot runs draw offscreen with no Dock icon of their own.
    if cfg!(feature = "screenshot") {
        return;
    }
    // AppKit is main-thread only; the app calls this from its UI thread.
    let Some(mtm) = MainThreadMarker::new() else { return };
    let label = count.filter(|count| *count > 0).map(|count| NSString::from_str(&count.to_string()));
    NSApplication::sharedApplication(mtm).dockTile().setBadgeLabel(label.as_deref());
}

/// True while AppKit is handling a plain Return (or keypad Enter) key press: no Shift, Option,
/// Command or Control. An input method that commits its text on Return often keeps the key, so
/// a text box asks this to tell "Return committed the syllable" from any other commit.
pub fn handling_plain_return() -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let Some(event) = NSApplication::sharedApplication(mtm).currentEvent() else { return false };
    if event.r#type() != NSEventType::KeyDown || !matches!(event.keyCode(), 36 | 76) {
        return false;
    }
    let held = NSEventModifierFlags::Shift | NSEventModifierFlags::Option | NSEventModifierFlags::Command | NSEventModifierFlags::Control;
    !event.modifierFlags().intersects(held)
}
