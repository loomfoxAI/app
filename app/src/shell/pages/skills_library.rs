//! Companies › Skills: the company's skill library. The table lists the company's and the globe's
//! skills with where each came from, its version and any update, the workers that have it and its
//! level; a skill's page shows its files, its SKILL.md, its source and a switch per worker; Add
//! skill installs one from skills.sh, clones a git URL or copies a folder. The data is
//! `loomfox_core::skill_library`.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, Context, Div, Entity, Focusable, FontWeight, PathPromptOptions, Subscription,
    Window, div, prelude::*, px,
};
use loomfox_core::Level;
use loomfox_core::skill_library::{self, Found, LibrarySkill, SkillFile, Source, Update};
use loomfox_core::skills;

use crate::data::{CompanyView, FoxView};
use crate::shell::Shell;
use crate::shell::molecules::foxes::fox_badge;
use crate::shell::pages::onboarding::probed;
use crate::shell::templates::companies::{Page, page_scroll, probed_wide};
use crate::tokens::brand;
use crate::tokens::fonts;
use crate::tokens::icons::{
    ARROW_UP, BOX, BUILDING_2, CHECK, CHEVRON_RIGHT, FILE, FILE_TEXT, FOLDER, GITHUB, GLOBE, PLUS,
    REFRESH_CCW, SEARCH, icon,
};
use crate::tokens::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::dialog::Dialog;
use crate::ui::input::{InputEvent, TextInput};
use crate::ui::switch::Switch;
use crate::ui::tabs::Tabs;

/// The table's source filter.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::shell) enum SourceFilter {
    #[default]
    All,
    SkillsSh,
    Git,
    Local,
}

impl SourceFilter {
    const ALL: [SourceFilter; 4] = [
        SourceFilter::All,
        SourceFilter::SkillsSh,
        SourceFilter::Git,
        SourceFilter::Local,
    ];

    fn label(self) -> &'static str {
        match self {
            SourceFilter::All => "All",
            SourceFilter::SkillsSh => "skills.sh",
            SourceFilter::Git => "GitHub",
            SourceFilter::Local => "Local",
        }
    }

    fn admits(self, source: &Source) -> bool {
        match self {
            SourceFilter::All => true,
            SourceFilter::SkillsSh => matches!(source, Source::SkillsSh { .. }),
            SourceFilter::Git => matches!(source, Source::Git { .. }),
            SourceFilter::Local => matches!(source, Source::Local),
        }
    }
}

/// The Skills pages' state.
pub(in crate::shell) struct SkillsUi {
    pub search: Entity<TextInput>,
    pub source: SourceFilter,
    pub level: Option<Level>,
    /// Check for updates' answers, by skill folder.
    pub checks: HashMap<PathBuf, Result<Option<Update>, String>>,
    pub checking: bool,
    pub updating: HashSet<PathBuf>,
    pub error: Option<String>,
    /// The skill page's open file (relative to the skill), shown as source instead of rendered.
    pub file: Option<String>,
    pub source_view: bool,
    /// The skill Remove asks about.
    pub remove: Option<String>,
    pub add: Option<AddForm>,
    /// What the skill page last read from disk, so a frame doesn't read it again.
    files: RefCell<Option<(PathBuf, Vec<SkillFile>)>>,
    text: RefCell<Option<(PathBuf, Option<String>)>>,
}

impl SkillsUi {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            search: cx
                .new(|cx| TextInput::new(cx).placeholder("Search skills by name or what they do")),
            source: SourceFilter::All,
            level: None,
            checks: HashMap::new(),
            checking: false,
            updating: HashSet::new(),
            error: None,
            file: None,
            source_view: false,
            remove: None,
            add: None,
            files: RefCell::new(None),
            text: RefCell::new(None),
        }
    }

    fn forget_reads(&self) {
        self.files.replace(None);
        self.text.replace(None);
    }
}

/// The Add skill dialog: a skills.sh search, a git URL or a folder, and who gets it.
pub(in crate::shell) struct AddForm {
    pub tab: usize,
    pub query: Entity<TextInput>,
    pub url: Entity<TextInput>,
    pub folder: Option<PathBuf>,
    pub results: Option<Vec<Found>>,
    pub searching: bool,
    pub pick: Option<usize>,
    /// The workers that get it, by id.
    pub give: BTreeSet<String>,
    pub busy: bool,
    pub error: Option<String>,
    _subscriptions: Vec<Subscription>,
}

const SKILLS_SH: usize = 0;
const GIT_URL: usize = 1;

fn source_icon(source: &Source) -> &'static [u8] {
    match source {
        Source::SkillsSh { .. } => BOX,
        Source::Git { .. } => GITHUB,
        Source::Local => FOLDER,
    }
}

fn level_icon(level: Level) -> &'static [u8] {
    if level == Level::Globe {
        GLOBE
    } else {
        BUILDING_2
    }
}

fn level_label(level: Level) -> &'static str {
    match level {
        Level::Fox => "Bot",
        Level::Company => "Company",
        Level::Globe => "Globe",
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// `path` with the home folder as `~`.
fn short_path(path: &Path) -> String {
    let text = path.display().to_string();
    match loomfox_core::platform::home().map(PathBuf::from) {
        Some(home) if !home.as_os_str().is_empty() && path.starts_with(&home) => {
            format!("~{}", &text[home.display().to_string().len()..])
        }
        _ => text,
    }
}

/// The workers that get `skill` from its level (not those with their own of that name, nor those
/// that turned it off).
fn users<'a>(company: &'a CompanyView, skill: &LibrarySkill) -> Vec<&'a FoxView> {
    company
        .profiles
        .iter()
        .filter(|fox| {
            fox.skills
                .iter()
                .any(|(name, level)| name == &skill.name && *level == skill.level)
        })
        .collect()
}

fn own_copy(fox: &FoxView, name: &str) -> bool {
    fox.skills
        .iter()
        .any(|(skill, level)| skill == name && *level == Level::Fox)
}

/// The skills the table lists: Loomfox's own are every worker's and are left out.
fn listed(company: &CompanyView) -> impl Iterator<Item = &LibrarySkill> {
    company
        .library
        .iter()
        .filter(|skill| !loomfox_core::agent_skill::is_bundled(&skill.name))
}

/// What an update brings, in a few words, for the table and the skill page.
fn update_short(update: &Update) -> String {
    match update {
        Update::Changed {
            version: Some(version),
        } => format!("{version} available"),
        Update::Changed { version: None } => "update available".into(),
        Update::Behind { commits, .. } => {
            format!("{} behind", plural(*commits, "commit", "commits"))
        }
    }
}

fn update_sentence(name: &str, update: &Update) -> String {
    match update {
        Update::Changed {
            version: Some(version),
        } => format!("{name} {version} is available."),
        Update::Changed { version: None } => format!("{name} has changed in its repository."),
        Update::Behind { commits, version } => format!(
            "{name} is {} behind its repository{}.",
            plural(*commits, "commit", "commits"),
            version
                .as_ref()
                .map(|version| format!(" ({version})"))
                .unwrap_or_default()
        ),
    }
}

