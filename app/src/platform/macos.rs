//! macOS only: the Dock icon's badge.

use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;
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
