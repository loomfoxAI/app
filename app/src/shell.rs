//! The window: top bar with the mode switcher, then (in Code mode) the company rail, the
//! worktree sidebar, the session tabs with their terminal, the right panel, and the footer.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, Context, Div, FontWeight, Hsla, SharedString, Stateful, Window, div, prelude::*, px,
};
use loomfox_agents::{AgentKind, Session, SessionSource, SessionStatus, StubSessions};

use crate::brand;
use crate::data::{CompanyView, WorktreeRow};
use crate::fonts;
use crate::icons::{
    CHECK, CHEVRON_DOWN, CHEVRON_RIGHT, CIRCLE_CHECK, FILE, FOLDER, FOLDER_OPEN, GIT_BRANCH, PLUS, SQUARE_TERMINAL,
    USERS, X, icon,
};
use crate::theme::{ActiveTheme, Theme};
use crate::ui::avatar::Avatar;
use crate::ui::badge::{Badge, BadgeVariant};
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::kbd::Kbd;
use crate::ui::progress::Progress;
use crate::ui::scroll_area::ScrollArea;
use crate::ui::separator::Separator;
use crate::ui::tabs::Tabs;
use crate::ui::tooltip::Tooltip;

const MODES: [&str; 3] = ["Companies", "Code", "Market"];
const CODE_MODE: usize = 1;
const TOP_BAR: f32 = 44.0;
const RAIL: f32 = 64.0;
const SIDEBAR: f32 = 260.0;
const RIGHT_PANEL: f32 = 300.0;
const FOOTER: f32 = 32.0;

/// The right panel's tabs: icon and tooltip.
const RIGHT_TABS: [(&[u8], &str); 4] =
    [(FOLDER, "Files"), (USERS, "Agents"), (GIT_BRANCH, "Source control"), (CIRCLE_CHECK, "Checks")];

pub struct Shell {
    companies: Vec<CompanyView>,
    mono: SharedString,
    mode: usize,
    company: usize,
    worktree: usize,
    tab: usize,
    right_tab: usize,
    /// Folders open in the Files tree.
    expanded: HashSet<PathBuf>,
    sessions: Vec<Session>,
}

impl Shell {
    pub fn new(companies: Vec<CompanyView>, mono: SharedString) -> Self {
        let mut shell = Self {
            companies,
            mono,
            mode: CODE_MODE,
            company: 0,
            worktree: 0,
            tab: 0,
            right_tab: 0,
            expanded: HashSet::new(),
            sessions: Vec::new(),
        };
        shell.select_company(0);
        shell
    }

    fn select_company(&mut self, ix: usize) {
        self.company = ix;
        self.expanded.clear();
        if let Some(path) = &self.companies[ix].path {
            self.expanded.insert(path.join("projects"));
        }
        self.select_worktree(0);
    }

    fn select_worktree(&mut self, ix: usize) {
        self.worktree = ix;
        self.tab = 0;
        self.sessions = match self.companies[self.company].worktrees.get(ix) {
            Some(tree) => StubSessions.sessions(&tree.path),
            None => Vec::new(),
        };
    }

    fn current_company(&self) -> &CompanyView {
        &self.companies[self.company]
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let body = if self.mode == CODE_MODE {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(self.rail(&theme, cx))
                .child(self.sidebar(&theme, cx))
                .child(self.main(&theme, cx))
                .child(self.right_panel(&theme, cx))
                .into_any_element()
        } else {
            placeholder_mode(MODES[self.mode], &theme).into_any_element()
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .font_family(fonts::SANS)
            .text_sm()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.top_bar(&theme, cx))
            .child(body)
            .when(self.mode == CODE_MODE, |this| this.child(self.footer(&theme)))
    }
}

// Top bar and modes.
impl Shell {
    fn top_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let switcher = MODES
            .iter()
            .fold(Tabs::new("mode", self.mode), |tabs, mode| tabs.tab(*mode))
            .on_select(cx.listener(|this, ix: &usize, _, cx| {
                this.mode = *ix;
                cx.notify();
            }));
        div()
            .flex_none()
            .h(px(TOP_BAR))
            .flex()
            .items_center()
            .justify_center()
            .relative()
            .border_b_1()
            .border_color(theme.border)
            .bg(brand::panel())
            .child(switcher)
            .child(
                div()
                    .absolute()
                    .right(px(12.0))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Search")
                    .child(Kbd::new("⌘K")),
            )
    }
}