/// What the Version column shows: the version, else the commit, else when it was last edited.
fn version_text(skill: &LibrarySkill) -> String {
    if let Some(version) = &skill.version {
        return version.clone();
    }
    if let Some(commit) = &skill.commit {
        return commit.chars().take(7).collect();
    }
    if let Source::SkillsSh { commit, .. } = &skill.source
        && !commit.is_empty()
    {
        return commit.chars().take(7).collect();
    }
    match skill.edited {
        Some(at) => format!(
            "edited {}",
            loomfox_core::time::ago(at, loomfox_core::time::now_secs())
        ),
        None => "—".into(),
    }
}

/// The second line of the Source column: the source's key, or the folder within the level.
fn source_detail(skill: &LibrarySkill) -> String {
    if let Some(key) = skill.key() {
        return key;
    }
    if matches!(skill.source, Source::Git { .. }) {
        return "no remote".into();
    }
    let file = skill
        .entry
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    if skill.level == Level::Globe {
        format!("globe/skills/{file}")
    } else {
        format!("skills/{file}")
    }
}

/// The name a git URL or a folder gives the skill it adds.
fn name_from(text: &str) -> String {
    text.trim()
        .trim_end_matches('/')
        .trim_end_matches(".git")
        .rsplit(['/', ':'])
        .next()
        .unwrap_or("")
        .to_string()
}

fn mono_xs(text: impl Into<String>, theme: &Theme, cx: &gpui::App) -> Div {
    div()
        .text_xs()
        .font_family(fonts::mono(cx))
        .text_color(theme.muted_foreground)
        .child(text.into())
}

