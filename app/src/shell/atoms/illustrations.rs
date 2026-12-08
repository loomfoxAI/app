//! Loomfox's own illustrations (assets/illustrations, see its README): the first-run flow's art
//! and the small one of the guided empty states. Each sits on a cream panel the colour of its
//! paper, so the art has no visible edge. The @2x files are bundled and drawn at @1x size.

use std::cell::RefCell;
use std::sync::Arc;

use gpui::{AnimationExt, AnyElement, App, Image, ImageFormat, ObjectFit, div, img, prelude::*, px};

use crate::tokens::brand;
use crate::ui::motion;

macro_rules! art {
    ($file:literal) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/illustrations/", $file))
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell) enum Art {
    Welcome,
    PathEntrepreneur,
    PathCoder,
    Agents,
    Hire,
    Project,
    Done,
    Empty,
    Skills,
}

impl Art {
    const ALL: [Art; 9] = [
        Art::Welcome,
        Art::PathEntrepreneur,
        Art::PathCoder,
        Art::Agents,
        Art::Hire,
        Art::Project,
        Art::Done,
        Art::Empty,
        Art::Skills,
    ];

    fn bytes(self) -> &'static [u8] {
        match self {
            Art::Welcome => art!("welcome@2x.png"),
            Art::PathEntrepreneur => art!("path-entrepreneur@2x.png"),
            Art::PathCoder => art!("path-coder@2x.png"),
            Art::Agents => art!("agents@2x.png"),
            Art::Hire => art!("hire@2x.png"),
            Art::Project => art!("project@2x.png"),
            Art::Done => art!("done@2x.png"),
            Art::Empty => art!("empty@2x.png"),
            Art::Skills => art!("skills@2x.png"),
        }
    }

    /// Width over height: 3:2, the path cards 4:3.
    pub fn aspect(self) -> f32 {
        match self {
            Art::PathEntrepreneur | Art::PathCoder => 4.0 / 3.0,
            _ => 3.0 / 2.0,
        }
    }

    pub fn image(self) -> Arc<Image> {
        thread_local! {
            static IMAGES: RefCell<Vec<Arc<Image>>> = const { RefCell::new(Vec::new()) };
        }
        IMAGES.with(|images| {
            let mut images = images.borrow_mut();
            if images.is_empty() {
                images.extend(
                    Art::ALL.iter().map(|art| Arc::new(Image::from_bytes(ImageFormat::Png, art.bytes().to_vec()))),
                );
            }
            images[Art::ALL.iter().position(|art| *art == self).unwrap_or(0)].clone()
        })
    }
}

/// `art`, `width` points wide, on its cream panel (`height` tall, the art centred in it). With a
/// `generation`, the art fades in growing from 98% each time the generation changes.
pub(in crate::shell) fn panel(art: Art, width: f32, height: f32, generation: Option<usize>, cx: &App) -> AnyElement {
    let art_w = width.min(height * art.aspect());
    let picture = move |scale: f32| {
        img(art.image()).w(px(art_w * scale)).h(px(art_w * scale / art.aspect())).object_fit(ObjectFit::Contain)
    };
    let inner = div().size_full().flex().items_center().justify_center();
    let inner = match generation {
        Some(generation) => {
            let reduced = motion::reduced(cx);
            inner
                .with_animation(("art", generation), motion::enter(cx), move |this, t| {
                    // 0.98 → 1, drawn as the art's own size inside the panel that keeps its place.
                    let scale = if reduced { 1.0 } else { 0.98 + 0.02 * t };
                    this.opacity(t).child(picture(scale))
                })
                .into_any_element()
        },
        None => inner.child(picture(1.0)).into_any_element(),
    };
    div()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .rounded(px(12.0))
        .overflow_hidden()
        .bg(brand::cream())
        .child(inner)
        .into_any_element()
}