fn placeholder_mode(name: &str, theme: &Theme) -> Div {
    let line = match name {
        "Companies" => "Slack-like AI companies of foxes: channels, foxes and workflows. Coming after Code mode.",
        _ => "Publish and buy company snapshots. Coming after Companies mode.",
    };
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child(format!("{name} mode")))
        .child(div().text_color(theme.muted_foreground).child(line))
}

// Company rail and worktree sidebar.
impl Shell {
    fn rail(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let buttons = self.companies.iter().enumerate().map(|(ix, company)| {
            let selected = ix == self.company;
            let button = div()
                .id(("company", ix))
                .size(px(40.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(10.0))
                .border_2()
                .border_color(if selected { brand::fox_orange() } else { gpui::transparent_black() })
                .cursor_pointer()
                .child(Avatar::new(company.initials.clone()).size(px(32.0)).radius(px(8.0)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_company(ix);
                    cx.notify();
                }));
            Tooltip::new(("company-tip", ix), company.name.clone()).trigger(button)
        });
        div()
            .flex_none()
            .w(px(RAIL))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .py_3()
            .bg(theme.background)
            .border_r_1()
            .border_color(theme.border)
            .children(buttons)
            .child(
                Tooltip::new("add-company-tip", "New company").trigger(
                    Button::new("add-company", "")
                        .variant(ButtonVariant::Ghost)
                        .icon_only()
                        .leading(icon(PLUS).text_color(theme.muted_foreground)),
                ),
            )
    }

    fn sidebar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let company = self.current_company();
        let project = company.projects.first().cloned().unwrap_or_else(|| "no project".into());
        let subtitle = format!(
            "{project} · {} worktree{}{}",
            company.worktrees.len(),
            if company.worktrees.len() == 1 { "" } else { "s" },
            if company.sample_worktrees { " (sample)" } else { "" }
        );

        let rows = company.worktrees.iter().enumerate().map(|(ix, tree)| self.worktree_row(ix, tree, theme, cx));
        let projects = company.projects.iter().map(|name| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .h(px(28.0))
                .rounded(px(6.0))
                .text_color(theme.muted_foreground)
                .hover(|style| style.bg(brand::panel_raised()))
                .child(icon(FOLDER).size(px(14.0)).text_color(theme.muted_foreground))
                .child(div().truncate().child(name.clone()))
        });

        div()
            .flex_none()
            .w(px(SIDEBAR))
            .h_full()
            .flex()
            .flex_col()
            .bg(brand::panel())
            .border_r_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .pt_4()
                    .pb_3()
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_base().truncate().child(company.name.clone()))
                    .child(div().text_xs().text_color(theme.muted_foreground).truncate().child(subtitle)),
            )
            .child(
                ScrollArea::new("sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .px_2()
                            .pb_3()
                            .child(section_label("Worktrees", theme))
                            .children(rows)
                            .child(your_shell_row(theme))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .px_2()
                                    .h(px(30.0))
                                    .rounded(px(6.0))
                                    .text_color(theme.muted_foreground)
                                    .cursor_pointer()
                                    .hover(|style| style.bg(brand::panel_raised()).text_color(brand::apricot()))
                                    .child(icon(PLUS).size(px(14.0)).text_color(theme.muted_foreground))
                                    .child("New worktree"),
                            )
                            .child(div().h(px(8.0)))
                            .child(section_label("Projects", theme))
                            .children(projects),
                    ),
            )
    }

    fn worktree_row(&self, ix: usize, tree: &WorktreeRow, theme: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let selected = ix == self.worktree;
        let color = status_color(tree.status);
        let fox_initial: String = tree.fox.chars().take(1).collect::<String>().to_uppercase();
        div()
            .id(("worktree", ix))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py(px(6.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .when(selected, |this| this.bg(brand::panel_raised()).border_1().border_color(theme.border))
            .when(!selected, |this| this.border_1().border_color(gpui::transparent_black()))
            .hover(|style| style.bg(brand::panel_raised()))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_worktree(ix);
                cx.notify();
            }))
            // The fox's portrait goes here once foxes have one.
            .child(Avatar::new(fox_initial).size(px(26.0)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(tree.branch.clone()))
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("{} · {} · {}", tree.fox, tree.agent, tree.status.label())),
                    ),
            )
            .child(div().flex_none().size(px(8.0)).rounded_full().bg(color))
    }
}

fn section_label(label: &str, theme: &Theme) -> Div {
    div()
        .px_2()
        .pt_2()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.muted_foreground)
        .child(label.to_uppercase())
}

