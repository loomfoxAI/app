//! The ▷ at the right of each tab strip: the project's quick commands (Orca's). The play side
//! runs the last one run here again; the chevron opens a menu to run, search, add, edit or
//! remove them. They are kept in the project folder's `commands.toml` (see [`crate::commands`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use gpui::{AnyElement, Context, Entity, Subscription, Window, div, prelude::*, px};

use super::Shell;
use crate::brand;
use crate::commands::{self, Command};
use crate::icons::{CHEVRON_DOWN, COPY, PENCIL, PLAY, PLUS, TRASH_2, icon};
use crate::panes::PaneId;
use crate::terminal_view::Launch;
use crate::theme::Theme;
use crate::ui::button::{Button, ButtonVariant};
use crate::ui::checkbox::Checkbox;
use crate::ui::dialog::Dialog;
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::popover::{Align, Popover, Side};
use crate::ui::tooltip::Tooltip;

/// What a row action does when clicked.
type ClickHandler = Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>;

/// The menu shows a search field from this many commands on, as Orca's.
const SEARCH_FROM: usize = 2;

pub(super) struct CommandsUi {
    /// The pane whose menu is open.
    pub open: Option<PaneId>,
    query: Entity<TextInput>,
    /// Each project folder's commands, read when first needed and again when the menu opens.
    cache: RefCell<HashMap<PathBuf, Vec<Command>>>,
    /// The label of the command last run, by project folder.
    last: HashMap<PathBuf, String>,
    pub form: CommandForm,
    _query_events: Subscription,
}

pub(super) struct CommandForm {
    pub open: bool,
    /// The command being edited, else a new one.
    editing: Option<usize>,
    project: PathBuf,
    label: Entity<TextInput>,
    command: Entity<TextInput>,
    enter: bool,
    error: Option<String>,
}

impl CommandsUi {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let query = cx.new(|cx| TextInput::new(cx).placeholder("Search quick commands..."));
        let query_events = cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if let InputEvent::Change(_) = event {
                cx.notify();
            }
        });
        Self {
            open: None,
            query,
            cache: RefCell::default(),
            last: HashMap::new(),
            form: CommandForm {
                open: false,
                editing: None,
                project: PathBuf::new(),
                label: cx.new(|cx| TextInput::new(cx).placeholder("Start dev server")),
                command: cx.new(|cx| TextInput::new(cx).placeholder("npm run dev").multi_line(3)),
                enter: true,
                error: None,
            },
            _query_events: query_events,
        }
    }

    fn commands(&self, project: &std::path::Path) -> Vec<Command> {
        self.cache.borrow_mut().entry(project.to_path_buf()).or_insert_with(|| commands::load(project)).clone()
    }
}

impl Shell {
    /// The selected row's project folder, where its `commands.toml` is.
    fn command_project(&self) -> Option<PathBuf> {
        let row = self.selected_row()?;
        Some(self.project_of(row)?.path.clone())
    }

    /// The project's quick commands, for the pane menu too.
    pub(super) fn quick_commands(&self) -> Vec<Command> {
        self.command_project().map(|project| self.commands.commands(&project)).unwrap_or_default()
    }

    /// Runs `command` in a new terminal tab in pane `pane`, titled with its label.
    pub(super) fn run_quick(&mut self, pane: PaneId, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(project) = self.command_project() {
            self.commands.last.insert(project, command.label.clone());
        }
        self.commands.open = None;
        self.focus_pane(pane, cx);
        self.new_tab(Launch::Shell, window, cx);
        let Some(tab) = self.layout_mut().and_then(|layout| layout.focused_mut().active_tab_mut()) else { return };
        tab.name = Some(command.label.clone());
        if let Some(view) = tab.terminal() {
            view.read(cx).type_text(&command.input());
        }
        cx.notify();
    }

    fn open_commands(&mut self, pane: Option<PaneId>, window: &mut Window, cx: &mut Context<Self>) {
        self.commands.open = pane;
        if pane.is_some() {
            // Edited elsewhere, maybe: read it again.
            if let Some(project) = self.command_project() {
                self.commands.cache.borrow_mut().remove(&project);
            }
            self.commands.query.update(cx, |input, cx| input.set_text("", window, cx));
        }
        cx.notify();
    }

