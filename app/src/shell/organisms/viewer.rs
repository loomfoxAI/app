//! Read-only file tabs: text and code in mono with line numbers, images that pan and zoom
//! (after Orca's image viewer), other binary files described. Markdown files open as
//! [`crate::shell::organisms::markdown::MarkdownView`] instead. Each has a path bar with reload and a ⋯ menu.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, FocusHandle, Focusable, MouseButton, Pixels, Point, SharedString, Window, div, img,
    prelude::*, px, uniform_list,
};

use crate::tokens::brand;
use crate::tokens::icons::{ELLIPSIS, MAXIMIZE, ROTATE_CW, ZOOM_IN, ZOOM_OUT, icon};
use crate::pan_zoom::{self, View};
use crate::tokens::theme::{ActiveTheme, Theme};
use crate::ui::dropdown_menu::{DropdownMenu, MenuItem};
use crate::ui::popover::{Align, Side};
use crate::ui::tooltip::Tooltip;

/// Larger text files show only their start.
const MAX_TEXT: u64 = 2 * 1024 * 1024;
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "ico", "tiff"];

#[derive(Debug, PartialEq, Eq)]
pub enum Content {
    Text { lines: Vec<String>, truncated: bool },
    Image,
    Binary { bytes: u64 },
    Error(String),
}

pub fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| IMAGE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdx"))
}

/// What `path` holds. Text is anything without a NUL byte in its first 8 KB that reads as UTF-8
/// (invalid sequences are replaced).
pub fn load(path: &Path) -> Content {
    if is_image(path) {
        return Content::Image;
    }
    let bytes = match std::fs::metadata(path) {
        Ok(meta) => meta.len(),
        Err(error) => return Content::Error(format!("Couldn't read the file: {error}")),
    };
    let data = match std::fs::File::open(path).and_then(|file| {
        use std::io::Read;
        let mut data = Vec::new();
        file.take(MAX_TEXT).read_to_end(&mut data)?;
        Ok(data)
    }) {
        Ok(data) => data,
        Err(error) => return Content::Error(format!("Couldn't read the file: {error}")),
    };
    if data[..data.len().min(8192)].contains(&0) {
        return Content::Binary { bytes };
    }
    let text = String::from_utf8_lossy(&data);
    let lines = text.lines().map(|line| line.replace('\t', "    ")).collect();
    Content::Text { lines, truncated: bytes > MAX_TEXT }
}

/// A width and height in pixels.
type Size = (f32, f32);

pub struct FileViewer {
    path: PathBuf,
    content: Content,
    focus: FocusHandle,
    mono: SharedString,
    /// An image's natural size, when it could be read.
    size: Option<(u32, u32)>,
    bytes: u64,
    /// Where the image is panned and zoomed to; None while it's fitted.
    view: Option<View>,
    /// Where the image's surface was last drawn.
    surface: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The pointer's last position while the image is dragged.
    dragging: Option<Point<Pixels>>,
    menu_open: bool,
    /// The line a search result pointed at (1-based), highlighted.
    line: Option<usize>,
    lines_scroll: gpui::UniformListScrollHandle,
}

impl FileViewer {
    pub fn new(path: PathBuf, mono: SharedString, cx: &mut Context<Self>) -> Self {
        let mut viewer = Self {
            content: Content::Binary { bytes: 0 },
            path,
            focus: cx.focus_handle(),
            mono,
            size: None,
            bytes: 0,
            view: None,
            surface: Rc::default(),
            dragging: None,
            menu_open: false,
            line: None,
            lines_scroll: gpui::UniformListScrollHandle::new(),
        };
        viewer.reload();
        viewer
    }

    /// Scrolls to `line` (1-based) and highlights it.
    pub fn go_to_line(&mut self, line: usize, cx: &mut Context<Self>) {
        self.line = Some(line);
        self.lines_scroll.scroll_to_item(line.saturating_sub(1), gpui::ScrollStrategy::Center);
        cx.notify();
    }