fn your_shell_row(theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_2()
        .py(px(6.0))
        .rounded(px(6.0))
        .hover(|style| style.bg(brand::panel_raised()))
        .child(
            div()
                .size(px(26.0))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(theme.secondary)
                .child(icon(SQUARE_TERMINAL).size(px(14.0)).text_color(theme.muted_foreground)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(div().font_weight(FontWeight::MEDIUM).child("main"))
                .child(div().text_xs().text_color(theme.muted_foreground).child("your shell")),
        )
}

fn status_color(status: SessionStatus) -> Hsla {
    match status {
        SessionStatus::NeedsYou => brand::fox_orange(),
        SessionStatus::Working => brand::success(),
        SessionStatus::Ready => brand::ready(),
        SessionStatus::Idle => brand::idle(),
    }
}

// Main column: header, session tabs, terminal.
impl Shell {
    fn main(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let company = self.current_company();
        let (title, path) = match company.worktrees.get(self.worktree) {
            Some(tree) => (format!("{}/{}", tree.fox, tree.branch), display_path(&tree.path)),
            None => ("main".to_string(), "your shell".to_string()),
        };
        let header = div()
            .flex_none()
            .h(px(48.0))
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .border_b_1()
            .border_color(theme.border)
            .child(icon(GIT_BRANCH).text_color(brand::fox_orange()))
            .child(div().flex_none().font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().flex_1().min_w_0().truncate().text_xs().text_color(theme.muted_foreground).child(path))
            .child(
                Button::new("ide", "IDE")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .trailing(icon(CHEVRON_DOWN).size(px(14.0)).text_color(theme.foreground)),
            );

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(header)
            .child(self.tab_bar(theme, cx))
            .child(self.terminal(theme))
    }

    fn tab_bar(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let tabs = self.sessions.iter().enumerate().map(|(ix, session)| {
            let selected = ix == self.tab;
            div()
                .id(("session-tab", ix))
                .flex_none()
                .max_w(px(260.0))
                .h_full()
                .flex()
                .items_center()
                .gap_2()
                .pl_3()
                .pr_2()
                .border_r_1()
                .border_color(theme.border)
                .cursor_pointer()
                .when(selected, |this| this.bg(theme.background).border_t_2().border_color(brand::fox_orange()))
                .when(!selected, |this| this.text_color(theme.muted_foreground).hover(|style| style.bg(brand::panel_raised())))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = ix;
                    cx.notify();
                }))
                .child(status_icon(session.status))
                .child(agent_mark(&session.agent, theme))
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if selected { theme.foreground } else { theme.muted_foreground })
                        .child(session.fox.clone().unwrap_or_else(|| "you".into())),
                )
                .child(div().min_w_0().truncate().text_xs().child(session.task.clone()))
                .child(
                    div()
                        .id(("close-tab", ix))
                        .flex_none()
                        .size(px(18.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.0))
                        .hover(|style| style.bg(theme.accent))
                        .child(icon(X).size(px(12.0)).text_color(theme.muted_foreground)),
                )
        });
        div()
            .flex_none()
            .h(px(38.0))
            .flex()
            .items_center()
            .bg(brand::panel())
            .border_b_1()
            .border_color(theme.border)
            .overflow_hidden()
            .child(div().flex_shrink(1.0).min_w_0().h_full().flex().overflow_hidden().children(tabs))
            .child(
                div().flex_none().px_1().child(
                    Button::new("new-session", "")
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .icon_only()
                        .leading(icon(PLUS).size(px(14.0)).text_color(theme.muted_foreground)),
                ),
            )
    }

    fn terminal(&self, theme: &Theme) -> impl IntoElement {
        let lines = match self.sessions.get(self.tab) {
            Some(session) => loomfox_term::sample_transcript(
                session.fox.as_deref().unwrap_or("you"),
                session.agent.label(),
                &session.task,
            ),
            None => vec!["$ ".to_string()],
        };
        let last = lines.len().saturating_sub(1);
        let rendered = lines.into_iter().enumerate().map(|(ix, line)| {
            let color = if line.starts_with('$') {
                brand::apricot()
            } else if line.starts_with('?') {
                brand::fox_orange()
            } else if line.trim_start().starts_with('⎿') {
                theme.muted_foreground
            } else {
                theme.foreground
            };
            div()
                .min_h(px(20.0))
                .text_color(color)
                .child(line)
                .when(ix == last, |this| this.child(div().ml_2().w(px(8.0)).h(px(16.0)).bg(theme.foreground.opacity(0.7))).flex().items_center())
        });
        ScrollArea::new("terminal")
            .flex_1()
            .min_h_0()
            .bg(theme.background)
            .child(
                div()
                    .p_4()
                    .flex()
                    .flex_col()
                    .font_family(self.mono.clone())
                    .text_size(px(13.0))
                    .line_height(px(20.0))
                    .child(
                        div()
                            .mb_3()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("sample output · the live terminal (PTY) is not wired yet"),
                    )
                    .children(rendered),
            )
    }
}