impl Shell {
    /// A row of chips, one of them picked, like the design's segmented filters. `pick` gets the
    /// clicked chip's index.
    fn skill_chips(
        &self,
        id: &'static str,
        items: Vec<(Option<&'static [u8]>, String, bool)>,
        pick: fn(&mut Shell, usize),
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let accent = theme.accent;
        let chips =
            items
                .into_iter()
                .enumerate()
                .map(|(ix, (glyph, label, on))| {
                    probed(
                        format!("{id}-{ix}"),
                        div()
                            .id((id, ix))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_2p5()
                            .py_1()
                            .rounded_sm()
                            .text_xs()
                            .cursor_pointer()
                            .when(on, |this| this.bg(accent))
                            .when(!on, |this| {
                                this.hover(move |style| style.bg(accent.opacity(0.5)))
                            })
                            .children(glyph.map(|glyph| {
                                icon(glyph).size(px(12.0)).text_color(theme.foreground)
                            }))
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                pick(this, ix);
                                cx.notify();
                            })),
                    )
                });
        let chips: Vec<AnyElement> = chips.collect();
        div()
            .flex()
            .flex_none()
            .gap_0p5()
            .p_0p5()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .children(chips)
            .into_any_element()
    }

    /// Opens a skill's page (Companies › Skills › name).
    pub(in crate::shell) fn open_skill(&mut self, name: String, cx: &mut Context<Self>) {
        self.skl.file = None;
        self.skl.source_view = false;
        self.skl.error = None;
        self.skl.forget_reads();
        self.go(Page::Skill(name), cx);
    }

    /// Check for updates: asks each skills.sh and git skill's source, all at once.
    pub(in crate::shell) fn check_skill_updates(&mut self, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else {
            return;
        };
        let skills: Vec<LibrarySkill> = listed(company)
            .filter(|skill| skill.source != Source::Local)
            .cloned()
            .collect();
        self.skl.error = None;
        if skills.is_empty() {
            self.skl.error = Some("These skills are all local: there is nowhere to check.".into());
            cx.notify();
            return;
        }
        self.skl.checking = true;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            std::thread::scope(|scope| {
                let checks: Vec<_> = skills
                    .iter()
                    .map(|skill| {
                        scope.spawn(move || (skill.folder.clone(), skill_library::check(skill)))
                    })
                    .collect();
                checks
                    .into_iter()
                    .filter_map(|check| check.join().ok())
                    .collect::<Vec<_>>()
            })
        });
        cx.spawn(async move |this, cx| {
            let checks = task.await;
            let _ = this.update(cx, |this, cx| {
                this.skl.checking = false;
                this.skl.checks.extend(checks);
                cx.notify();
            });
        })
        .detach();
    }

    /// Update: installs the skills at `folders` again from where they came from.
    fn update_skills(&mut self, folders: Vec<PathBuf>, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else {
            return;
        };
        let Some(home) = skills::home() else {
            self.skl.error = Some("No home folder for the skills library.".into());
            cx.notify();
            return;
        };
        let skills: Vec<LibrarySkill> = company
            .library
            .iter()
            .filter(|skill| folders.contains(&skill.folder))
            .cloned()
            .collect();
        self.skl.updating.extend(folders);
        self.skl.error = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            let path = loomfox_agents::catalog::login_path();
            skills
                .iter()
                .map(|skill| {
                    (
                        skill.folder.clone(),
                        skill_library::update(skill, &home, path.as_deref())
                            .map_err(|e| format!("{}: {e}", skill.name)),
                    )
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let done = task.await;
            let _ = this.update(cx, |this, cx| {
                let mut errors = Vec::new();
                for (folder, result) in done {
                    this.skl.updating.remove(&folder);
                    match result {
                        Ok(()) => {
                            this.skl.checks.insert(folder, Ok(None));
                        }
                        Err(error) => errors.push(error),
                    }
                }
                this.skl.error = (!errors.is_empty()).then(|| errors.join(" "));
                this.skl.forget_reads();
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// A worker's switch on a skill's page.
    fn give_skill(&mut self, fox: &str, name: &str, on: bool, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else {
            return;
        };
        self.skl.error = skill_library::give(&company.path, fox, name, on).err();
        self.refresh(cx);
        cx.notify();
    }

    fn remove_company_skill(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.skl.remove.take() else {
            return;
        };
        let Some(company) = self.current_company() else {
            return;
        };
        match skill_library::remove(&company.path, &name) {
            Ok(()) => {
                self.go(Page::Skills, cx);
                self.refresh(cx);
            }
            Err(error) => self.skl.error = Some(error),
        }
        cx.notify();
    }

    fn open_skill_folder(&mut self, folder: &Path) {
        if cfg!(feature = "screenshot") {
            eprintln!("loomfox: would show {} in Finder", folder.display());
        } else {
            crate::shell::organisms::projects::reveal(folder);
        }
    }

    /// Add skill: opens the dialog on the skills.sh tab, with every worker ticked.
    pub(in crate::shell) fn open_add_skill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else {
            return;
        };
        let give = company
            .profiles
            .iter()
            .filter(|fox| !fox.pending)
            .map(|fox| fox.id.clone())
            .collect();
        let query = cx.new(|cx| {
            TextInput::new(cx).placeholder("Search skills.sh, like \"subtitle\" or \"pdf\"")
        });
        let url = cx.new(|cx| TextInput::new(cx).placeholder("https://github.com/owner/skill"));
        let searched = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Submit(_) = event {
                this.search_skills(cx);
            }
        });
        let typed = cx.subscribe(&url, |_, _, _: &InputEvent, cx| cx.notify());
        window.focus(&query.focus_handle(cx), cx);
        self.skl.add = Some(AddForm {
            tab: SKILLS_SH,
            query,
            url,
            folder: None,
            results: None,
            searching: false,
            pick: None,
            give,
            busy: false,
            error: None,
            _subscriptions: vec![searched, typed],
        });
        cx.notify();
    }

    /// Searches skills.sh for the dialog's query.
    pub(in crate::shell) fn search_skills(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.skl.add.as_mut() else {
            return;
        };
        let query = form.query.read(cx).text().trim().to_string();
        if query.is_empty() {
            return;
        }
        let Some(home) = skills::home() else {
            form.error = Some("No home folder for the skills library.".into());
            cx.notify();
            return;
        };
        form.searching = true;
        form.error = None;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            let path = loomfox_agents::catalog::login_path();
            skill_library::find(&home, &query, path.as_deref())
        });
        cx.spawn(async move |this, cx| {
            let found = task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(form) = this.skl.add.as_mut() else {
                    return;
                };
                form.searching = false;
                match found {
                    Ok(found) => {
                        form.results = Some(found);
                        form.pick = None;
                    }
                    Err(error) => form.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_skill_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add skill".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if let Some(form) = this.skl.add.as_mut() {
                    form.folder = Some(path);
                    form.error = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The name the dialog's choice adds, if it has one yet.
    fn add_name(&self, form: &AddForm, cx: &gpui::App) -> Option<String> {
        let name = match form.tab {
            SKILLS_SH => form
                .pick
                .and_then(|ix| form.results.as_ref()?.get(ix))
                .map(|found| found.name.clone()),
            GIT_URL => Some(name_from(&form.url.read(cx).text())),
            _ => form
                .folder
                .as_ref()
                .and_then(|folder| folder.file_name())
                .map(|name| name.to_string_lossy().to_string()),
        };
        name.filter(|name| !name.is_empty())
    }

    /// Add skill in the dialog: installs, clones or copies, then turns it off for the workers left
    /// unticked.
    fn submit_add_skill(&mut self, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else {
            return;
        };
        let level = company.path.clone();
        let (on, off): (Vec<String>, Vec<String>) = company
            .profiles
            .iter()
            .filter(|fox| !fox.pending)
            .map(|fox| fox.id.clone())
            .partition(|id| {
                self.skl
                    .add
                    .as_ref()
                    .is_some_and(|form| form.give.contains(id))
            });
        let Some(form) = self.skl.add.as_ref() else {
            return;
        };
        let home = skills::home();
        let job: Box<dyn FnOnce() -> Result<PathBuf, String> + Send> = match form.tab {
            SKILLS_SH => {
                let Some(found) = form
                    .pick
                    .and_then(|ix| form.results.as_ref()?.get(ix))
                    .cloned()
                else {
                    return;
                };
                let Some(home) = home else { return };
                Box::new(move || {
                    let path = loomfox_agents::catalog::login_path();
                    skill_library::add_found(&level, &home, &found, path.as_deref())
                })
            }
            GIT_URL => {
                let url = form.url.read(cx).text().trim().to_string();
                if url.is_empty() {
                    return;
                }
                Box::new(move || skill_library::add_git(&level, &url))
            }
            _ => {
                let Some(folder) = form.folder.clone() else {
                    return;
                };
                Box::new(move || skill_library::add_folder(&level, &folder))
            }
        };
        let company_path = company.path.clone();
        if let Some(form) = self.skl.add.as_mut() {
            form.busy = true;
            form.error = None;
        }
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            let added = job()?;
            let name = added
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_default();
            let name = match name.strip_suffix(".md") {
                Some(stem) if added.is_file() => stem.to_string(),
                _ => name,
            };
            for fox in &on {
                skill_library::give(&company_path, fox, &name, true)?;
            }
            for fox in &off {
                skill_library::give(&company_path, fox, &name, false)?;
            }
            Ok::<_, String>(name)
        });
        cx.spawn(async move |this, cx| {
            let added = task.await;
            let _ = this.update(cx, |this, cx| {
                match added {
                    Ok(_) => {
                        this.skl.add = None;
                        this.refresh(cx);
                    }
                    Err(error) => {
                        if let Some(form) = this.skl.add.as_mut() {
                            form.busy = false;
                            form.error = Some(error);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The file a skill page shows, read once.
    fn skill_text(&self, path: &Path) -> Option<String> {
        let mut cache = self.skl.text.borrow_mut();
        if cache.as_ref().map(|(read, _)| read.as_path()) != Some(path) {
            let text = std::fs::metadata(path)
                .ok()
                .filter(|meta| meta.len() <= 256 * 1024)
                .and_then(|_| std::fs::read(path).ok())
                .and_then(|bytes| String::from_utf8(bytes).ok());
            *cache = Some((path.to_path_buf(), text));
        }
        cache.as_ref().and_then(|(_, text)| text.clone())
    }

    fn skill_files(&self, skill: &LibrarySkill) -> Vec<SkillFile> {
        let mut cache = self.skl.files.borrow_mut();
        if cache.as_ref().map(|(folder, _)| folder) != Some(&skill.folder) {
            *cache = Some((skill.folder.clone(), skill_library::files(skill)));
        }
        cache
            .as_ref()
            .map(|(_, files)| files.clone())
            .unwrap_or_default()
    }

    fn skill_check(&self, skill: &LibrarySkill) -> Option<&Result<Option<Update>, String>> {
        self.skl.checks.get(&skill.folder)
    }

    fn skill_update(&self, skill: &LibrarySkill) -> Option<&Update> {
        self.skill_check(skill)
            .and_then(|check| check.as_ref().ok())
            .and_then(|update| update.as_ref())
    }

    /// Companies › Skills: the library table.
    pub(in crate::shell) fn skills_page(
        &self,
        company: &CompanyView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let all: Vec<&LibrarySkill> = listed(company).collect();
        let of_company = all
            .iter()
            .filter(|skill| skill.level == Level::Company)
            .count();
        let query = self.skl.search.read(cx).text().to_lowercase();
        let shown: Vec<&LibrarySkill> = all
            .iter()
            .copied()
            .filter(|skill| self.skl.source.admits(&skill.source))
            .filter(|skill| self.skl.level.is_none_or(|level| skill.level == level))
            .filter(|skill| {
                query.is_empty()
                    || skill.name.to_lowercase().contains(&query)
                    || skill
                        .description
                        .as_ref()
                        .is_some_and(|text| text.to_lowercase().contains(&query))
            })
            .collect();

        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap_6()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_2xl()
                            .font_family(fonts::headline())
                            .child("Skills"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "What your bots know how to do. {} from {}, {} from your globe.",
                                of_company,
                                company.name,
                                all.len() - of_company
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_2()
                    .child(probed(
                        "skills-check",
                        Button::new(
                            "skills-check",
                            if self.skl.checking {
                                "Checking…"
                            } else {
                                "Check for updates"
                            },
                        )
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .leading(
                            icon(REFRESH_CCW)
                                .size(px(14.0))
                                .text_color(theme.foreground),
                        )
                        .disabled(self.skl.checking)
                        .on_click(cx.listener(|this, _, _, cx| this.check_skill_updates(cx))),
                    ))
                    .child(probed(
                        "skills-add",
                        Button::new("skills-add", "Add skill")
                            .size(ButtonSize::Sm)
                            .leading(
                                icon(PLUS)
                                    .size(px(14.0))
                                    .text_color(theme.primary_foreground),
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_add_skill(window, cx)),
                            ),
                    )),
            );

        let count = |filter: SourceFilter| {
            all.iter()
                .filter(|skill| filter.admits(&skill.source))
                .count()
        };
        let source_chips = self.skill_chips(
            "skills-source",
            SourceFilter::ALL
                .iter()
                .map(|filter| {
                    let glyph = match filter {
                        SourceFilter::All => None,
                        SourceFilter::SkillsSh => Some(BOX),
                        SourceFilter::Git => Some(GITHUB),
                        SourceFilter::Local => Some(FOLDER),
                    };
                    (
                        glyph,
                        format!("{} {}", filter.label(), count(*filter)),
                        self.skl.source == *filter,
                    )
                })
                .collect(),
            |this, ix| this.skl.source = SourceFilter::ALL[ix],
            theme,
            cx,
        );
        let level_chips = self.skill_chips(
            "skills-level",
            LEVELS
                .into_iter()
                .map(|(level, label)| {
                    (
                        level.map(level_icon),
                        label.to_string(),
                        self.skl.level == level,
                    )
                })
                .collect(),
            |this, ix| this.skl.level = LEVELS[ix].0,
            theme,
            cx,
        );
        let filters = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        icon(SEARCH)
                            .size(px(14.0))
                            .text_color(theme.muted_foreground),
                    )
                    .child(div().flex_1().child(self.skl.search.clone())),
            )
            .child(source_chips)
            .child(level_chips);

        let mut rows: Vec<AnyElement> = vec![self.library_head(theme)];
        if shown.is_empty() {
            let line = if all.is_empty() {
                "No skills yet. Add one from skills.sh, a git repository or a folder."
            } else {
                "No skills match."
            };
            rows.push(
                div()
                    .px_4()
                    .py_6()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(line)
                    .into_any_element(),
            );
        }
        for (ix, skill) in shown.iter().enumerate() {
            rows.push(self.library_row(ix, company, skill, theme, cx));
        }
        let table = div()
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(brand::panel_raised())
            .overflow_hidden()
            .children(rows);

        let footer = div()
            .flex()
            .flex_col()
            .gap_1()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(icon(FOLDER).size(px(13.0)).text_color(theme.foreground).mt_0p5())
                    .child(div().min_w_0().child(format!(
                        "Company skills live in {}. Every bot gets them unless it is switched off on the skill's page. Globe skills live in {} and reach every company.",
                        short_path(&company.path.join("skills")),
                        short_path(&company.globe.join("skills"))
                    ))),
            )
            .child(div().pl(px(21.0)).child(format!(
                "Loomfox's own skills ({}) reach every bot through Settings › Setup.",
                loomfox_core::agent_skill::SKILLS.iter().map(|skill| skill.name).collect::<Vec<_>>().join(", ")
            )));

        page_scroll(
            "skills-scroll",
            div()
                .flex()
                .flex_col()
                .gap_5()
                .child(header)
                .children(self.update_banner(company, theme, cx))
                .children(self.skl.error.as_ref().map(|error| {
                    div()
                        .text_sm()
                        .text_color(theme.destructive)
                        .child(error.clone())
                }))
                .child(filters)
                .child(probed_wide("skills-table", table))
                .child(footer),
        )
    }

    fn library_head(&self, theme: &Theme) -> AnyElement {
        let cell = |text: &'static str, width: Option<f32>| {
            let cell = div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(text);
            match width {
                Some(width) => cell.w(px(width)).flex_none(),
                None => cell.flex_1().min_w_0(),
            }
        };
        div()
            .flex()
            .items_center()
            .gap_4()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(cell("Skill", None))
            .child(cell("Source", Some(SOURCE_W)))
            .child(cell("Version", Some(VERSION_W)))
            .child(cell("Used by", Some(USED_W)))
            .child(cell("Level", Some(LEVEL_W)))
            .child(div().w(px(14.0)).flex_none())
            .into_any_element()
    }

    fn library_row(
        &self,
        ix: usize,
        company: &CompanyView,
        skill: &LibrarySkill,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let users = users(company, skill);
        let updating = self.skl.updating.contains(&skill.folder);
        let update_line = if updating {
            Some(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("updating…"),
            )
        } else {
            match self.skill_check(skill) {
                Some(Ok(Some(update))) => Some(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(brand::fox_orange())
                        .child(icon(ARROW_UP).size(px(11.0)).text_color(theme.foreground))
                        .child(update_short(update)),
                ),
                Some(Err(_)) => Some(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("couldn't check"),
                ),
                _ => None,
            }
        };
        let faces = div()
            .flex()
            .items_center()
            .children(users.iter().take(4).enumerate().map(|(ix, fox)| {
                div()
                    .when(ix > 0, |this| this.ml(px(-6.0)))
                    .rounded_full()
                    .border_2()
                    .border_color(brand::panel_raised())
                    .child(fox_badge(&fox.name, fox.portrait.as_ref(), 22.0))
            }));
        let used = if users.is_empty() {
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("No bots")
        } else {
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(faces)
                .when(users.len() > 4, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!("+{}", users.len() - 4)),
                    )
                })
        };
        let hover = theme.accent.opacity(0.4);
        let name = skill.name.clone();
        probed_wide(
            format!("skill-row-{}", skill.name),
            div()
                .id(("skill-row", ix))
                .flex()
                .items_center()
                .gap_4()
                .px_4()
                .py_3()
                .border_t_1()
                .border_color(theme.border)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .on_click(cx.listener(move |this, _, _, cx| this.open_skill(name.clone(), cx)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(skill.name.clone()),
                        )
                        .children(skill.description.as_ref().map(|text| {
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .truncate()
                                .child(text.clone())
                        })),
                )
                .child(
                    div()
                        .w(px(SOURCE_W))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_sm()
                                .child(
                                    icon(source_icon(&skill.source))
                                        .size(px(13.0))
                                        .text_color(theme.foreground),
                                )
                                .child(skill.source.label()),
                        )
                        .child(mono_xs(source_detail(skill), theme, cx).truncate()),
                )
                .child(
                    div()
                        .w(px(VERSION_W))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child({
                            let text = version_text(skill);
                            let hash = skill.version.is_none()
                                && !text.starts_with("edited")
                                && text != "—";
                            div()
                                .text_sm()
                                .truncate()
                                .when(hash, |this| this.font_family(fonts::mono(cx)))
                                .child(text)
                        })
                        .children(update_line),
                )
                .child(div().w(px(USED_W)).flex_none().child(used))
                .child(
                    div()
                        .w(px(LEVEL_W))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(
                            icon(level_icon(skill.level))
                                .size(px(13.0))
                                .text_color(theme.foreground),
                        )
                        .child(level_label(skill.level)),
                )
                .child(
                    icon(CHEVRON_RIGHT)
                        .size(px(14.0))
                        .text_color(theme.muted_foreground),
                ),
        )
    }

    /// The line above the table once Check for updates has answered.
    fn update_banner(
        &self,
        company: &CompanyView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let skills: Vec<&LibrarySkill> = listed(company).collect();
        let updates: Vec<(&LibrarySkill, &Update)> = skills
            .iter()
            .filter_map(|skill| self.skill_update(skill).map(|update| (*skill, update)))
            .collect();
        let failed: Vec<&str> = skills
            .iter()
            .filter(|skill| matches!(self.skill_check(skill), Some(Err(_))))
            .map(|skill| skill.name.as_str())
            .collect();
        let checked = skills.iter().any(|skill| self.skill_check(skill).is_some());
        if !checked && !self.skl.checking {
            return None;
        }
        let banner = div()
            .flex()
            .items_center()
            .gap_3()
            .px_4()
            .py_3()
            .rounded_lg()
            .border_1();
        let failed_line =
            (!failed.is_empty()).then(|| format!("Couldn't check {}.", failed.join(", ")));
        if updates.is_empty() {
            let line = if self.skl.checking {
                "Checking for updates…".to_string()
            } else {
                format!(
                    "Everything else is up to date.{}",
                    failed_line
                        .map(|line| format!(" {line}"))
                        .unwrap_or_default()
                )
            };
            let line = if !self.skl.checking && failed.is_empty() {
                "Every skill is up to date.".to_string()
            } else {
                line
            };
            return Some(
                banner
                    .border_color(theme.border)
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(
                        icon(if self.skl.checking {
                            REFRESH_CCW
                        } else {
                            CHECK
                        })
                        .size(px(14.0))
                        .text_color(theme.muted_foreground),
                    )
                    .child(line)
                    .into_any_element(),
            );
        }
        let folders: Vec<PathBuf> = updates
            .iter()
            .map(|(skill, _)| skill.folder.clone())
            .collect();
        let busy = folders
            .iter()
            .any(|folder| self.skl.updating.contains(folder));
        let label = match updates.len() {
            1 => "Update".to_string(),
            2 => "Update both".to_string(),
            n => format!("Update all {n}"),
        };
        let details = updates
            .iter()
            .map(|(skill, update)| update_sentence(&skill.name, update))
            .collect::<Vec<_>>()
            .join(" ");
        Some(probed_wide(
            "skills-updates",
            banner
                .border_color(brand::fox_orange().opacity(0.4))
                .bg(brand::fox_orange().opacity(0.06))
                .child(
                    icon(ARROW_UP)
                        .size(px(16.0))
                        .text_color(brand::fox_orange()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child(format!(
                                    "{} {} updates",
                                    plural(updates.len(), "skill", "skills"),
                                    if updates.len() == 1 { "has" } else { "have" }
                                )),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!(
                                    "{details}{}",
                                    failed_line
                                        .map(|line| format!(" {line}"))
                                        .unwrap_or_default()
                                )),
                        ),
                )
                .child(
                    Button::new(
                        "skills-update-all",
                        if busy {
                            "Updating…".to_string()
                        } else {
                            label
                        },
                    )
                    .size(ButtonSize::Sm)
                    .disabled(busy)
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.update_skills(folders.clone(), cx)),
                    ),
                ),
        ))
    }
}

