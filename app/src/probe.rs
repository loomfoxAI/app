//! Where named elements were last laid out, so the screenshot checks can click them with real
//! mouse events. Records nothing unless built with the `screenshot` feature.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{Bounds, Pixels};

thread_local! {
    static BOUNDS: RefCell<HashMap<String, Bounds<Pixels>>> = RefCell::default();
}

pub fn record(name: impl Into<String>, bounds: Bounds<Pixels>) {
    if cfg!(feature = "screenshot") {
        BOUNDS.with(|map| map.borrow_mut().insert(name.into(), bounds));
    }
}

/// Records each child's bounds as `{prefix}{index}`; for `on_children_prepainted`.
pub fn record_all(prefix: &str, bounds: &[Bounds<Pixels>]) {
    for (ix, bounds) in bounds.iter().enumerate() {
        record(format!("{prefix}{ix}"), *bounds);
    }
}

#[cfg_attr(not(feature = "screenshot"), allow(dead_code))]
pub fn get(name: &str) -> Option<Bounds<Pixels>> {
    BOUNDS.with(|map| map.borrow().get(name).copied())
}

#[cfg_attr(not(feature = "screenshot"), allow(dead_code))]
pub fn names(prefix: &str) -> Vec<String> {
    let mut names: Vec<String> =
        BOUNDS.with(|map| map.borrow().keys().filter(|name| name.starts_with(prefix)).cloned().collect());
    names.sort();
    names
}
