//! Fox portraits: seven sample foxes to pick from (the brand's own hand-inked foxes, bundled), or
//! an uploaded PNG, JPEG or WebP of up to 5 MB. Used by the New fox dialog and by "Choose
//! portrait…" on a fox's avatar in the header.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    AnyElement, Context, Image, ImageFormat, ImageSource, ObjectFit, PathPromptOptions, Window, div, img, prelude::*,
    px,
};
use loomfox_core::fox::{self, Portrait};

use super::Shell;
use crate::brand;
use crate::data;
use crate::icons::{ARROW_UP_FROM_LINE, ROTATE_CW, icon};
use crate::theme::Theme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::dialog::Dialog;
use crate::ui::tooltip::Tooltip;

macro_rules! sample {
    ($file:literal) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/portraits/", $file))
    };
}

/// The sample portraits, all PNG.
pub(super) const SAMPLES: [&[u8]; 7] = [
    sample!("fox-0.png"),
    sample!("fox-1.png"),
    sample!("fox-2.png"),
    sample!("fox-3.png"),
    sample!("fox-4.png"),
    sample!("fox-5.png"),
    sample!("fox-6.png"),
];

thread_local! {
    static SAMPLE_IMAGES: RefCell<Vec<Arc<Image>>> = const { RefCell::new(Vec::new()) };
}

fn sample_image(ix: usize) -> Arc<Image> {
    SAMPLE_IMAGES.with(|images| {
        let mut images = images.borrow_mut();
        if images.is_empty() {
            images.extend(SAMPLES.iter().map(|bytes| Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))));
        }
        images[ix].clone()
    })
}

fn format_of(ext: &str) -> ImageFormat {
    match ext {
        "jpg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::Webp,
        _ => ImageFormat::Png,
    }
}

pub(super) enum Choice {
    Sample(usize),
    Upload { portrait: Portrait, image: Arc<Image> },
}

/// The portrait being picked, and why the last upload was refused.
pub(super) struct Picker {
    pub choice: Choice,
    /// Samples other foxes in the company already wear.
    pub taken: Vec<usize>,
    pub error: Option<String>,
}

impl Picker {
    /// A random sample, preferring one no other fox in the company wears.
    pub fn new(company: Option<&data::CompanyView>, except: Option<&str>) -> Self {
        let taken = company.map(|company| worn_samples(company, except)).unwrap_or_default();
        let mut picker = Self { choice: Choice::Sample(0), taken, error: None };
        picker.shuffle();
        picker
    }

    /// Another random sample (not the current one), preferring unworn ones.
    pub fn shuffle(&mut self) {
        let current = match self.choice {
            Choice::Sample(ix) => Some(ix),
            Choice::Upload { .. } => None,
        };
        let free: Vec<usize> =
            (0..SAMPLES.len()).filter(|ix| !self.taken.contains(ix) && Some(*ix) != current).collect();
        let pool: Vec<usize> =
            if free.is_empty() { (0..SAMPLES.len()).filter(|ix| Some(*ix) != current).collect() } else { free };
        self.choice = Choice::Sample(pool[random() % pool.len()]);
        self.error = None;
    }

    pub fn portrait(&self) -> Portrait {
        match &self.choice {
            Choice::Sample(ix) => Portrait { ext: "png".into(), bytes: SAMPLES[*ix].to_vec() },
            Choice::Upload { portrait, .. } => portrait.clone(),
        }
    }

    fn preview(&self) -> Arc<Image> {
        match &self.choice {
            Choice::Sample(ix) => sample_image(*ix),
            Choice::Upload { image, .. } => image.clone(),
        }
    }
}

/// Which sample each fox in the company (but `except`) wears, by comparing its portrait file with
/// the samples.
fn worn_samples(company: &data::CompanyView, except: Option<&str>) -> Vec<usize> {
    company
        .profiles
        .iter()
        .filter(|profile| Some(profile.name.as_str()) != except)
        .filter_map(|profile| profile.portrait.as_ref())
        .filter_map(|path| std::fs::read(path).ok())
        .filter_map(|bytes| SAMPLES.iter().position(|sample| *sample == bytes.as_slice()))
        .collect()
}

