//! A workflow's approval shows what the run changed: "3 files changed · +24 −7" and Review
//! changes, which opens the run task's diff in Code; or "No changes in this run".

use gpui::{AnyElement, Context, div, prelude::*};
use loomfox_core::approval::Approval;
use loomfox_core::git::FileDiff;

use crate::shell::Shell;
use crate::shell::pages::onboarding::probed;
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};

/// What a run's task changed, as the approval shows it.
#[derive(Clone, Debug)]
pub(in crate::shell) enum Review {
    Loading,
    /// Files changed, lines added and removed, and the task's folder (for the diff).
    Ready { files: usize, added: usize, removed: usize, dir: std::path::PathBuf },
    Failed(String),
}

/// Lines added and removed across `files`' unified diffs.
pub(in crate::shell) fn line_counts(files: &[FileDiff]) -> (usize, usize) {
    let mut counts = (0, 0);
    for line in files.iter().flat_map(|file| file.text.lines()) {
        if line.starts_with('+') && !line.starts_with("+++") {
            counts.0 += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            counts.1 += 1;
        }
    }
    counts
}

/// "3 files changed · +24 −7".
pub(in crate::shell) fn summary(files: usize, added: usize, removed: usize) -> String {
    let noun = if files == 1 { "file" } else { "files" };
    format!("{files} {noun} changed · +{added} −{removed}")
}

impl Shell {
    /// Works out what approval `n`'s run changed, off the UI thread (only a workflow's approval
    /// with a task).
    pub(in crate::shell) fn load_review(&mut self, n: u32, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let Some(item) = company.home.approvals.iter().find(|item| item.n == n) else { return };
        let (Some(_), Some(project), Some(key)) = (&item.workflow, item.project.clone(), item.task.clone()) else {
            self.co.review = None;
            return;
        };
        let path = company.path.clone();
        self.co.review = Some((n, Review::Loading));
        let job = cx.background_executor().spawn(async move {
            let view = loomfox_core::Company::open(&path).ok_or("The company can't be read.")?;
            let home = view.projects().into_iter().find(|candidate| candidate.id == project).ok_or_else(|| format!("There is no project {project}."))?;
            let task = loomfox_core::orchestrate::find_task(&home, &[], &key)?;
            let files = loomfox_core::task::diff(&home, &task)?;
            let (added, removed) = line_counts(&files);
            Ok::<_, String>(Review::Ready { files: files.len(), added, removed, dir: task.dir })
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            let _ = this.update(cx, |this, cx| {
                if this.co.review.as_ref().is_some_and(|(at, _)| *at == n) {
                    this.co.review = Some((n, result.unwrap_or_else(Review::Failed)));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The approval's changes line and Review changes, for a workflow's approval with a task.
    pub(in crate::shell) fn review_line(&self, item: &Approval, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        item.workflow.as_ref()?;
        item.task.as_ref()?;
        let review = self.co.review.as_ref().filter(|(n, _)| *n == item.n).map(|(_, review)| review.clone()).unwrap_or(Review::Loading);
        let line = |text: String| probed("approval-review-summary", div().text_sm().text_color(theme.muted_foreground).child(text));
        let row = div().flex().items_center().gap_3();
        Some(
            match review {
                Review::Loading => row.child(line("Checking what changed…".into())),
                Review::Failed(why) => row.child(line(format!("Couldn't read the changes: {}", why.trim_end_matches('.')))),
                Review::Ready { files: 0, .. } => row.child(line("No changes in this run".into())),
                Review::Ready { files, added, removed, dir } => row
                    .child(probed(
                        "approval-review",
                        Button::new("approval-review", "Review changes").variant(ButtonVariant::Outline).size(ButtonSize::Sm).on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.mode = crate::shell::CODE_MODE;
                                this.select_worktree(Some(dir.clone()), window, cx);
                                this.review_changes(dir.clone(), window, cx);
                                cx.notify();
                            },
                        )),
                    ))
                    .child(line(summary(files, added, removed))),
            }
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_counts_added_and_removed_lines_not_file_headers() {
        let file = FileDiff { path: "a.css".into(), text: "diff --git a/a.css b/a.css\n--- a/a.css\n+++ b/a.css\n@@ -1,2 +1,3 @@\n-old\n+new\n+more\n same\n".into() };
        assert_eq!(line_counts(&[file]), (2, 1));
        assert_eq!(summary(3, 24, 7), "3 files changed · +24 −7");
        assert_eq!(summary(1, 1, 0), "1 file changed · +1 −0");
    }
}
