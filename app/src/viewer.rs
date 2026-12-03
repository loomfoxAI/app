//! Read-only file tabs: text and code in mono with line numbers, images drawn, other binary
//! files described. Markdown files open as [`crate::markdown::MarkdownView`] instead.

use std::path::{Path, PathBuf};

use gpui::{App, Context, FocusHandle, Focusable, SharedString, Window, div, img, prelude::*, px, uniform_list};

use crate::brand;
use crate::theme::ActiveTheme;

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

pub struct FileViewer {
    path: PathBuf,
    content: Content,
    focus: FocusHandle,
    mono: SharedString,
}

impl FileViewer {
    pub fn new(path: PathBuf, mono: SharedString, cx: &mut Context<Self>) -> Self {
        Self { content: load(&path), path, focus: cx.focus_handle(), mono }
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
        let header = div()
            .flex_none()
            .h(px(32.0))
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(div().flex_1().min_w_0().truncate().child(crate::shell::display_path(&self.path)))
            .child("read-only");
        let body = match &self.content {
            Content::Text { lines, truncated } => {
                let lines = lines.clone();
                let count = lines.len();
                let gutter = px(8.0 * (count.max(1).ilog10() as f32 + 2.0));
                let mono = self.mono.clone();
                let muted = theme.muted_foreground;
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
            Content::Image => div()
                .flex_1()
                .min_h_0()
                .p_6()
                .flex()
                .items_center()
                .justify_center()
                .child(img(self.path.clone()).max_w_full().max_h_full())
                .into_any_element(),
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