    fn open_command_form(&mut self, editing: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.command_project() else { return };
        let existing = editing.and_then(|ix| self.commands.commands(&project).get(ix).cloned());
        let (label, command, enter) = match &existing {
            Some(existing) => (existing.label.clone(), existing.command.clone(), existing.enter),
            None => (String::new(), String::new(), true),
        };
        self.commands.open = None;
        let form = &mut self.commands.form;
        form.open = true;
        form.editing = existing.map(|_| editing.unwrap_or_default());
        form.project = project;
        form.enter = enter;
        form.error = None;
        form.label.update(cx, |input, cx| input.set_text(label, window, cx));
        form.command.update(cx, |input, cx| input.set_text(command, window, cx));
        let handle = gpui::Focusable::focus_handle(form.label.read(cx), cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    fn save_command_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = &self.commands.form;
        let command = form.command.read(cx).text().trim().to_string();
        let label = form.label.read(cx).text().trim().to_string();
        if command.is_empty() {
            self.commands.form.error = Some("Type the command to run.".into());
            cx.notify();
            return;
        }
        // Without a label, the command's first line names it.
        let label = if label.is_empty() { command.lines().next().unwrap_or_default().to_string() } else { label };
        let project = form.project.clone();
        let mut list = commands::load(&project);
        let new = Command { label, command, enter: form.enter };
        match form.editing.filter(|ix| *ix < list.len()) {
            Some(ix) => list[ix] = new,
            None => list.push(new),
        }
        if let Err(error) = commands::save(&project, &list) {
            self.commands.form.error = Some(format!("Couldn't save {}: {error}", commands::FILE));
            cx.notify();
            return;
        }
        self.commands.cache.borrow_mut().insert(project, list);
        self.commands.form.open = false;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn remove_command(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(project) = self.command_project() else { return };
        let mut list = commands::load(&project);
        if ix >= list.len() {
            return;
        }
        let removed = list.remove(ix);
        if commands::save(&project, &list).is_ok() {
            if self.commands.last.get(&project) == Some(&removed.label) {
                self.commands.last.remove(&project);
            }
            self.commands.cache.borrow_mut().insert(project, list);
        }
        cx.notify();
    }

    /// The strip's ▷ split button: run the last command again, or pick one.
    pub(super) fn commands_button(&self, pane: PaneId, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(project) = self.command_project() else { return div().into_any_element() };
        let list = self.commands.commands(&project);
        let last =
            self.commands.last.get(&project).and_then(|label| list.iter().find(|command| &command.label == label));
        let open = self.commands.open == Some(pane);
        let run_label = last.map(|command| command.label.clone()).unwrap_or_else(|| "Run".into());
        let last = last.cloned();
        let play = div()
            .id(("qc-play", pane as usize))
            .h(px(24.0))
            .max_w(px(160.0))
            .pl_2()
            .pr_1()
            .flex()
            .items_center()
            .gap_1p5()
            .rounded_l(px(6.0))
            .cursor_pointer()
            .text_xs()
            .text_color(theme.muted_foreground)
            .hover(|style| style.bg(brand::panel_raised()))
            .child(icon(PLAY).size(px(12.0)).flex_none().text_color(theme.muted_foreground))
            .child(div().truncate().child(run_label))
            .on_click(cx.listener(move |this, _, window, cx| match &last {
                Some(command) => this.run_quick(pane, command.clone(), window, cx),
                None => this.open_commands(Some(pane), window, cx),
            }));
        let chevron = div()
            .id(("qc-more", pane as usize))
            .h(px(24.0))
            .w(px(18.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_r(px(6.0))
            .cursor_pointer()
            .text_color(theme.muted_foreground)
            .hover(|style| style.bg(brand::panel_raised()))
            .child(icon(CHEVRON_DOWN).size(px(12.0)).text_color(theme.muted_foreground));
        let menu = Popover::new(("qc-menu", pane as usize), open)
            .side(Side::Bottom)
            .align(Align::End)
            .width(px(420.0))
            .padded(false)
            .on_open_change(
                cx.listener(move |this, open: &bool, window, cx| this.open_commands(open.then_some(pane), window, cx)),
            )
            .trigger(
                div()
                    .on_children_prepainted(move |bounds, _, _| {
                        if let Some(bounds) = bounds.first() {
                            crate::probe::record(format!("qc-more-{pane}"), *bounds);
                        }
                    })
                    .child(chevron),
            )
            .when(open, |this| this.child(self.commands_list(pane, &list, theme, cx)));
        div()
            .flex_none()
            .flex()
            .items_center()
            .mr_1()
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(bounds) = bounds.first() {
                    crate::probe::record(format!("qc-play-{pane}"), *bounds);
                }
            })
            .child(Tooltip::new(("qc-play-tip", pane as usize), "Run quick command").trigger(play))
            .child(menu)
            .into_any_element()
    }

    fn commands_list(&self, pane: PaneId, list: &[Command], theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let query = self.commands.query.read(cx).text().to_string();
        let shown: Vec<(usize, &Command)> =
            list.iter().enumerate().filter(|(_, command)| command.matches(&query)).collect();
        let empty = if list.is_empty() { "No commands yet" } else { "No commands match" };
        let action = |name: &'static str,
                      ix: usize,
                      glyph: &'static [u8],
                      tip: &'static str,
                      theme: &Theme,
                      handler: ClickHandler| {
            Tooltip::new((name, ix), tip).trigger(
                div()
                    .id((name, ix))
                    .size(px(22.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.0))
                    .text_color(theme.muted_foreground)
                    .hover(|style| style.bg(theme.accent))
                    .on_click(handler)
                    .child(icon(glyph).size(px(13.0)).text_color(theme.muted_foreground)),
            )
        };
        let rows = shown.into_iter().map(|(ix, command)| {
            let group = format!("qc-row-{ix}");
            let run = command.clone();
            let copy = command.command.clone();
            div()
                .id(("qc-row", ix))
                .group(group.clone())
                .mx_1()
                .px_2()
                .py_1p5()
                .flex()
                .items_center()
                .gap_3()
                .rounded(px(6.0))
                .cursor_pointer()
                .hover(|style| style.bg(theme.accent))
                .on_click(cx.listener(move |this, _, window, cx| this.run_quick(pane, run.clone(), window, cx)))
                .child(icon(PLAY).size(px(12.0)).flex_none().text_color(theme.muted_foreground))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_sm().truncate().child(command.label.clone()))
                        .child(
                            div()
                                .text_xs()
                                .font_family(crate::fonts::mono(cx))
                                .text_color(theme.muted_foreground)
                                .truncate()
                                .child(command.command.lines().collect::<Vec<_>>().join("; ")),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .gap_0p5()
                        .opacity(0.0)
                        .group_hover(group, |style| style.opacity(1.0))
                        .on_children_prepainted(move |bounds, _, _| {
                            crate::probe::record_all(&format!("qc-action-{ix}-"), &bounds)
                        })
                        .child(action(
                            "qc-copy",
                            ix,
                            COPY,
                            "Copy command",
                            theme,
                            Box::new(cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.clone()));
                            })),
                        ))
                        .child(action(
                            "qc-edit",
                            ix,
                            PENCIL,
                            "Edit",
                            theme,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.open_command_form(Some(ix), window, cx);
                            })),
                        ))
                        .child(action(
                            "qc-remove",
                            ix,
                            TRASH_2,
                            "Remove",
                            theme,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.remove_command(ix, cx);
                            })),
                        )),
                )
        });
        let rows: Vec<_> = rows.collect();
        div()
            .py_1()
            .flex()
            .flex_col()
            .when(list.len() >= SEARCH_FROM, |this| {
                this.child(
                    div()
                        .px_2()
                        .pb_1()
                        .mb_1()
                        .border_b_1()
                        .border_color(theme.border)
                        .child(self.commands.query.clone()),
                )
            })
            .when(rows.is_empty(), |this| {
                this.child(div().px_3().py_3().text_sm().text_color(theme.muted_foreground).child(empty))
            })
            .child(
                div()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("qc-row-", &bounds))
                    .flex()
                    .flex_col()
                    .children(rows),
            )
            .child(div().my_1().h(px(1.0)).bg(theme.border))
            .child(
                div()
                    .on_children_prepainted(|bounds, _, _| {
                        if let Some(bounds) = bounds.first() {
                            crate::probe::record("qc-add", *bounds);
                        }
                    })
                    .child(
                        div()
                            .id("qc-add")
                            .mx_1()
                            .px_2()
                            .py_1p5()
                            .flex()
                            .items_center()
                            .gap_3()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .text_sm()
                            .hover(|style| style.bg(theme.accent))
                            .child(icon(PLUS).size(px(12.0)).text_color(theme.muted_foreground))
                            .child("Add command…")
                            .on_click(cx.listener(|this, _, window, cx| this.open_command_form(None, window, cx))),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn command_dialog(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let form = &self.commands.form;
        let footer = div()
            .flex()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("qc-footer-", &bounds))
            .child(Button::new("qc-cancel", "Cancel").variant(ButtonVariant::Outline).on_click(cx.listener(
                |this, _, _, cx| {
                    this.commands.form.open = false;
                    cx.notify();
                },
            )))
            .child(
                Button::new("qc-save", "Save")
                    .on_click(cx.listener(|this, _, window, cx| this.save_command_form(window, cx))),
            );
        let field = |label: &'static str, input: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .child(div().text_sm().font_weight(gpui::FontWeight::MEDIUM).child(label))
                .child(input)
        };
        Dialog::new("quick-command", form.open)
            .width(px(440.0))
            .title(if form.editing.is_some() { "Edit Quick Command" } else { "Add Quick Command" })
            .description(format!("Saved for everyone on this project in {}.", commands::FILE))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.commands.form.open = false;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .on_children_prepainted(|bounds, _, _| crate::probe::record_all("qc-field-", &bounds))
                    .child(field("Label", form.label.clone().into_any_element()))
                    .child(field("Command", form.command.clone().into_any_element()))
                    .child(Checkbox::new("qc-enter", form.enter).label("Append Enter — run immediately").on_toggle(
                        cx.listener(|this, on: &bool, _, cx| {
                            this.commands.form.enter = *on;
                            cx.notify();
                        }),
                    ))
                    .when_some(form.error.clone(), |this, error| {
                        this.child(div().text_sm().text_color(theme.destructive).child(error))
                    }),
            )
            .footer(footer)
            .into_any_element()
    }
}