fn random() -> usize {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher
        .write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
    hasher.finish() as usize
}

/// The picker a listener works on: the New fox form's or the Choose portrait dialog's.
pub(super) type PickerOf = fn(&mut Shell) -> &mut Picker;

/// "Choose portrait…" for an existing fox.
pub(super) struct ChoosePortrait {
    pub open: bool,
    pub fox: String,
    pub picker: Picker,
    pub busy: bool,
}

impl Shell {
    /// "Upload…": a file prompt, then the chosen image is checked off the UI thread.
    fn upload_portrait(&mut self, picker_of: PickerOf, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Use as portrait".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let result = cx.background_executor().spawn(async move { load_upload(path) }).await;
            let _ = this.update(cx, |this, cx| {
                let picker = picker_of(this);
                match result {
                    Ok(portrait) => {
                        let image = Arc::new(Image::from_bytes(format_of(&portrait.ext), portrait.bytes.clone()));
                        picker.choice = Choice::Upload { portrait, image };
                        picker.error = None;
                    },
                    Err(error) => picker.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The portrait row: a large preview, the samples, Upload… and Shuffle.
    pub(super) fn portrait_picker(
        &self,
        picker: &Picker,
        picker_of: PickerOf,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = match picker.choice {
            Choice::Sample(ix) => Some(ix),
            Choice::Upload { .. } => None,
        };
        let thumbs = (0..SAMPLES.len()).map(|ix| {
            let on = selected == Some(ix);
            div()
                .id(("portrait-sample", ix))
                .flex_none()
                .size(px(36.0))
                .rounded(px(8.0))
                .overflow_hidden()
                .cursor_pointer()
                .border_2()
                .border_color(if on { brand::fox_orange() } else { gpui::transparent_black() })
                .hover(|style| style.opacity(0.85))
                .child(img(sample_image(ix)).size_full().rounded(px(6.0)).object_fit(ObjectFit::Cover))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let picker = picker_of(this);
                    picker.choice = Choice::Sample(ix);
                    picker.error = None;
                    cx.notify();
                }))
        });
        div()
            .flex()
            .gap_3()
            .items_center()
            .child(
                div()
                    .flex_none()
                    .size(px(88.0))
                    .rounded(px(18.0))
                    .overflow_hidden()
                    .border_1()
                    .border_color(theme.border)
                    .child(img(picker.preview()).size_full().rounded(px(18.0)).object_fit(ObjectFit::Cover)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .on_children_prepainted(|bounds, _, _| {
                                crate::probe::record_all("portrait-sample-", &bounds)
                            })
                            .children(thumbs),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .items_center()
                            .on_children_prepainted(|bounds, _, _| {
                                crate::probe::record_all("portrait-action-", &bounds)
                            })
                            .child(
                                Button::new("portrait-upload", "Upload…")
                                    .variant(ButtonVariant::Outline)
                                    .size(ButtonSize::Sm)
                                    .leading(icon(ARROW_UP_FROM_LINE).size(px(14.0)).text_color(theme.foreground))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.upload_portrait(picker_of, window, cx)
                                    })),
                            )
                            .child(
                                Tooltip::new("portrait-shuffle-tip", "Another sample fox").trigger(
                                    Button::new("portrait-shuffle", "")
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Sm)
                                        .icon_only()
                                        .leading(icon(ROTATE_CW).size(px(14.0)).text_color(theme.foreground))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            picker_of(this).shuffle();
                                            cx.notify();
                                        })),
                                ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child("PNG, JPEG or WebP, up to 5 MB"),
                            ),
                    )
                    .when_some(picker.error.clone(), |this, error| {
                        this.child(div().text_xs().text_color(theme.destructive).child(error))
                    }),
            )
            .into_any_element()
    }

    pub(super) fn open_choose_portrait(&mut self, fox: String, cx: &mut Context<Self>) {
        let picker = Picker::new(self.current_company(), Some(&fox));
        self.choose_portrait = ChoosePortrait { open: true, fox, picker, busy: false };
        cx.notify();
    }

    fn save_portrait(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(company) = self.current_company() else { return };
        let company_path = company.path.clone();
        let fox_name = self.choose_portrait.fox.clone();
        let portrait = self.choose_portrait.picker.portrait();
        let root = self.root.clone();
        self.choose_portrait.busy = true;
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            let path = fox::set_portrait(&company_path, &fox_name, &portrait)?;
            let companies = data::load(root);
            let git = data::statuses(&companies);
            Ok::<_, String>((path, companies, git))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.choose_portrait.busy = false;
                match result {
                    Ok((path, companies, git)) => {
                        // The same file name may now hold another image.
                        ImageSource::from(path).remove_asset(cx);
                        this.choose_portrait.open = false;
                        this.apply(companies, git, cx);
                    },
                    Err(error) => this.choose_portrait.picker.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The header avatar, which opens "Choose portrait" for the fox.
    pub(super) fn choose_portrait_dialog(
        &self,
        fox: &str,
        trigger: AnyElement,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = &self.choose_portrait;
        let open = state.open && state.fox == fox;
        let fox_name = fox.to_string();
        let footer = div()
            .flex()
            .gap_2()
            .on_children_prepainted(|bounds, _, _| crate::probe::record_all("cp-footer-", &bounds))
            .child(Button::new("cp-cancel", "Cancel").variant(ButtonVariant::Outline).on_click(cx.listener(
                |this, _, _, cx| {
                    this.choose_portrait.open = false;
                    cx.notify();
                },
            )))
            .child(
                Button::new("cp-save", if state.busy { "Saving…" } else { "Use portrait" })
                    .disabled(state.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.save_portrait(window, cx))),
            );
        let body: AnyElement = if open {
            self.portrait_picker(&state.picker, |this| &mut this.choose_portrait.picker, theme, cx)
        } else {
            div().into_any_element()
        };
        Dialog::new("choose-portrait", open)
            .trigger(trigger)
            .width(px(480.0))
            .title(format!("Portrait for {fox}"))
            .description("Saved in the fox's folder as portrait.png, .jpg or .webp.")
            .on_open_change(cx.listener(move |this, open: &bool, _, cx| {
                if *open {
                    this.open_choose_portrait(fox_name.clone(), cx);
                } else {
                    this.choose_portrait.open = false;
                    cx.notify();
                }
            }))
            .child(body)
            .footer(footer)
            .into_any_element()
    }
}

