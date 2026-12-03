//! Loomfox: one desktop app with three modes. This is the Code mode shell.

mod brand;
mod data;
mod fonts;
mod icons;
mod search;
mod shell;
mod terminal_view;
mod theme;
// Copied in from the hyuskui registry; kept as the registry has it.
#[allow(
    clippy::collapsible_if,
    clippy::chars_next_cmp,
    clippy::wrong_self_convention,
    clippy::unwrap_or_default,
    clippy::new_ret_no_self
)]
mod ui;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, point, prelude::*, px, size};

fn main() {
    // `loomfox hook ...`: an agent reporting its state into a session file (see loomfox-agents).
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("hook") {
        if let Err(error) = loomfox_agents::hook::run(&args[1..], std::io::stdin()) {
            eprintln!("loomfox hook: {error}");
            std::process::exit(1);
        }
        return;
    }
    gpui_platform::application().run(|cx: &mut App| {
        theme::init(cx);
        fonts::load(cx);
        shell::bind_keys(cx);
        let mono = fonts::mono(cx);
        let bounds = Bounds::centered(None, size(px(1440.0), px(900.0)), cx);
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Loomfox".into()),
                        appears_transparent: true,
                        traffic_light_position: Some(point(px(14.0), px(14.0))),
                    }),
                    window_min_size: Some(size(px(1000.0), px(600.0))),
                    ..Default::default()
                },
                |window, cx| cx.new(|cx| shell::Shell::new(data::root(), mono, window, cx)),
            )
            .expect("failed to open the Loomfox window");
        cx.activate(true);
        #[cfg(feature = "screenshot")]
        screenshot::schedule(window, cx);
        #[cfg(not(feature = "screenshot"))]
        let _ = window;
    });
}

#[cfg(feature = "screenshot")]
mod screenshot {
    use std::time::Duration;

    use gpui::{App, WindowHandle};

    use crate::shell::Shell;

