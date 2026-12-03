//! Loomfox: one desktop app with three modes. This is the Code mode shell.

mod brand;
mod data;
mod fonts;
mod icons;
mod shell;
mod terminal_view;
mod theme;
mod ui;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, point, prelude::*, px, size};

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        theme::init(cx);
        fonts::load(cx);
        let mono = fonts::mono(cx);
        let bounds = Bounds::centered(None, size(px(1440.0), px(900.0)), cx);
        let window = cx.open_window(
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
            |window, cx| cx.new(|cx| shell::Shell::new(data::load(), mono, window, cx)),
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

    /// With `LOOMFOX_SCREENSHOT=path`, saves the window as drawn and quits. With
    /// `LOOMFOX_SCREENSHOT_TYPE=text` as well, types `text` into the active tab first (`\n`
    /// becomes Enter) and gives the output time to arrive.
    pub fn schedule(window: WindowHandle<Shell>, cx: &mut App) {
        let Some(out) = std::env::var_os("LOOMFOX_SCREENSHOT") else {
            return;
        };
        let typed = std::env::var("LOOMFOX_SCREENSHOT_TYPE").ok().map(|text| text.replace("\\n", "\r").replace('\n', "\r"));
        cx.spawn(async move |cx| {
            // Let the login shell print its prompt.
            cx.background_executor().timer(Duration::from_millis(4000)).await;
            if let Some(text) = typed {
                let _ = window.update(cx, |shell, _, cx| shell.type_into_active(&text, cx));
                cx.background_executor().timer(Duration::from_millis(2000)).await;
            }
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