fn load_upload(path: PathBuf) -> Result<Portrait, String> {
    let portrait = Portrait::from_file(&path)?;
    // Refuse files that only start like an image.
    image::load_from_memory(&portrait.bytes).map_err(|_| "That file isn't an image Loomfox can read.".to_string())?;
    Ok(portrait)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uploads_must_be_real_images_under_5_mb() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("fox.png");
        std::fs::write(&good, SAMPLES[0]).unwrap();
        assert_eq!(load_upload(good).unwrap().ext, "png");
        let text = dir.path().join("notes.png");
        std::fs::write(&text, "just text").unwrap();
        assert!(load_upload(text).is_err());
        let fake = dir.path().join("fake.png");
        std::fs::write(&fake, b"\x89PNG\r\n\x1a\nnot really").unwrap();
        assert!(load_upload(fake).is_err());
        let big = dir.path().join("big.png");
        let mut bytes = SAMPLES[0].to_vec();
        bytes.resize(fox::MAX_PORTRAIT_BYTES + 1, 0);
        std::fs::write(&big, bytes).unwrap();
        assert!(load_upload(big).unwrap_err().contains("5 MB"));
    }

    #[test]
    fn shuffle_prefers_unworn_samples() {
        let mut picker = Picker { choice: Choice::Sample(0), taken: (1..SAMPLES.len() - 1).collect(), error: None };
        for _ in 0..20 {
            picker.shuffle();
            let Choice::Sample(ix) = picker.choice else { panic!() };
            assert!(ix == 0 || ix == SAMPLES.len() - 1);
        }
    }
}
