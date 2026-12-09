//! The fox in the macOS menu bar (an `NSStatusItem`, through the `tray-icon` crate): Open
//! Loomfox, what needs you, Settings, Check for Updates, and the two ways to quit. Quit leaves
//! the session host running, so agents keep working and come back with the window; Quit
//! Completely ends every tab first (the Shell asks before it does, see `QuitCompletely`).
//!
//! Each item but Open and Quit shows the window and dispatches the matching app action, so the
//! menu bar's handlers in the Shell do the work and the two menus can't drift apart. The icon
//! is a template image, so macOS draws it light or dark to suit the bar; the Needs you count
//! is the item's title. View › Show in Menu Bar hides it.

use std::cell::RefCell;

use gpui::{Action, App, AnyWindowHandle};
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::app_menu::{CheckForUpdates, NeedsYou, OpenSettings, QuitCompletely};

/// The 18-point fox, black on transparent, at 2x.
const TEMPLATE: &[u8] = include_bytes!("../assets/icon/MenuBarTemplate@2x.png");

/// What an item does, by its id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Open,
    NeedsYou,
    Settings,
    Updates,
    QuitCompletely,
    Quit,
}

const CHOICES: [(&str, Choice); 6] = [
    ("open", Choice::Open),
    ("needs-you", Choice::NeedsYou),
    ("settings", Choice::Settings),
    ("updates", Choice::Updates),
    ("quit-completely", Choice::QuitCompletely),
    ("quit", Choice::Quit),
];

fn choice(id: &MenuId) -> Option<Choice> {
    CHOICES.iter().find(|(name, _)| id.0 == *name).map(|(_, choice)| *choice)
}

/// The Needs you line for a count.
fn needs_label(needs: usize) -> String {
    match needs {
        0 => "Nothing Needs You".to_string(),
        n => format!("Needs You · {n}"),
    }
}

/// The text beside the icon: the count when something needs you, else nothing.
fn title(needs: usize) -> Option<String> {
    (needs > 0).then(|| needs.to_string())
}

struct StatusItem {
    tray: TrayIcon,
    needs: MenuItem,
    shown: (usize, bool),
}

thread_local! {
    // The status item lives on the main thread, like the rest of AppKit.
    static ITEM: RefCell<Option<StatusItem>> = const { RefCell::new(None) };
}

/// Puts the fox in the menu bar (shown or not as `visible` says) and handles its menu.
/// `open_window` makes the window when there is none.
pub fn install(visible: bool, open_window: fn(&mut App) -> AnyWindowHandle, cx: &mut App) {
    let needs = MenuItem::with_id("needs-you", needs_label(0), false, None);
    let menu = Menu::new();
    let items: [&dyn tray_icon::menu::IsMenuItem; 9] = [
        &MenuItem::with_id("open", "Open Loomfox", true, None),
        &PredefinedMenuItem::separator(),
        &needs,
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("settings", "Settings…", true, None),
        &MenuItem::with_id("updates", "Check for Updates…", crate::update::bundle().is_some(), None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("quit-completely", "Quit Completely…", true, None),
        &MenuItem::with_id("quit", "Quit", true, None),
    ];
    if let Err(error) = menu.append_items(&items) {
        eprintln!("loomfox: menu bar icon: {error}");
        return;
    }
    let icon = match image::load_from_memory(TEMPLATE) {
        Ok(image) => {
            let image = image.into_rgba8();
            let (width, height) = image.dimensions();
            Icon::from_rgba_with_scale(image.into_raw(), width, height, 2.0)
        },
        Err(error) => {
            eprintln!("loomfox: menu bar icon: {error}");
            return;
        },
    };
    let tray = icon
        .map_err(|error| error.to_string())
        .and_then(|icon| {
            TrayIconBuilder::new()
                .with_id("loomfox")
                .with_icon_templated(icon)
                .with_tooltip("Loomfox")
                .with_menu(Box::new(menu))
                .build()
                .map_err(|error| error.to_string())
        });
    let tray = match tray {
        Ok(tray) => tray,
        Err(error) => {
            eprintln!("loomfox: menu bar icon: {error}");
            return;
        },
    };
    let _ = tray.set_visible(visible);
    ITEM.with(|item| *item.borrow_mut() = Some(StatusItem { tray, needs, shown: (0, visible) }));

    // Clicks arrive on AppKit's thread; they are handled on the app's, one at a time.
    let (send, receive) = async_channel::unbounded::<MenuId>();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
        let _ = send.try_send(event.id);
    })));
    cx.spawn(async move |cx| {
        while let Ok(id) = receive.recv().await {
            let Some(choice) = choice(&id) else { continue };
            cx.update(|cx| choose(choice, open_window, cx));
        }
    })
    .detach();
}

fn choose(choice: Choice, open_window: fn(&mut App) -> AnyWindowHandle, cx: &mut App) {
    if choice == Choice::Quit {
        cx.quit();
        return;
    }
    let window = cx.windows().into_iter().next().unwrap_or_else(|| open_window(cx));
    cx.activate(true);
    let action: Box<dyn Action> = match choice {
        Choice::Open | Choice::Quit => return,
        Choice::NeedsYou => Box::new(NeedsYou),
        Choice::Settings => Box::new(OpenSettings),
        Choice::Updates => Box::new(CheckForUpdates),
        Choice::QuitCompletely => Box::new(QuitCompletely),
    };
    let _ = window.update(cx, |view, window, cx| {
        window.activate_window();
        if let Ok(shell) = view.downcast::<crate::shell::Shell>() {
            crate::shell::Shell::focus_if_unfocused(&shell, window, cx);
        }
        window.dispatch_action(action, cx);
    });
}

/// Shows the Needs you count, and the icon or not; does nothing until something changed.
pub fn sync(needs: usize, visible: bool) {
    ITEM.with(|item| {
        let mut item = item.borrow_mut();
        let Some(item) = item.as_mut() else { return };
        if item.shown == (needs, visible) {
            return;
        }
        if item.shown.1 != visible {
            let _ = item.tray.set_visible(visible);
        }
        if item.shown.0 != needs {
            item.needs.set_text(needs_label(needs));
            item.needs.set_enabled(needs > 0);
            item.tray.set_title(title(needs));
        }
        item.shown = (needs, visible);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_id_has_a_choice() {
        for (name, expected) in CHOICES {
            assert_eq!(choice(&MenuId::new(name)), Some(expected));
        }
        assert_eq!(choice(&MenuId::new("something-else")), None);
    }

    #[test]
    fn the_count_shows_only_when_something_needs_you() {
        assert_eq!(needs_label(0), "Nothing Needs You");
        assert_eq!(needs_label(3), "Needs You · 3");
        assert_eq!(title(0), None);
        assert_eq!(title(12).as_deref(), Some("12"));
    }

    #[test]
    fn the_template_is_an_18_point_image_at_2x() {
        let image = image::load_from_memory(TEMPLATE).unwrap().into_rgba8();
        assert_eq!(image.height(), 36);
        assert!(image.pixels().all(|pixel| pixel[0] == 0 && pixel[1] == 0 && pixel[2] == 0), "black only, so macOS can tint it");
        assert!(image.pixels().any(|pixel| pixel[3] == 255));
    }
}