const LEVELS: [(Option<Level>, &str); 3] = [
    (None, "All levels"),
    (Some(Level::Company), "Company"),
    (Some(Level::Globe), "Globe"),
];

const SOURCE_W: f32 = 220.0;
const VERSION_W: f32 = 140.0;
const USED_W: f32 = 120.0;
const LEVEL_W: f32 = 100.0;

/// `SKILL.md`'s front matter (between `---` lines) and the rest.
fn split_front_matter(text: &str) -> (Option<&str>, &str) {
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return (None, text);
    };
    match rest.find("\n---") {
        Some(end) => {
            let body = &rest[end + 4..];
            let body = body.split_once('\n').map(|(_, body)| body).unwrap_or("");
            (Some(&rest[..end]), body)
        }
        None => (None, text),
    }
}

fn side_card(title: impl Into<String>, aside: Option<String>, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(brand::panel_raised())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(title.into()),
                )
                .children(aside.map(|aside| {
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(aside)
                })),
        )
}

fn fact(label: &'static str, value: impl IntoElement, theme: &Theme) -> Div {
    div()
        .flex()
        .gap_3()
        .text_sm()
        .child(
            div()
                .w(px(76.0))
                .flex_none()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(value))
}

impl Shell {
    /// Companies › Skills › a skill: its files, its SKILL.md, its source and its workers.
    pub(in crate::shell) fn skill_page(
        &self,
        company: &CompanyView,
        name: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(skill) = listed(company).find(|skill| skill.name == name) else {
            return page_scroll(
                "skill-scroll",
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(self.skill_crumbs(name, theme, cx))
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("This skill isn't in the company or the globe any more."),
                    ),
            );
        };
        let users = users(company, skill);
        let workers: Vec<&FoxView> = company.profiles.iter().filter(|fox| !fox.pending).collect();
        let update = self.skill_update(skill).cloned();
        let updating = self.skl.updating.contains(&skill.folder);

