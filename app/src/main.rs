//! Loomfox: one desktop app with three modes. This is the Code mode shell.

mod brand;
mod data;
mod fonts;
mod icons;
mod shell;
mod terminal_view;
mod theme;
// Copied in from the hyuskui registry; kept as the registry has it.
#[allow(clippy::collapsible_if, clippy::chars_next_cmp, clippy::wrong_self_convention, clippy::unwrap_or_default)]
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
    /// - `LOOMFOX_SCREENSHOT_OPEN_ALL=1` opens a shell tab in every worktree first.
    /// - `LOOMFOX_SCREENSHOT_NEEDS=text` runs `loomfox hook --status needs_you` for the first tab
    ///   of the worktree whose branch contains `text`, as an agent's hook would.
    /// - `LOOMFOX_SCREENSHOT_SELECT=text` selects the worktree whose branch contains `text`.
    /// - `LOOMFOX_SCREENSHOT_TYPE=text` types `text` into the active tab (`\n` is Enter).
    /// - `LOOMFOX_SCREENSHOT_DIALOG=1` opens the New worktree dialog, and with
    ///   `LOOMFOX_SCREENSHOT_CREATE=branch` creates that branch through it.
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
            if env("LOOMFOX_SCREENSHOT_DIALOG").is_some() {
                let _ = window.update(cx, |shell, window, cx| shell.show_new_worktree(window, cx));
                if let Some(branch) = env("LOOMFOX_SCREENSHOT_CREATE") {
                    let _ = window.update(cx, |shell, window, cx| shell.create_new_worktree(&branch, window, cx));
                }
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
