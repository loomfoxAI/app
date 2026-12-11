//! Settings › Notifications and what it governs, after Orca's `NotificationsPane`: system
//! notifications when an agent needs input, finishes or fails and when a tab rings its bell,
//! the Dock's unread count, and worktrees muted from their row's menu. Posting goes through
//! [`crate::platform`], which does nothing off macOS.

use std::path::Path;

use gpui::{AnyElement, App, Context, EntityId, FontWeight, div, prelude::*};

use crate::activity::{Notice, should_notify};
use crate::shell::Shell;
use crate::shell::organisms::storage::switch_row;
use crate::tokens::brand;
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonVariant};
use crate::ui_state::NotificationSettings;

impl Shell {
    pub(in crate::shell) fn notification_settings(&self) -> &NotificationSettings {
        &self.projects.state.notifications
    }

    pub(in crate::shell) fn change_notifications(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut NotificationSettings)) {
        change(&mut self.projects.state.notifications);
        self.projects.state.save();
        cx.notify();
    }

    pub(in crate::shell) fn is_muted(&self, path: &Path) -> bool {
        self.projects.state.muted.contains(&path.to_string_lossy().to_string())
    }

    /// Mute Notifications / Unmute Notifications on a worktree's row.
    pub(in crate::shell) fn toggle_mute(&mut self, path: &Path, cx: &mut Context<Self>) {
        let key = path.to_string_lossy().to_string();
        if !self.projects.state.muted.remove(&key) {
            self.projects.state.muted.insert(key);
        }
        self.projects.state.save();
        cx.notify();
    }

    /// Whether tab `id` is the one on screen: Code showing, the window in front, and the tab
    /// active in the selected worktree. Orca asks this of the worktree; Loomfox of the tab.
    pub(in crate::shell) fn looked_at(&self, id: EntityId, cx: &App) -> bool {
        let shown = self.mode == crate::shell::CODE_MODE && !self.agent_settings.open && cx.active_window().is_some();
        shown && self.active_tab().and_then(|tab| tab.terminal()).is_some_and(|view| view.entity_id() == id)
    }

    /// Posts `notice` for the tab `id` in worktree `path`, unless settings, a mute or focus
    /// say not to.
    pub(in crate::shell) fn post_notice(&self, notice: Notice, tag: &str, body: &str, path: &Path, id: EntityId, cx: &App) {
        if should_notify(self.notification_settings(), notice, self.is_muted(path), self.looked_at(id, cx)) {
            crate::platform::notify(cx, tag, notice.title(), body);
        }
    }

    /// Settings › Notifications: Orca's toggles, each child greyed while notifications are off.
    pub(in crate::shell) fn notifications_page(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let settings = self.notification_settings().clone();
        let on = settings.enabled;
        let row = |id: &'static str, value: bool, title: &str, line: &str, set: fn(&mut NotificationSettings, bool), cx: &mut Context<Self>| {
            let element = switch_row(
                id,
                value,
                title,
                line,
                None,
                theme,
                cx.listener(move |this, value: &bool, _, cx| {
                    let value = *value;
                    this.change_notifications(cx, |settings| set(settings, value));
                }),
            );
            div().when(!on, |this| this.opacity(0.5)).child(element).into_any_element()
        };
        let card = |rows: Vec<AnyElement>| {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .px_5()
                .py_4()
                .rounded_lg()
                .border_1()
                .border_color(theme.border)
                .bg(brand::panel_raised())
                .children(rows)
        };
        let enable = switch_row(
            "notify-enabled",
            on,
            "Enable notifications",
            "Native system notifications for background events.",
            None,
            theme,
            cx.listener(|this, value: &bool, _, cx| {
                let value = *value;
                this.change_notifications(cx, |settings| settings.enabled = value);
            }),
        );
        let events = vec![
            row(
                "notify-complete",
                settings.task_complete,
                "Agent task complete",
                "A coding agent finishes its turn, or ends with an error (with its exit code when known).",
                |settings, value| settings.task_complete = value,
                cx,
            ),
            row(
                "notify-needs-input",
                settings.needs_input,
                "Agent needs input",
                "A coding agent asks for permission or has a question.",
                |settings, value| settings.needs_input = value,
                cx,
            ),
            row(
                "notify-bell",
                settings.terminal_bell,
                "Terminal bell",
                "A background terminal emits a bell character.",
                |settings, value| settings.terminal_bell = value,
                cx,
            ),
        ];
        let behaviour = vec![
            row(
                "notify-dnd",
                settings.do_not_disturb,
                "Do Not Disturb",
                "Hold every notification until you turn this off. The Loomfox icon in the menu bar has it too.",
                |settings, value| settings.do_not_disturb = value,
                cx,
            ),
            row(
                "notify-dock",
                settings.dock_badge,
                "Unread count on Dock icon",
                "Show how many worktrees have unread activity on the Dock icon. Off by default.",
                |settings, value| settings.dock_badge = value,
                cx,
            ),
            row(
                "notify-focused",
                settings.suppress_focused,
                "Suppress while focused",
                "Skip notifications for the tab you are looking at while Loomfox is in front.",
                |settings, value| settings.suppress_focused = value,
                cx,
            ),
        ];
        let test = div()
            .flex()
            .items_center()
            .gap_3()
            .child(crate::shell::pages::onboarding::probed(
                "notify-test",
                Button::new("notify-test", "Send test notification")
                    .variant(ButtonVariant::Outline)
                    .disabled(!on)
                    .on_click(cx.listener(|_, _, _, cx| {
                        crate::platform::notify(cx, "loomfox-test", Notice::Test.title(), "Agents that need you, finish or fail show up like this.");
                    })),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Mute a worktree from its row's menu. Notifications need the installed app; macOS asks once."),
            );
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(card(vec![enable]))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("Notify me when"))
                    .child(card(events)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child("Behaviour"))
                    .child(card(behaviour)),
            )
            .child(test)
            .into_any_element()
    }
}