fn status_icon(status: SessionStatus) -> AnyElement {
    let color = status_color(status);
    match status {
        SessionStatus::Ready => icon(CHECK).size(px(13.0)).text_color(color).into_any_element(),
        SessionStatus::Working => div()
            .flex_none()
            .size(px(10.0))
            .rounded_full()
            .border_2()
            .border_color(color)
            .into_any_element(),
        _ => div().flex_none().size(px(8.0)).rounded_full().bg(color).into_any_element(),
    }
}

/// A small mark for the agent CLI: a tinted letter tile until real logos are added.
fn agent_mark(agent: &AgentKind, theme: &Theme) -> Div {
    let (glyph, fg, bg) = match agent {
        AgentKind::Claude => ("✳".to_string(), gpui::rgb(0xd97757).into(), gpui::rgb(0x2a1d18).into()),
        AgentKind::Codex => ("◎".to_string(), theme.foreground, theme.secondary),
        AgentKind::Other(name) => (name.chars().take(1).collect::<String>().to_uppercase(), theme.muted_foreground, theme.secondary),
    };
    let (fg, bg): (Hsla, Hsla) = (fg, bg);
    div()
        .flex_none()
        .size(px(16.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.0))
        .bg(bg)
        .text_color(fg)
        .text_size(px(10.0))
        .font_weight(FontWeight::SEMIBOLD)
        .child(glyph)
}

fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    match std::env::var("HOME") {
        Ok(home) if text.starts_with(&home) => format!("~{}", &text[home.len()..]),
        _ => text,
    }
}

