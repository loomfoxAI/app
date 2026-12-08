//! A read-only tab with a task's changes against its base: one unified diff per file, added
//! lines in green and removed ones in red.

use gpui::{App, Context, FocusHandle, Focusable, Hsla, SharedString, Window, div, prelude::*, px, uniform_list};
use loomfox_core::git::FileDiff;

use crate::tokens::brand;
use crate::tokens::theme::ActiveTheme;

/// What one line of the list is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A file's name, starting its section.
    File,
    /// `@@ … @@`.
    Hunk,
    Added,
    Removed,
    Context,
    /// git's `diff --git`, `index`, `---`, `+++` lines: kept out of the way.
    Meta,
}

pub struct DiffView {
    title: String,
    summary: String,
    lines: Vec<(Kind, SharedString)>,
    focus: FocusHandle,
    mono: SharedString,
}

impl DiffView {
    /// `title`: what the tab is called ("Changes · 3"); `files` from `task::diff`.
    pub fn new(title: String, files: &[FileDiff], mono: SharedString, cx: &mut Context<Self>) -> Self {
        let mut lines = Vec::new();
        let (mut added, mut removed) = (0, 0);
        for file in files {
            lines.push((Kind::File, SharedString::from(file.path.clone())));
            let mut in_hunk = false;
            for line in file.text.lines() {
                let kind = classify(line, in_hunk);
                in_hunk = match kind {
                    Kind::Hunk => true,
                    Kind::Meta => false,
                    _ => in_hunk,
                };
                match kind {
                    Kind::Added => added += 1,
                    Kind::Removed => removed += 1,
                    _ => {},
                }
                if kind != Kind::Meta {
                    // Tabs as four spaces, so columns line up in the list.
                    lines.push((kind, SharedString::from(line.replace('\t', "    "))));
                }
            }
        }
        let files_word = if files.len() == 1 { "file" } else { "files" };
        let summary = format!("{} {files_word} changed · +{added} −{removed}", files.len());
        Self { title, summary, lines, focus: cx.focus_handle(), mono }
    }

    pub fn title(&self) -> String {
        self.title.clone()
    }
}

/// What a line of `git diff` output is. Inside a hunk only a new `diff --git` is a header, so an
/// added line reading `++ x` isn't mistaken for `+++ b/file`.
fn classify(line: &str, in_hunk: bool) -> Kind {
    const META: [&str; 8] =
        ["diff --git", "index ", "--- ", "+++ ", "new file mode", "deleted file mode", "similarity index", "rename "];
    let header = if in_hunk { line.starts_with("diff --git") } else { META.iter().any(|p| line.starts_with(p)) };
    if header {
        Kind::Meta
    } else if line.starts_with("@@") {
        Kind::Hunk
    } else if line.starts_with('+') {
        Kind::Added
    } else if line.starts_with('-') {
        Kind::Removed
    } else {
        Kind::Context
    }
}

impl Focusable for DiffView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for DiffView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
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
            .child(div().flex_1().min_w_0().truncate().child(self.summary.clone()))
            .child("read-only");
        if self.lines.is_empty() {
            return div().track_focus(&self.focus).size_full().flex().flex_col().child(header).child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("No changes yet."),
            );
        }
        let lines = self.lines.clone();
        let mono = self.mono.clone();
        let (fg, muted, border) = (theme.foreground, theme.muted_foreground, theme.border);
        let tint = |color: Hsla| Hsla { a: 0.12, ..color };
        let (green, red) = (brand::success(), theme.destructive);
        div().track_focus(&self.focus).size_full().flex().flex_col().child(header).child(
            uniform_list("diff-lines", lines.len(), move |range, _window, _cx| {
                range
                    .map(|ix| {
                        let (kind, text) = &lines[ix];
                        let row = div().h(px(18.0)).px_3().flex().items_center().font_family(mono.clone());
                        match kind {
                            Kind::File => row
                                .h(px(26.0))
                                .mt_1()
                                .border_b_1()
                                .border_color(border)
                                .text_size(px(12.5))
                                .text_color(fg)
                                .child(text.clone()),
                            Kind::Hunk => row.text_size(px(12.0)).text_color(muted).child(text.clone()),
                            Kind::Added => {
                                row.bg(tint(green)).text_size(px(12.5)).text_color(green).child(text.clone())
                            },
                            Kind::Removed => row.bg(tint(red)).text_size(px(12.5)).text_color(red).child(text.clone()),
                            Kind::Context | Kind::Meta => row.text_size(px(12.5)).text_color(fg).child(text.clone()),
                        }
                        .whitespace_nowrap()
                    })
                    .collect()
            })
            .flex_1(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, classify};

    #[test]
    fn diff_lines_are_classified() {
        let text = "diff --git a/a.rs b/a.rs\nindex 1..2 100644\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1,2 @@\n-old\n+new\n+++ x\n--- y\n same\n";
        let mut in_hunk = false;
        let kinds: Vec<Kind> = text
            .lines()
            .map(|line| {
                let kind = classify(line, in_hunk);
                in_hunk |= kind == Kind::Hunk;
                kind
            })
            .collect();
        use Kind::*;
        assert_eq!(kinds, [Meta, Meta, Meta, Meta, Hunk, Removed, Added, Added, Removed, Context]);
    }
}