    /// With `LOOMFOX_SCREENSHOT=path`, saves the window as drawn and quits. Optional:
    /// - `LOOMFOX_SCREENSHOT_OPEN_ALL=1` opens a shell tab in every row first.
    /// - `LOOMFOX_SCREENSHOT_NEEDS=text` runs `loomfox hook --status needs_you` for the first tab
    ///   of the row whose fox or branch contains `text`, as an agent's hook would.
    /// - `LOOMFOX_SCREENSHOT_SELECT=text` selects the first row whose fox or branch contains `text`.
    /// - `LOOMFOX_SCREENSHOT_TYPE=text` types `text` into the active tab (`\n` is Enter).
    /// - `LOOMFOX_SCREENSHOT_ADD_FOX=kit` adds that fox to the selected project.
    /// - `LOOMFOX_SCREENSHOT_NEW_FOX=1` opens the New fox dialog (with `LOOMFOX_SCREENSHOT_REPORTS=1`,
    ///   its Reports to menu too); any other value creates a fox of that name through it.
    /// - `LOOMFOX_SCREENSHOT_KEYS=cmd-t,cmd-alt-t` presses those keys with the terminal focused
    ///   and prints the tabs after.
    /// - `LOOMFOX_SCREENSHOT_MENU=1` opens the + menu; any other value is typed into its search.
    /// - `LOOMFOX_SCREENSHOT_SUBMENU=claude` opens that agent's submenu in the menu.
    /// - `LOOMFOX_SCREENSHOT_AGENTS=1` opens Agent settings.
    pub fn schedule(window: WindowHandle<Shell>, cx: &mut App) {
        let Some(out) = std::env::var_os("LOOMFOX_SCREENSHOT") else {
            return;
        };
        let env = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        let typed = env("LOOMFOX_SCREENSHOT_TYPE").map(|text| text.replace("\\n", "\r").replace('\n', "\r"));
        cx.spawn(async move |cx| {
            if env("LOOMFOX_SCREENSHOT_OPEN_ALL").is_some() {
                let _ = window.update(cx, |shell, _, cx| shell.open_all(cx));
            }
            // Let the login shells print their prompts.
            cx.background_executor().timer(Duration::from_millis(4000)).await;
            if let Some(needle) = env("LOOMFOX_SCREENSHOT_NEEDS") {
                let session = window
                    .update(cx, |shell, _, cx| shell.find_row(&needle).and_then(|path| shell.session_of(&path, cx)))
                    .ok()
                    .flatten();
                match (session, std::env::current_exe()) {
                    (Some(session), Ok(exe)) => {
                        let status = std::process::Command::new(exe)
                            .args(["hook", "--session"])
                            .arg(&session)
                            .args(["--status", "needs_you", "--detail", "Claude needs your permission to use Bash"])
                            .status();
                        eprintln!("loomfox: hook into {}: {status:?}", session.display());
                    },
                    _ => eprintln!("loomfox: no session for {needle}"),
                }
            }
            if let Some(needle) = env("LOOMFOX_SCREENSHOT_SELECT") {
                let _ = window.update(cx, |shell, window, cx| {
                    if let Some(path) = shell.find_row(&needle) {
                        shell.select_path(path, window, cx);
                    }
                });
            }
            if let Some(text) = typed {
                let _ = window.update(cx, |shell, _, cx| shell.type_into_active(&text, cx));
            }
            if let Some(fox) = env("LOOMFOX_SCREENSHOT_ADD_FOX") {
                let _ = window.update(cx, |shell, window, cx| shell.add_fox_here(&fox, window, cx));
                cx.background_executor().timer(Duration::from_millis(2000)).await;
            }
            if let Some(new_fox) = env("LOOMFOX_SCREENSHOT_NEW_FOX") {
                let name = (new_fox != "1").then_some(new_fox);
                let _ = window.update(cx, |shell, window, cx| shell.show_new_fox(name.as_deref(), window, cx));
                if env("LOOMFOX_SCREENSHOT_REPORTS").is_some() {
                    // The menu anchors to its trigger, which needs the dialog drawn first.
                    cx.background_executor().timer(Duration::from_millis(500)).await;
                    let _ = window.update(cx, |shell, _, cx| shell.show_reports_menu(cx));
                    cx.background_executor().timer(Duration::from_millis(800)).await;
                }
                if name.is_some() {
                    cx.background_executor().timer(Duration::from_millis(2500)).await;
                }
            }
            if let Some(keys) = env("LOOMFOX_SCREENSHOT_KEYS") {
                for key in keys.split(',').map(|key| key.trim().to_string()).collect::<Vec<_>>() {
                    let parsed = gpui::Keystroke::parse(key.clone().leak()).map_err(|error| error.to_string());
                    // Through the plain window handle: the key's action updates the Shell itself.
                    let any: gpui::AnyWindowHandle = window.into();
                    let _ = any.update(cx, |_, window, cx| match parsed {
                        Ok(keystroke) => {
                            let handled = window.dispatch_keystroke(keystroke, cx);
                            eprintln!("loomfox: pressed {key}: handled={handled}");
                        },
                        Err(error) => eprintln!("loomfox: bad key {key}: {error}"),
                    });
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                }
                let _ = window.update(cx, |shell, _, cx| eprintln!("loomfox: tabs {:?}", shell.tab_summary(cx)));
            }
            if let Some(menu) = env("LOOMFOX_SCREENSHOT_MENU") {
                let query = (menu != "1").then_some(menu);
                let _ = window.update(cx, |shell, window, cx| shell.show_menu(query.as_deref(), window, cx));
                if let Some(id) = env("LOOMFOX_SCREENSHOT_SUBMENU") {
                    let _ = window.update(cx, |shell, _, cx| shell.show_submenu(&id, cx));
                }
            }
            if env("LOOMFOX_SCREENSHOT_AGENTS").is_some() {
                let _ = window.update(cx, |shell, _, cx| shell.show_agent_settings(cx));
            }
            // Session polling and typed output need a moment.
            cx.background_executor().timer(Duration::from_millis(2000)).await;
            match window.update(cx, |_, window, _| window.render_to_image()) {
                Ok(Ok(image)) => match image.save(&out) {
                    Ok(()) => eprintln!("loomfox: saved {}", out.to_string_lossy()),
                    Err(error) => eprintln!("loomfox: failed to save screenshot: {error}"),
                },
                Ok(Err(error)) => eprintln!("loomfox: failed to render screenshot: {error:#}"),
                Err(error) => eprintln!("loomfox: window gone: {error:#}"),
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    }
}