// Right panel: Files, Agents, Source control, Checks.
impl Shell {
    fn right_panel(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let tabs = RIGHT_TABS.iter().enumerate().map(|(ix, (glyph, label))| {
            let selected = ix == self.right_tab;
            Tooltip::new(("right-tab-tip", ix), *label).trigger(
                Button::new(("right-tab", ix), "")
                    .variant(if selected { ButtonVariant::Secondary } else { ButtonVariant::Ghost })
                    .size(ButtonSize::Sm)
                    .icon_only()
                    .leading(icon(glyph).size(px(15.0)).text_color(if selected {
                        brand::fox_orange()
                    } else {
                        theme.muted_foreground
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.right_tab = ix;
                        cx.notify();
                    })),
            )
        })
            .collect::<Vec<_>>();
        let title = RIGHT_TABS[self.right_tab].1;
        let content = if self.right_tab == 0 {
            self.files(theme, cx).into_any_element()
        } else {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .p_6()
                .text_color(theme.muted_foreground)
                .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.foreground).child(title))
                .child(div().text_xs().child("Not built yet."))
                .into_any_element()
        };
        div()
            .flex_none()
            .w(px(RIGHT_PANEL))
            .h_full()
            .flex()
            .flex_col()
            .bg(brand::panel())
            .border_l_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_none()
                    .h(px(40.0))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .children(tabs)
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(theme.muted_foreground).pr_1().child(title)),
            )
            .child(content)
    }

    fn files(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let company = self.current_company();
        let Some(root) = company.path.clone() else {
            return div()
                .p_4()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Sample company: no folder on disk. Create one under ~/loomfox/globes/{account}/companies/.")
                .into_any_element();
        };
        let mut rows = Vec::new();
        self.tree_rows(&root, 0, theme, cx, &mut rows);
        let root_name = root.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        ScrollArea::new("files")
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .py_2()
                    .child(
                        div()
                            .px_3()
                            .pb_1()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(div().flex_1().truncate().child(root_name.to_uppercase()))
                            .child(Badge::new("sample git").variant(BadgeVariant::Outline)),
                    )
                    .children(rows),
            )
            .into_any_element()
    }

    /// Appends one row per entry of `dir`, and the rows of open folders under them. Folders are
    /// listed when drawn, so only open ones touch the disk.
    fn tree_rows(&self, dir: &Path, depth: usize, theme: &Theme, cx: &mut Context<Self>, rows: &mut Vec<AnyElement>) {
        for entry in loomfox_core::list_dir(dir) {
            let open = entry.is_dir && self.expanded.contains(&entry.path);
            let indent = px(12.0 + depth as f32 * 14.0);
            let path = entry.path.clone();
            let (chevron, glyph): (Option<&'static [u8]>, &'static [u8]) = if entry.is_dir {
                (Some(if open { CHEVRON_DOWN } else { CHEVRON_RIGHT }), if open { FOLDER_OPEN } else { FOLDER })
            } else {
                (None, FILE)
            };
            let status = sample_git_status(&entry.name);
            let row = div()
                .id(SharedString::from(entry.path.display().to_string()))
                .flex()
                .items_center()
                .gap_1()
                .h(px(24.0))
                .pl(indent)
                .pr_3()
                .cursor_pointer()
                .hover(|style| style.bg(brand::panel_raised()))
                .child(match chevron {
                    Some(chevron) => icon(chevron).size(px(12.0)).text_color(theme.muted_foreground).into_any_element(),
                    None => div().w(px(12.0)).flex_none().into_any_element(),
                })
                .child(icon(glyph).size(px(14.0)).text_color(if entry.is_dir {
                    brand::apricot()
                } else {
                    theme.muted_foreground
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .ml_1()
                        .text_color(match status {
                            Some((_, color)) => color,
                            None => theme.foreground,
                        })
                        .child(entry.name.clone()),
                )
                .when_some(status, |this, (letter, color)| {
                    this.child(div().flex_none().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(color).child(letter))
                })
                .when(entry.is_dir, |this| {
                    this.on_click(cx.listener(move |this, _, _, cx| {
                        if !this.expanded.remove(&path) {
                            this.expanded.insert(path.clone());
                        }
                        cx.notify();
                    }))
                });
            rows.push(row.into_any_element());
            // A code project's repo can be huge; it opens in the IDE, not here.
            if open && entry.name != "repo" {
                self.tree_rows(&entry.path, depth + 1, theme, cx, rows);
            }
        }
    }

    fn footer(&self, theme: &Theme) -> Div {
        let needs: Vec<String> = self
            .current_company()
            .worktrees
            .iter()
            .filter(|tree| tree.status == SessionStatus::NeedsYou)
            .map(|tree| format!("{} · {}", tree.fox, tree.branch))
            .collect();
        let needs = if needs.is_empty() { "nothing".to_string() } else { needs.join(", ") };
        let foxes = self.current_company().worktrees.len();
        let meter = |id: &'static str, value: f32| div().w(px(44.0)).child(Progress::new(value).id(id));
        let label = |text: &str| div().flex_none().text_color(theme.muted_foreground).child(text.to_string());
        div()
            .flex_none()
            .h(px(FOOTER))
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .text_xs()
            .bg(brand::panel())
            .border_t_1()
            .border_color(theme.border)
            .child(div().flex_none().font_weight(FontWeight::MEDIUM).child("Plans"))
            .child(label("Claude 23%"))
            .child(meter("meter-claude", 23.0))
            .child(label("Codex 2%"))
            .child(meter("meter-codex", 2.0))
            .child(div().h(px(14.0)).child(Separator::vertical()))
            .child(label("den-labs 13.1M / 40M this week"))
            .child(meter("meter-tokens", 32.75))
            .child(div().h(px(14.0)).child(Separator::vertical()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .gap_1()
                    .overflow_hidden()
                    .child(div().flex_none().text_color(theme.muted_foreground).child("Needs a look:"))
                    .child(div().min_w_0().truncate().text_color(brand::fox_orange()).child(needs)),
            )
            .child(
                Button::new("all-foxes", format!("All {foxes} foxes"))
                    .variant(ButtonVariant::Ghost)
                    .size(ButtonSize::Xs)
                    .trailing(icon(CHEVRON_DOWN).size(px(12.0)).text_color(theme.foreground)),
            )
    }
}

/// Placeholder git letters for the Files tree until git status is read.
fn sample_git_status(name: &str) -> Option<(&'static str, Hsla)> {
    match name {
        "company.toml" | "MEMORY.md" => Some(("M", brand::apricot())),
        "problem-statement.md" => Some(("A", brand::success())),
        _ => None,
    }
}