    /// Reads the file again.
    fn reload(&mut self) {
        self.content = load(&self.path);
        self.bytes = std::fs::metadata(&self.path).map(|meta| meta.len()).unwrap_or_default();
        self.size = (self.content == Content::Image)
            .then(|| imagesize::size(&self.path).ok())
            .flatten()
            .map(|size| (size.width as u32, size.height as u32));
        self.view = None;
    }

    /// The image's size, the surface's, and the fit scale, once both are known.
    fn geometry(&self) -> Option<(Size, Size, f32)> {
        let (width, height) = self.size?;
        let bounds = self.surface.get()?;
        let content = (width as f32, height as f32);
        let viewport = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        Some((content, viewport, pan_zoom::fit_scale(content, viewport)))
    }

    /// Zooms by `factor` about `anchor` (surface pixels), or its middle.
    fn zoom_by(&mut self, factor: f32, anchor: Option<(f32, f32)>, cx: &mut Context<Self>) {
        let Some((content, viewport, fit)) = self.geometry() else { return };
        let view = self.view.unwrap_or(View::fitted(content));
        let anchor = anchor.unwrap_or((viewport.0 / 2.0, viewport.1 / 2.0));
        self.view = Some(pan_zoom::zoom_at(view, view.zoom * factor, anchor, viewport, fit, content));
        cx.notify();
    }

    fn pan_by(&mut self, delta: (f32, f32), cx: &mut Context<Self>) {
        let Some((content, _, fit)) = self.geometry() else { return };
        let view = self.view.unwrap_or(View::fitted(content));
        self.view = Some(pan_zoom::pan(view, delta, fit * view.zoom, content));
        cx.notify();
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn title(&self) -> String {
        self.path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default()
    }
}

impl Focusable for FileViewer {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for FileViewer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let note = |text: String| {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(text)
        };
        let header = self.header(&theme, cx);
        let body = match &self.content {
            Content::Text { lines, truncated } => {
                let lines = lines.clone();
                let count = lines.len();
                let gutter = px(8.0 * (count.max(1).ilog10() as f32 + 2.0));
                let mono = self.mono.clone();
                let muted = theme.muted_foreground;
                let marked = self.line.map(|line| line.saturating_sub(1));
                let mark = brand::fox_orange().opacity(0.16);
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        uniform_list("viewer-lines", count, move |range, _window, _cx| {
                            range
                                .map(|ix| {
                                    div()
                                        .h(px(18.0))
                                        .w_full()
                                        .when(marked == Some(ix), |this| this.bg(mark))
                                        .flex()
                                        .gap_3()
                                        .px_3()
                                        .font_family(mono.clone())
                                        .text_size(px(12.5))
                                        .child(
                                            div()
                                                .flex_none()
                                                .w(gutter)
                                                .text_right()
                                                .text_color(muted)
                                                .child(format!("{}", ix + 1)),
                                        )
                                        .child(div().whitespace_nowrap().child(lines[ix].clone()))
                                })
                                .collect()
                        })
                        .track_scroll(&self.lines_scroll)
                        .flex_1(),
                    )
                    .when(*truncated, |this| {
                        this.child(
                            div()
                                .flex_none()
                                .px_3()
                                .py_1()
                                .border_t_1()
                                .border_color(theme.border)
                                .text_xs()
                                .text_color(brand::apricot())
                                .child("Showing the first 2 MB."),
                        )
                    })
                    .into_any_element()
            },
            Content::Image => self.image(&theme, cx),
            Content::Binary { bytes } => note(format!("Binary file, {bytes} bytes. Not shown.")).into_any_element(),
            Content::Error(error) => note(error.clone()).into_any_element(),
        };
        div()
            .track_focus(&self.focus)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(theme.background)
            .child(header)
            .child(body)
    }
}