        let mut actions: Vec<AnyElement> = Vec::new();
        if skill.level == Level::Company {
            let name = skill.name.clone();
            actions.push(probed(
                "skill-remove",
                Button::new("skill-remove", "Remove")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.skl.remove = Some(name.clone());
                        cx.notify();
                    })),
            ));
        }
        let folder = skill.folder.clone();
        actions.push(
            Button::new("skill-open-folder", "Open folder")
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .leading(icon(FOLDER).size(px(14.0)).text_color(theme.foreground))
                .on_click(cx.listener(move |this, _, _, _| this.open_skill_folder(&folder)))
                .into_any_element(),
        );
        if let Some(update) = &update {
            let folder = skill.folder.clone();
            let label = match (updating, update.version()) {
                (true, _) => "Updating…".to_string(),
                (false, Some(version)) => format!("Update to {version}"),
                (false, None) => "Update".to_string(),
            };
            actions.push(probed(
                "skill-update",
                Button::new("skill-update", label)
                    .size(ButtonSize::Sm)
                    .leading(
                        icon(ARROW_UP)
                            .size(px(14.0))
                            .text_color(theme.primary_foreground),
                    )
                    .disabled(updating)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_skills(vec![folder.clone()], cx)
                    })),
            ));
        } else if skill.source != Source::Local {
            actions.push(
                Button::new(
                    "skill-check",
                    if self.skl.checking {
                        "Checking…"
                    } else {
                        "Check for updates"
                    },
                )
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .leading(
                    icon(REFRESH_CCW)
                        .size(px(14.0))
                        .text_color(theme.foreground),
                )
                .disabled(self.skl.checking)
                .on_click(cx.listener(|this, _, _, cx| this.check_skill_updates(cx)))
                .into_any_element(),
            );
        }

        let level_chip = div()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_0p5()
            .rounded_full()
            .border_1()
            .border_color(theme.border)
            .text_xs()
            .child(
                icon(level_icon(skill.level))
                    .size(px(11.0))
                    .text_color(theme.foreground),
            )
            .child(format!("{} skill", level_label(skill.level)));
        let header = div()
            .flex()
            .items_start()
            .justify_between()
            .gap_6()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .text_2xl()
                            .font_family(fonts::headline())
                            .child(skill.name.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .children(skill.description.clone().map(|text| div().child(text)))
                            .child(level_chip)
                            .child(div().child(format!(
                                "Used by {} of {}",
                                users.len(),
                                plural(workers.len(), "bot", "bots")
                            ))),
                    ),
            )
            .child(div().flex().flex_none().gap_2().children(actions));

        let files = self.skill_files(skill);
        let picked = self
            .skl
            .file
            .clone()
            .filter(|file| files.iter().any(|f| &f.path == file))
            .or_else(|| {
                files
                    .iter()
                    .find(|file| file.path.ends_with(".md"))
                    .map(|file| file.path.clone())
            })
            .or_else(|| files.first().map(|file| file.path.clone()));

        let hover = theme.accent.opacity(0.5);
        let accent = theme.accent;
        let file_rows: Vec<AnyElement> = files
            .iter()
            .enumerate()
            .map(|(ix, file)| {
                let on = picked.as_deref() == Some(file.path.as_str());
                let path = file.path.clone();
                div()
                    .id(("skill-file", ix))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .when(on, |this| this.bg(accent))
                    .when(!on, |this| this.hover(move |style| style.bg(hover)))
                    .child(
                        icon(if file.path.ends_with(".md") {
                            FILE_TEXT
                        } else {
                            FILE
                        })
                        .size(px(13.0))
                        .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .font_family(fonts::mono(cx))
                            .truncate()
                            .child(file.path.clone()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.skl.file = Some(path.clone());
                        this.skl.source_view = false;
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        let file_note = if skill.linked {
            format!(
                "Linked from {}, so an update reaches every company that links it.",
                short_path(&skill.folder)
            )
        } else {
            "A copy of its own: changing it doesn't change the original.".to_string()
        };
        let files_panel = side_card("Files", Some(files.len().to_string()), theme)
            .w(px(232.0))
            .flex_none()
            .child(div().flex().flex_col().gap_0p5().children(file_rows))
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(file_note),
            );

        let viewer = self.skill_viewer(skill, picked.as_deref(), theme, cx);
        let side = div()
            .w(px(340.0))
            .flex_none()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.skill_source_card(skill, theme, cx))
            .child(self.skill_workers_card(company, skill, &workers, theme, cx));

        page_scroll(
            "skill-scroll",
            div()
                .flex()
                .flex_col()
                .gap_5()
                .child(self.skill_crumbs(&skill.name, theme, cx))
                .child(header)
                .children(self.skl.error.as_ref().map(|error| {
                    div()
                        .text_sm()
                        .text_color(theme.destructive)
                        .child(error.clone())
                }))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .gap_4()
                        .child(files_panel)
                        // The file takes what is left, so the side cards stay in the window.
                        .child(div().flex_1().min_w_0().child(viewer))
                        .child(side),
                ),
        )
    }

    fn skill_crumbs(&self, name: &str, theme: &Theme, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .id("skill-crumb")
                    .cursor_pointer()
                    .hover(|style| style.underline())
                    .child("Skills")
                    .on_click(cx.listener(|this, _, _, cx| this.go(Page::Skills, cx))),
            )
            .child(
                icon(CHEVRON_RIGHT)
                    .size(px(12.0))
                    .text_color(theme.foreground),
            )
            .child(div().text_color(theme.foreground).child(name.to_string()))
    }

    /// The open file: SKILL.md rendered (front matter apart), or any file's text.
    fn skill_viewer(
        &self,
        skill: &LibrarySkill,
        file: Option<&str>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(theme.border)
            .bg(brand::panel_raised());
        let Some(file) = file else {
            return panel
                .p_4()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("No files.")
                .into_any_element();
        };
        let path = if skill.folder.is_file() {
            skill.folder.clone()
        } else {
            skill.folder.join(file)
        };
        let markdown = file.ends_with(".md");
        let source_view = self.skl.source_view || !markdown;
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_sm()
                    .font_family(fonts::mono(cx))
                    .truncate()
                    .child(file.to_string()),
            )
            .when(markdown, |this| {
                this.child(
                    Tabs::new("skill-view", usize::from(self.skl.source_view))
                        .tab("Preview")
                        .tab("Source")
                        .on_select(cx.listener(|this, ix: &usize, _, cx| {
                            this.skl.source_view = *ix == 1;
                            cx.notify();
                        })),
                )
            });
        let body = match self.skill_text(&path) {
            None => div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("This file is too large or isn't text."),
            Some(text) if source_view => div()
                .flex()
                .flex_col()
                .text_xs()
                .font_family(fonts::mono(cx))
                .children(
                    text.lines()
                        .take(2000)
                        .map(|line| div().min_h(px(16.0)).child(line.to_string())),
                ),
            Some(text) => {
                let (front, rest) = split_front_matter(&text);
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(front.map(|front| {
                        div()
                            .flex()
                            .flex_col()
                            .p_3()
                            .rounded_md()
                            .bg(brand::panel())
                            .text_xs()
                            .font_family(fonts::mono(cx))
                            .text_color(theme.muted_foreground)
                            .children(front.lines().map(|line| div().child(line.to_string())))
                    }))
                    .children(crate::shell::organisms::markdown::render_text(
                        rest, "skill-md", cx,
                    ))
            }
        };
        probed_wide(
            "skill-viewer",
            panel.child(head).child(div().p_4().child(body)),
        )
        .into_any_element()
    }

    fn skill_source_card(
        &self,
        skill: &LibrarySkill,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let mono = fonts::mono(cx);
        let mut card = side_card("Source", None, theme).child(fact(
            "From",
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    icon(source_icon(&skill.source))
                        .size(px(13.0))
                        .text_color(theme.foreground),
                )
                .child(skill.source.label()),
            theme,
        ));
        if let Some(key) = skill.key() {
            card = card.child(fact(
                "Key",
                div().font_family(mono.clone()).text_xs().child(key),
                theme,
            ));
        }
        let commit = match &skill.source {
            Source::SkillsSh { commit, .. } if !commit.is_empty() => Some(commit.clone()),
            _ => skill.commit.clone(),
        };
        card = card.child(fact(
            "Version",
            div()
                .flex()
                .flex_wrap()
                .gap_x_2()
                .child(skill.version.clone().unwrap_or_else(|| "—".into()))
                .children(commit.map(|commit| {
                    div()
                        .font_family(mono.clone())
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(commit.chars().take(7).collect::<String>())
                })),
            theme,
        ));
        if let Source::SkillsSh { installed_at, .. } = &skill.source
            && installed_at.len() >= 10
        {
            card = card.child(fact("Installed", installed_at[..10].to_string(), theme));
        }
        card = card.child(fact(
            "Folder",
            div()
                .font_family(mono.clone())
                .text_xs()
                .child(short_path(&skill.entry)),
            theme,
        ));
        if skill.linked {
            card = card.child(fact(
                "Links to",
                div()
                    .font_family(mono)
                    .text_xs()
                    .child(short_path(&skill.folder)),
                theme,
            ));
        }
        let (line, color) = if self.skl.updating.contains(&skill.folder) {
            ("Updating…".to_string(), theme.muted_foreground)
        } else {
            match self.skill_check(skill) {
                Some(Ok(Some(update))) => {
                    (update_sentence(&skill.name, update), brand::fox_orange())
                }
                Some(Ok(None)) => ("Up to date.".to_string(), theme.muted_foreground),
                Some(Err(error)) => (format!("Couldn't check: {error}"), theme.destructive),
                None if skill.source == Source::Local => (
                    "A local skill has nowhere to update from.".to_string(),
                    theme.muted_foreground,
                ),
                None => ("Not checked yet.".to_string(), theme.muted_foreground),
            }
        };
        card.child(
            div()
                .pt_3()
                .border_t_1()
                .border_color(theme.border)
                .text_sm()
                .text_color(color)
                .child(line),
        )
    }

    fn skill_workers_card(
        &self,
        company: &CompanyView,
        skill: &LibrarySkill,
        workers: &[&FoxView],
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let have = users(company, skill).len();
        let card = side_card(
            "Bots with this skill",
            Some(format!("{have} of {}", workers.len())),
            theme,
        );
        if workers.is_empty() {
            return card.child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("No bots yet."),
            );
        }
        card.children(workers.iter().enumerate().map(|(ix, fox)| {
            let own = own_copy(fox, &skill.name);
            let on = own
                || fox
                    .skills
                    .iter()
                    .any(|(name, level)| name == &skill.name && *level == skill.level);
            let line = if own {
                "has its own copy".to_string()
            } else {
                let role = fox.role.clone().unwrap_or_default();
                match &fox.paused_reason {
                    Some(_) if role.is_empty() => "paused".into(),
                    Some(_) => format!("{role} · paused"),
                    None => role,
                }
            };
            let (id, name) = (fox.id.clone(), skill.name.clone());
            let this = cx.entity().downgrade();
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(fox_badge(&fox.name, fox.portrait.as_ref(), 26.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().text_sm().truncate().child(fox.name.clone()))
                        .when(!line.is_empty(), |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .child(line),
                            )
                        }),
                )
                .child(probed(
                    format!("skill-give-{}", fox.id),
                    Switch::new(("skill-give", ix), on)
                        .disabled(own || skill.level == Level::Fox)
                        .on_toggle(move |on, _, cx| {
                            let (id, name, on) = (id.clone(), name.clone(), *on);
                            let _ = this.update(cx, |this, cx| this.give_skill(&id, &name, on, cx));
                        }),
                ))
        }))
    }

    /// "Remove skill?"
    pub(in crate::shell) fn skill_remove_dialog(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let skill = self.skl.remove.as_ref().and_then(|name| {
            self.current_company().and_then(|company| {
                company
                    .library
                    .iter()
                    .find(|skill| &skill.name == name && skill.level == Level::Company)
            })
        });
        let line = match skill {
            Some(skill) if skill.linked => format!(
                "Removes the link from the company's skills. The skill stays in {}.",
                short_path(&skill.folder)
            ),
            Some(skill) => format!(
                "Deletes {}. Every bot of the company loses it.",
                short_path(&skill.entry)
            ),
            None => String::new(),
        };
        Dialog::new("skill-remove", skill.is_some())
            .width(px(440.0))
            .title(format!(
                "Remove {}?",
                self.skl.remove.clone().unwrap_or_default()
            ))
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open {
                    this.skl.remove = None;
                    cx.notify();
                }
            }))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(line),
            )
            .footer(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("skill-remove-cancel", "Cancel")
                            .variant(ButtonVariant::Outline)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.skl.remove = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("skill-remove-confirm", "Remove")
                            .variant(ButtonVariant::Destructive)
                            .on_click(cx.listener(|this, _, _, cx| this.remove_company_skill(cx))),
                    ),
            )
            .into_any_element()
    }

    /// Add skill: skills.sh, a git URL or a folder; who gets it; where it is saved.
    pub(in crate::shell) fn skill_add_dialog(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(form) = self.skl.add.as_ref() else {
            return Dialog::new("skill-add", false).into_any_element();
        };
        let Some(company) = self.current_company() else {
            return div().into_any_element();
        };
        let mono = fonts::mono(cx);
        let tabs = Tabs::new("skill-add-tabs", form.tab)
            .tab_with_icon(BOX, "skills.sh")
            .tab_with_icon(GITHUB, "GitHub URL")
            .tab_with_icon(FOLDER, "Local folder")
            .on_select(cx.listener(|this, ix: &usize, _, cx| {
                if let Some(form) = this.skl.add.as_mut() {
                    form.tab = *ix;
                    form.error = None;
                }
                cx.notify();
            }));
        let source: AnyElement = match form.tab {
            SKILLS_SH => self.skills_sh_tab(company, form, theme, cx),
            GIT_URL => div()
                .flex()
                .flex_col()
                .gap_2()
                .child(form.url.clone())
                .child(div().text_xs().text_color(theme.muted_foreground).child(
                    "A repository with SKILL.md at its top. Loomfox clones it into the company's skills, so Check for updates can fetch it.",
                ))
                .into_any_element(),
            _ => div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    Button::new("skill-add-choose", "Choose folder…")
                        .variant(ButtonVariant::Outline)
                        .size(ButtonSize::Sm)
                        .leading(icon(FOLDER).size(px(14.0)).text_color(theme.foreground))
                        .on_click(cx.listener(|this, _, window, cx| this.choose_skill_folder(window, cx))),
                )
                .child(div().flex_1().min_w_0().text_xs().text_color(theme.muted_foreground).child(match &form.folder {
                    Some(folder) => short_path(folder),
                    None => "A folder with a SKILL.md. Loomfox copies it into the company's skills.".into(),
                }))
                .into_any_element(),
        };

        let workers: Vec<&FoxView> = company.profiles.iter().filter(|fox| !fox.pending).collect();
        let primary = theme.primary;
        let primary_fg = theme.primary_foreground;
        let border = theme.border;
        let give = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .children(workers.iter().enumerate().map(|(ix, fox)| {
                let on = form.give.contains(&fox.id);
                let id = fox.id.clone();
                probed(
                    format!("skill-add-give-{}", fox.id),
                    div()
                        .id(("skill-add-give", ix))
                        .flex()
                        .items_center()
                        .gap_2()
                        .pl_2()
                        .pr_3()
                        .py_1()
                        .rounded_full()
                        .border_1()
                        .border_color(if on { primary.opacity(0.6) } else { border })
                        .cursor_pointer()
                        .child(
                            div()
                                .size(px(14.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_sm()
                                .border_1()
                                .border_color(if on { primary } else { border })
                                .when(on, |this| {
                                    this.bg(primary)
                                        .child(icon(CHECK).size(px(10.0)).text_color(primary_fg))
                                }),
                        )
                        .child(fox_badge(&fox.name, fox.portrait.as_ref(), 18.0))
                        .child(div().text_sm().child(fox.name.clone()))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(form) = this.skl.add.as_mut()
                                && !form.give.remove(&id)
                            {
                                form.give.insert(id.clone());
                            }
                            cx.notify();
                        })),
                )
            }));

        let name = self.add_name(form, cx);
        let taken = name.as_ref().is_some_and(|name| {
            company
                .library
                .iter()
                .any(|skill| skill.level == Level::Company && &skill.name == name)
        });
        let saved = name
            .as_ref()
            .map(|name| short_path(&company.path.join("skills").join(name)));
        let saved_note = match form.tab {
            SKILLS_SH => {
                "It goes in your skills.sh library and the company links to it, so one update reaches every bot that has it."
            }
            GIT_URL => "A git checkout: Check for updates fetches it and Update fast-forwards it.",
            _ => "A copy: changing the original folder later doesn't change it.",
        };
        let label = |text: &'static str, aside: Option<String>| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(text))
                .children(aside.map(|aside| {
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(aside)
                }))
        };
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(tabs)
            .child(source)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label(
                        "Give it to",
                        Some(format!(
                            "{} of {} · you can change this later",
                            form.give.len(),
                            plural(workers.len(), "bot", "bots")
                        )),
                    ))
                    .child(if workers.is_empty() {
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("No bots yet: every bot you hire gets it.")
                    } else {
                        give
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(label("Saved to", None))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(brand::panel())
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                icon(FOLDER)
                                    .size(px(13.0))
                                    .text_color(theme.muted_foreground),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .font_family(mono)
                                    .child(saved.unwrap_or_else(|| {
                                        short_path(&company.path.join("skills"))
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(saved_note),
                    ),
            )
            .children(
                form.error
                    .clone()
                    .or_else(|| {
                        taken.then(|| "The company already has a skill of that name.".into())
                    })
                    .map(|error| div().text_sm().text_color(theme.destructive).child(error)),
            );

        let summary = match (&name, form.tab) {
            (Some(name), SKILLS_SH) => form
                .pick
                .and_then(|ix| form.results.as_ref()?.get(ix))
                .map(|found| format!("{name} from {}", found.source))
                .unwrap_or_default(),
            (Some(name), GIT_URL) => format!(
                "{name} from {}",
                skill_library::short_url(form.url.read(cx).text().trim())
            ),
            (Some(name), _) => format!("{name} from a folder"),
            (None, _) => String::new(),
        };
        let ready = name.is_some() && !taken && !form.busy;
        Dialog::new("skill-add", true)
            .width(px(720.0))
            .title(format!("Add a skill to {}", company.name))
            .description("From skills.sh, a git repository or a folder on this computer.")
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if !*open && !this.skl.add.as_ref().is_some_and(|form| form.busy) {
                    this.skl.add = None;
                    cx.notify();
                }
            }))
            .child(body)
            .footer(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(summary),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap_2()
                            .child(
                                Button::new("skill-add-cancel", "Cancel")
                                    .variant(ButtonVariant::Outline)
                                    .disabled(form.busy)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.skl.add = None;
                                        cx.notify();
                                    })),
                            )
                            .child(probed(
                                "skill-add-submit",
                                Button::new(
                                    "skill-add-submit",
                                    if form.busy { "Adding…" } else { "Add skill" },
                                )
                                .disabled(!ready)
                                .on_click(cx.listener(|this, _, _, cx| this.submit_add_skill(cx))),
                            )),
                    ),
            )
            .into_any_element()
    }

    fn skills_sh_tab(
        &self,
        company: &CompanyView,
        form: &AddForm,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let search = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                icon(SEARCH)
                    .size(px(14.0))
                    .text_color(theme.muted_foreground),
            )
            .child(div().flex_1().child(form.query.clone()))
            .child(
                Button::new(
                    "skill-add-search",
                    if form.searching {
                        "Searching…"
                    } else {
                        "Search"
                    },
                )
                .variant(ButtonVariant::Outline)
                .size(ButtonSize::Sm)
                .disabled(form.searching)
                .on_click(cx.listener(|this, _, _, cx| this.search_skills(cx))),
            );
        let Some(results) = &form.results else {
            return div()
                .flex()
                .flex_col()
                .gap_2()
                .child(search)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Search the skills.sh directory, then pick one."),
                )
                .into_any_element();
        };
        let accent = theme.accent;
        let primary = theme.primary;
        let border = theme.border;
        let rows: Vec<AnyElement> = results
            .iter()
            .enumerate()
            .map(|(ix, found)| {
                let added = company.library.iter().any(|skill| skill.name == found.name);
                let on = form.pick == Some(ix);
                let row =
                    div()
                        .id(("skill-found", ix))
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .when(on, |this| this.bg(accent))
                        .when(!added, |this| {
                            this.cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(form) = this.skl.add.as_mut() {
                                        form.pick = Some(ix);
                                        form.error = None;
                                    }
                                    cx.notify();
                                }))
                        })
                        .child(
                            div()
                                .size(px(14.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .border_1()
                                .border_color(if on { primary } else { border })
                                .when(on, |this| {
                                    this.child(div().size(px(6.0)).rounded_full().bg(primary))
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .truncate()
                                        .child(found.name.clone()),
                                )
                                .child(mono_xs(found.key(), theme, cx).truncate()),
                        )
                        .child(div().text_xs().text_color(theme.muted_foreground).child(
                            if added {
                                "Already added".to_string()
                            } else {
                                format!("{} installs", found.installs)
                            },
                        ));
                probed_wide(format!("skill-found-{ix}"), row)
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(search)
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(match results.len() {
                        0 => "Nothing on skills.sh matches.".to_string(),
                        n => format!("{} on skills.sh", plural(n, "result", "results")),
                    }),
            )
            .child(
                div()
                    .id("skill-found-list")
                    .flex()
                    .flex_col()
                    .max_h(px(240.0))
                    .overflow_y_scroll()
                    .p_1()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .children(rows),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_skill_md_front_matter() {
        assert_eq!(
            split_front_matter("---\nname: a\nversion: 1\n---\n# A\nbody"),
            (Some("name: a\nversion: 1"), "# A\nbody")
        );
        assert_eq!(
            split_front_matter("# No front matter"),
            (None, "# No front matter")
        );
        assert_eq!(split_front_matter("---\nunclosed"), (None, "---\nunclosed"));
    }

    #[test]
    fn names_a_skill_from_its_url_or_folder() {
        assert_eq!(
            name_from("https://github.com/kitsune/release-checklist.git"),
            "release-checklist"
        );
        assert_eq!(name_from("git@github.com:kitsune/caption-qa"), "caption-qa");
        assert_eq!(name_from("/Users/ren/skills/outline/"), "outline");
    }

    #[test]
    fn filters_by_source() {
        let git = Source::Git { url: None };
        assert!(SourceFilter::Git.admits(&git) && SourceFilter::All.admits(&git));
        assert!(!SourceFilter::Local.admits(&git) && !SourceFilter::SkillsSh.admits(&git));
        assert!(SourceFilter::Local.admits(&Source::Local));
    }

    #[test]
    fn says_what_an_update_brings() {
        assert_eq!(
            update_short(&Update::Changed {
                version: Some("1.5.0".into())
            }),
            "1.5.0 available"
        );
        assert_eq!(
            update_short(&Update::Behind {
                commits: 1,
                version: None
            }),
            "1 commit behind"
        );
        assert_eq!(
            update_sentence(
                "release-checklist",
                &Update::Behind {
                    commits: 2,
                    version: Some("1.2.0".into())
                }
            ),
            "release-checklist is 2 commits behind its repository (1.2.0)."
        );
    }
}