impl FileViewer {
    /// The path, reload and the ⋯ menu (Reveal in Finder, Copy Path, Open With Default App).
    fn header(&self, theme: &Theme, cx: &mut Context<Self>) -> gpui::Div {
        let small = |id: &'static str, glyph: &'static [u8]| {
            div()
                .id(id)
                .size(px(24.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(|style| style.bg(brand::panel_raised()))
                .child(icon(glyph).size(px(14.0)).text_color(theme.muted_foreground))
        };
        let reveal = self.path.clone();
        let copy = self.path.clone();
        let open = self.path.clone();
        let menu = DropdownMenu::new("viewer-menu", self.menu_open)
            .side(Side::Bottom)
            .align(Align::End)
            .width(px(220.0))
            .trigger(small("viewer-more", ELLIPSIS))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                this.menu_open = *open;
                cx.notify();
            }))
            .item(MenuItem::new("Reveal in Finder").on_select(cx.listener(move |this, _, _, cx| {
                this.menu_open = false;
                run_open(&["-R".as_ref(), reveal.as_os_str()]);
                cx.notify();
            })))
            .item(MenuItem::new("Copy Path").on_select(cx.listener(move |this, _, _, cx| {
                this.menu_open = false;
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.to_string_lossy().into_owned()));
                cx.notify();
            })))
            .item(MenuItem::new("Open With Default App").on_select(cx.listener(move |this, _, _, cx| {
                this.menu_open = false;
                run_open(&[open.as_os_str()]);
                cx.notify();
            })));
        div()
            .flex_none()
            .h(px(32.0))
            .pl_3()
            .pr_1()
            .flex()
            .items_center()
            .gap_1()
            .border_b_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(div().flex_1().min_w_0().truncate().child(crate::shell::display_path(&self.path)))
            .child(div().mr_1().child("read-only"))
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("viewer-header-", &bounds))
            .child(Tooltip::new("viewer-reload-tip", "Reload").trigger(small("viewer-reload", ROTATE_CW).on_click(
                cx.listener(|this, _, _, cx| {
                    this.reload();
                    cx.notify();
                }),
            )))
            .child(menu)
    }

    /// The image on a surface that pans (drag, scroll) and zooms (pinch, Ctrl+scroll), with
    /// Orca's footer: zoom out, fit, zoom in, the scale, then name, size and bytes.
    fn image(&self, theme: &Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let surface = self.surface.clone();
        let placed = self.geometry().map(|(content, viewport, fit)| {
            let view = self.view.unwrap_or(View::fitted(content));
            let scale = fit * view.zoom;
            let left = viewport.0 / 2.0 - view.center.0 * scale;
            let top = viewport.1 / 2.0 - view.center.1 * scale;
            (left, top, content.0 * scale, content.1 * scale, scale)
        });
        let picture = placed.map(|(left, top, width, height, _)| {
            img(self.path.clone()).absolute().left(px(left)).top(px(top)).w(px(width)).h(px(height))
        });
        let local = move |position: Point<Pixels>| {
            surface
                .get()
                .map(|bounds| (f32::from(position.x - bounds.origin.x), f32::from(position.y - bounds.origin.y)))
        };
        let wheel_local = local.clone();
        let pinch_local = local.clone();
        let canvas = div()
            .id("image-surface")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(brand::panel())
            .cursor(if self.dragging.is_some() { gpui::CursorStyle::ClosedHand } else { gpui::CursorStyle::OpenHand })
            .children(picture)
            .on_scroll(cx.listener(move |this, event: &gpui::ScrollEvent, _, cx| {
                let delta = event.delta.pixel_delta(px(16.0));
                let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
                if event.modifiers.control || event.modifiers.platform {
                    this.zoom_by(pan_zoom::pinch_factor(-dy), wheel_local(event.position), cx);
                } else {
                    this.pan_by((dx, dy), cx);
                }
            }))
            .on_pinch(cx.listener(move |this, event: &gpui::PinchEvent, _, cx| {
                this.zoom_by(1.0 + event.delta, pinch_local(event.position), cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    this.dragging = Some(event.position);
                    window.focus(&this.focus, cx);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                let Some(last) = this.dragging else { return };
                if event.pressed_button != Some(MouseButton::Left) {
                    this.dragging = None;
                    cx.notify();
                    return;
                }
                this.dragging = Some(event.position);
                this.pan_by((f32::from(event.position.x - last.x), f32::from(event.position.y - last.y)), cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.dragging = None;
                    cx.notify();
                }),
            );
        let scale = placed.map(|(.., scale)| scale);
        let control = |id: &'static str, glyph: &'static [u8]| {
            div()
                .id(id)
                .size(px(24.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(|style| style.bg(brand::panel_raised()))
                .child(icon(glyph).size(px(14.0)).text_color(theme.muted_foreground))
        };
        let name = self.path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let footer = div()
            .flex_none()
            .h(px(32.0))
            .px_2()
            .flex()
            .items_center()
            .gap_1()
            .border_t_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(theme.muted_foreground)
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("viewer-footer-", &bounds))
            .child(
                Tooltip::new("zoom-out-tip", "Zoom out").trigger(
                    control("zoom-out", ZOOM_OUT)
                        .on_click(cx.listener(|this, _, _, cx| this.zoom_by(1.0 / pan_zoom::STEP, None, cx))),
                ),
            )
            .child(Tooltip::new("zoom-fit-tip", "Fit to view").trigger(control("zoom-fit", MAXIMIZE).on_click(
                cx.listener(|this, _, _, cx| {
                    this.view = None;
                    cx.notify();
                }),
            )))
            .child(
                Tooltip::new("zoom-in-tip", "Zoom in").trigger(
                    control("zoom-in", ZOOM_IN)
                        .on_click(cx.listener(|this, _, _, cx| this.zoom_by(pan_zoom::STEP, None, cx))),
                ),
            )
            .child(
                div()
                    .w(px(44.0))
                    .text_center()
                    .text_color(theme.foreground)
                    .child(scale.map(|scale| format!("{}%", (scale * 100.0).round())).unwrap_or_default()),
            )
            .child(div().flex_1().min_w_0().truncate().ml_2().child(name))
            .children(self.size.map(|(width, height)| div().flex_none().child(format!("{width} x {height}"))))
            .child(div().flex_none().ml_3().mr_1().child(pan_zoom::bytes(self.bytes)));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .on_children_prepainted({
                        let surface = self.surface.clone();
                        let notify = cx.entity().downgrade();
                        move |bounds, _, cx| {
                            let Some(bounds) = bounds.first().copied() else { return };
                            if surface.replace(Some(bounds)) != Some(bounds) {
                                // Placing the image needs the surface's size: draw again.
                                let _ = notify.update(cx, |_, cx| cx.notify());
                            }
                        }
                    })
                    .child(canvas),
            )
            .child(footer)
            .into_any_element()
    }
}

fn run_open(args: &[&std::ffi::OsStr]) {
    if let Err(error) = std::process::Command::new("/usr/bin/open").args(args).spawn() {
        eprintln!("loomfox: could not run open: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_text_images_and_binary_apart() {
        let dir = tempfile::tempdir().unwrap();
        let text = dir.path().join("main.rs");
        std::fs::write(&text, "fn main() {\n\tprintln!();\n}\n").unwrap();
        assert_eq!(
            load(&text),
            Content::Text { lines: vec!["fn main() {".into(), "    println!();".into(), "}".into()], truncated: false }
        );
        let binary = dir.path().join("blob.bin");
        std::fs::write(&binary, [0u8, 1, 2, 3]).unwrap();
        assert_eq!(load(&binary), Content::Binary { bytes: 4 });
        assert_eq!(load(&dir.path().join("logo.PNG")), Content::Image);
        assert!(matches!(load(&dir.path().join("missing.txt")), Content::Error(_)));
        assert!(is_markdown(Path::new("README.md")));
    }
}
