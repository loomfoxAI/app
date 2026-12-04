//! A row's tabs, in panes: a tree of splits whose leaves are panes, each with its own tabs and
//! active tab. One pane is focused; new tabs open there. The shape (not the tabs themselves)
//! is saved per row, so a relaunch puts restored sessions back in their panes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub type PaneId = u32;

/// The smallest share of a split either side keeps.
pub const MIN_RATIO: f32 = 0.15;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Axis {
    /// Side by side: split right.
    Row,
    /// One above the other: split down.
    Column,
}

/// Where a tab dropped on a pane goes: into it, or into a new pane at one of its edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Center,
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    /// Where a tab dragged over a pane would go, after Orca's drop zones: the outer fifth of the
    /// pane's width on either side splits left or right; under the tab strip, the top and bottom
    /// fifth of the body split up or down, and the rest joins the pane. `x` is a fraction of the
    /// pane's width; `body_y` a fraction of the body's height, None over the tab strip (which
    /// reorders instead: no zone).
    pub fn at(x: f32, body_y: Option<f32>) -> Option<Edge> {
        const EDGE: f32 = 0.2;
        if x < EDGE {
            return Some(Edge::Left);
        }
        if x > 1.0 - EDGE {
            return Some(Edge::Right);
        }
        let y = body_y?;
        Some(if y < EDGE {
            Edge::Top
        } else if y > 1.0 - EDGE {
            Edge::Bottom
        } else {
            Edge::Center
        })
    }

    fn split(self) -> Option<(Axis, bool)> {
        match self {
            Edge::Center => None,
            Edge::Left => Some((Axis::Row, false)),
            Edge::Right => Some((Axis::Row, true)),
            Edge::Top => Some((Axis::Column, false)),
            Edge::Bottom => Some((Axis::Column, true)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(PaneId),
    Split { axis: Axis, ratio: f32, first: Box<Node>, second: Box<Node> },
}

impl Node {
    fn panes(&self, out: &mut Vec<PaneId>) {
        match self {
            Node::Leaf(id) => out.push(*id),
            Node::Split { first, second, .. } => {
                first.panes(out);
                second.panes(out);
            },
        }
    }

    /// Replaces the leaf `id` with what `f` makes of it. True if found.
    fn replace_leaf(&mut self, id: PaneId, f: &mut dyn FnMut(Node) -> Node) -> bool {
        match self {
            Node::Leaf(leaf) if *leaf == id => {
                let old = std::mem::replace(self, Node::Leaf(id));
                *self = f(old);
                true
            },
            Node::Leaf(_) => false,
            Node::Split { first, second, .. } => first.replace_leaf(id, f) || second.replace_leaf(id, f),
        }
    }

    /// The tree without leaf `id`: its sibling takes its parent's place.
    fn without(self, id: PaneId) -> Option<Node> {
        match self {
            Node::Leaf(leaf) if leaf == id => None,
            Node::Leaf(_) => Some(self),
            Node::Split { axis, ratio, first, second } => match (first.without(id), second.without(id)) {
                (Some(first), Some(second)) => {
                    Some(Node::Split { axis, ratio, first: Box::new(first), second: Box::new(second) })
                },
                (Some(only), None) | (None, Some(only)) => Some(only),
                (None, None) => None,
            },
        }
    }

    /// The split at `path` (0 = first child, 1 = second, from the root).
    fn split_at(&mut self, path: &[u8]) -> Option<&mut Node> {
        match path.split_first() {
            None => matches!(self, Node::Split { .. }).then_some(self),
            Some((step, rest)) => match self {
                Node::Split { first, second, .. } => {
                    if *step == 0 {
                        first.split_at(rest)
                    } else {
                        second.split_at(rest)
                    }
                },
                Node::Leaf(_) => None,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pane<T> {
    pub tabs: Vec<T>,
    pub active: usize,
}

impl<T> Pane<T> {
    fn new() -> Self {
        Self { tabs: Vec::new(), active: 0 }
    }

    pub fn active_tab(&self) -> Option<&T> {
        self.tabs.get(self.active)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut T> {
        self.tabs.get_mut(self.active)
    }

    pub fn push(&mut self, tab: T) {
        self.tabs.push(tab);
        self.active = self.tabs.len() - 1;
    }

    pub fn insert(&mut self, at: usize, tab: T) {
        let at = at.min(self.tabs.len());
        self.tabs.insert(at, tab);
        self.active = at;
    }

    /// Takes tab `ix` out; the active tab stays the same tab where it can, else its neighbour.
    pub fn remove(&mut self, ix: usize) -> Option<T> {
        if ix >= self.tabs.len() {
            return None;
        }
        let tab = self.tabs.remove(ix);
        if self.active > ix || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        Some(tab)
    }

    /// Moves tab `from` to index `to` (as counted before the move).
    pub fn reorder(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() {
            return;
        }
        let active_is_moved = self.active == from;
        let tab = self.tabs.remove(from);
        let to = if to > from { to - 1 } else { to }.min(self.tabs.len());
        self.tabs.insert(to, tab);
        if active_is_moved {
            self.active = to;
        } else {
            // The active tab stays the same tab.
            if from < self.active && to >= self.active {
                self.active -= 1;
            } else if from > self.active && to <= self.active {
                self.active += 1;
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout<T> {
    pub root: Node,
    pub panes: BTreeMap<PaneId, Pane<T>>,
    pub focused: PaneId,
    next: PaneId,
}

impl<T> Default for Layout<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Layout<T> {
    pub fn new() -> Self {
        Self { root: Node::Leaf(0), panes: BTreeMap::from([(0, Pane::new())]), focused: 0, next: 1 }
    }

    /// Panes in reading order (left to right, top to bottom).
    pub fn order(&self) -> Vec<PaneId> {
        let mut out = Vec::new();
        self.root.panes(&mut out);
        out
    }

    pub fn focused(&self) -> &Pane<T> {
        &self.panes[&self.focused]
    }

    pub fn focused_mut(&mut self) -> &mut Pane<T> {
        self.panes.get_mut(&self.focused).expect("the focused pane exists")
    }

    pub fn pane(&self, id: PaneId) -> Option<&Pane<T>> {
        self.panes.get(&id)
    }

    pub fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane<T>> {
        self.panes.get_mut(&id)
    }

    /// Every tab, pane by pane.
    pub fn tabs(&self) -> impl Iterator<Item = &T> {
        self.panes.values().flat_map(|pane| pane.tabs.iter())
    }

    pub fn is_split(&self) -> bool {
        self.panes.len() > 1
    }

    /// A new empty pane beside `id` (after it when `after`), focused. None if `id` isn't here.
    pub fn split(&mut self, id: PaneId, axis: Axis, after: bool) -> Option<PaneId> {
        if !self.panes.contains_key(&id) {
            return None;
        }
        let new = self.next;
        self.next += 1;
        self.root.replace_leaf(id, &mut |old| {
            let (first, second) = if after { (old, Node::Leaf(new)) } else { (Node::Leaf(new), old) };
            Node::Split { axis, ratio: 0.5, first: Box::new(first), second: Box::new(second) }
        });
        self.panes.insert(new, Pane::new());
        self.focused = new;
        Some(new)
    }

    /// Closes pane `id` and its tabs (returned, for the caller to end). The last pane stays.
    pub fn close_pane(&mut self, id: PaneId) -> Vec<T> {
        if self.panes.len() <= 1 || !self.panes.contains_key(&id) {
            return Vec::new();
        }
        let order = self.order();
        let at = order.iter().position(|pane| *pane == id).unwrap_or(0);
        let root = std::mem::replace(&mut self.root, Node::Leaf(id));
        self.root = root.without(id).expect("another pane remains");
        let pane = self.panes.remove(&id).expect("checked above");
        if self.focused == id {
            // The pane before it, else the one that took its place.
            let order = self.order();
            self.focused = order[at.saturating_sub(1).min(order.len() - 1)];
        }
        pane.tabs
    }

    /// Takes tab `ix` out of pane `id`; a pane left empty closes (unless it is the only one).
    pub fn take(&mut self, id: PaneId, ix: usize) -> Option<T> {
        let tab = self.panes.get_mut(&id)?.remove(ix)?;
        if self.panes[&id].tabs.is_empty() && self.panes.len() > 1 {
            self.close_pane(id);
        }
        Some(tab)
    }

    /// Moves tab `ix` of pane `from` onto pane `to`: into it at `index` (its end when None) for
    /// [`Edge::Center`], else into a new pane on that edge. The tab ends up focused.
    pub fn move_tab(&mut self, from: PaneId, ix: usize, to: PaneId, edge: Edge, index: Option<usize>) -> bool {
        if !self.panes.contains_key(&to) || self.panes.get(&from).is_none_or(|pane| ix >= pane.tabs.len()) {
            return false;
        }
        match edge.split() {
            None if from == to => {
                let pane = self.panes.get_mut(&from).expect("checked above");
                let to_index = index.unwrap_or(pane.tabs.len());
                pane.reorder(ix, to_index);
                self.focused = from;
            },
            None => {
                let tab = self.take(from, ix).expect("checked above");
                let pane = self.panes.get_mut(&to).expect("closing `from` leaves `to`");
                pane.insert(index.unwrap_or(pane.tabs.len()), tab);
                self.focused = to;
            },
            Some((axis, after)) => {
                // Splitting a pane with its only tab would leave nothing behind: nothing to do.
                if from == to && self.panes[&from].tabs.len() == 1 {
                    return false;
                }
                let tab = self.panes.get_mut(&from).expect("checked above").remove(ix).expect("checked above");
                let new = self.split(to, axis, after).expect("checked above");
                self.panes.get_mut(&new).expect("just made").push(tab);
                if self.panes[&from].tabs.is_empty() {
                    self.close_pane(from);
                }
                self.focused = new;
            },
        }
        true
    }

    /// Sets the share of the split at `path` (see [`Node::split_at`]) its first side gets.
    pub fn set_ratio(&mut self, path: &[u8], ratio: f32) {
        if let Some(Node::Split { ratio: old, .. }) = self.root.split_at(path) {
            *old = ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO);
        }
    }

    /// The pane after `id` in reading order, wrapping; for "Move to other pane".
    pub fn next_pane(&self, id: PaneId) -> Option<PaneId> {
        let order = self.order();
        let at = order.iter().position(|pane| *pane == id)?;
        (order.len() > 1).then(|| order[(at + 1) % order.len()])
    }

    /// The shape, with each tab as the key `key` gives it (tabs without one aren't kept).
    pub fn save(&self, key: impl Fn(&T) -> Option<String>) -> Saved {
        fn node(tree: &Node) -> SavedNode {
            match tree {
                Node::Leaf(id) => SavedNode::Pane { id: *id },
                Node::Split { axis, ratio, first, second } => SavedNode::Split {
                    axis: *axis,
                    ratio: *ratio,
                    first: Box::new(node(first)),
                    second: Box::new(node(second)),
                },
            }
        }
        Saved {
            root: node(&self.root),
            panes: self
                .panes
                .iter()
                .map(|(id, pane)| SavedPane {
                    id: *id,
                    tabs: pane.tabs.iter().filter_map(&key).collect(),
                    active: pane.active_tab().and_then(&key),
                })
                .collect(),
            focused: self.focused,
        }
    }

    /// The saved shape, with no tabs yet: [`Layout::place`] puts each tab where it was.
    pub fn restore(saved: &Saved) -> Self {
        fn node(saved: &SavedNode, ids: &mut Vec<PaneId>) -> Node {
            match saved {
                SavedNode::Pane { id } => {
                    ids.push(*id);
                    Node::Leaf(*id)
                },
                SavedNode::Split { axis, ratio, first, second } => Node::Split {
                    axis: *axis,
                    ratio: ratio.clamp(MIN_RATIO, 1.0 - MIN_RATIO),
                    first: Box::new(node(first, ids)),
                    second: Box::new(node(second, ids)),
                },
            }
        }
        let mut ids = Vec::new();
        let root = node(&saved.root, &mut ids);
        let unique = {
            let mut sorted = ids.clone();
            sorted.sort_unstable();
            sorted.dedup();
            sorted.len() == ids.len()
        };
        if ids.is_empty() || !unique {
            return Self::new();
        }
        let next = ids.iter().max().copied().unwrap_or(0) + 1;
        let focused = if ids.contains(&saved.focused) { saved.focused } else { ids[0] };
        Self { root, panes: ids.into_iter().map(|id| (id, Pane::new())).collect(), focused, next }
    }

    /// Puts `tab` (keyed `key`) where `saved` had it, in its saved order among the tabs already
    /// back (`key_of` keys those); a tab it doesn't know goes to the end of the focused pane.
    pub fn place(&mut self, saved: &Saved, key: Option<&str>, tab: T, key_of: impl Fn(&T) -> Option<String>) {
        let home = key.and_then(|key| {
            saved
                .panes
                .iter()
                .find(|pane| pane.tabs.iter().any(|other| other == key) && self.panes.contains_key(&pane.id))
        });
        let Some((home, key)) = home.zip(key) else {
            self.focused_mut().push(tab);
            return;
        };
        let rank = |key: &str| home.tabs.iter().position(|other| other == key).unwrap_or(usize::MAX);
        let mine = rank(key);
        let pane = self.panes.get_mut(&home.id).expect("checked above");
        let at = pane.tabs.iter().filter(|other| key_of(other).is_some_and(|other| rank(&other) < mine)).count();
        let active_key = pane.active_tab().and_then(&key_of);
        pane.tabs.insert(at, tab);
        // The saved active tab wins; otherwise the active tab stays the same tab.
        pane.active = if home.active.as_deref() == Some(key) {
            at
        } else {
            let saved_active = home.active.as_deref();
            pane.tabs
                .iter()
                .position(|tab| key_of(tab).as_deref() == saved_active && saved_active.is_some())
                .or_else(|| {
                    active_key
                        .as_deref()
                        .and_then(|active| pane.tabs.iter().position(|tab| key_of(tab).as_deref() == Some(active)))
                })
                .unwrap_or(at)
        };
    }

    /// Closes the panes that got no tab back (when restoring is done).
    pub fn prune(&mut self) {
        let empty: Vec<PaneId> = self.order().into_iter().filter(|id| self.panes[id].tabs.is_empty()).collect();
        for id in empty {
            if self.panes.len() > 1 {
                self.close_pane(id);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum SavedNode {
    Pane { id: PaneId },
    Split { axis: Axis, ratio: f32, first: Box<SavedNode>, second: Box<SavedNode> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedPane {
    pub id: PaneId,
    pub tabs: Vec<String>,
    pub active: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub root: SavedNode,
    pub panes: Vec<SavedPane>,
    pub focused: PaneId,
}

impl Saved {
    /// One pane, nothing to put back.
    pub fn is_trivial(&self) -> bool {
        matches!(self.root, SavedNode::Pane { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs(layout: &Layout<&'static str>) -> Vec<Vec<&'static str>> {
        layout.order().into_iter().map(|id| layout.panes[&id].tabs.clone()).collect()
    }

    #[test]
    fn splitting_moving_and_closing_panes() {
        let mut layout = Layout::new();
        layout.focused_mut().push("zsh");
        layout.focused_mut().push("Claude Code");
        layout.focused_mut().push("notes.md");
        // Drag Claude Code to the right edge: a new pane on the right, focused.
        assert!(layout.move_tab(0, 1, 0, Edge::Right, None));
        assert_eq!(tabs(&layout), [vec!["zsh", "notes.md"], vec!["Claude Code"]]);
        assert_eq!(layout.focused, 1);
        // Into the middle of the left pane, at the front.
        assert!(layout.move_tab(1, 0, 0, Edge::Center, Some(0)));
        assert_eq!(tabs(&layout), [vec!["Claude Code", "zsh", "notes.md"]], "the emptied pane closed");
        assert!(!layout.is_split());
        // A pane's only tab can't split off its own pane.
        layout.split(0, Axis::Column, true);
        let lower = layout.focused;
        layout.pane_mut(lower).unwrap().push("Codex");
        assert!(!layout.move_tab(lower, 0, lower, Edge::Bottom, None));
        assert_eq!(layout.next_pane(0), Some(lower));
        assert_eq!(layout.close_pane(lower), ["Codex"]);
        assert_eq!(layout.focused, 0);
        assert!(layout.close_pane(0).is_empty(), "the last pane stays");
    }

    #[test]
    fn reordering_keeps_the_active_tab() {
        let mut pane = Pane { tabs: vec!["a", "b", "c", "d"], active: 2 };
        pane.reorder(0, 4);
        assert_eq!((pane.tabs.clone(), pane.active), (vec!["b", "c", "d", "a"], 1));
        pane.reorder(1, 0);
        assert_eq!((pane.tabs.clone(), pane.active), (vec!["c", "b", "d", "a"], 0));
        pane.reorder(3, 1);
        assert_eq!((pane.tabs.clone(), pane.active), (vec!["c", "a", "b", "d"], 0));
        assert_eq!(pane.remove(0), Some("c"));
        assert_eq!(pane.active, 0);
    }

    #[test]
    fn tabs_coming_back_in_any_order_keep_their_saved_order() {
        let mut layout = Layout::new();
        for tab in ["s1", "s2", "s3"] {
            layout.focused_mut().push(tab);
        }
        layout.focused_mut().active = 1;
        let key = |tab: &&str| Some(tab.to_string());
        let saved = layout.save(key);
        let mut back = Layout::restore(&saved);
        for tab in ["s3", "s2", "s1"] {
            back.place(&saved, Some(tab), tab, key);
        }
        assert_eq!(tabs(&back), [vec!["s1", "s2", "s3"]]);
        assert_eq!(back.focused().active_tab(), Some(&"s2"));
    }

    #[test]
    fn drop_zones() {
        assert_eq!(Edge::at(0.5, Some(0.5)), Some(Edge::Center));
        assert_eq!(Edge::at(0.1, Some(0.5)), Some(Edge::Left));
        assert_eq!(Edge::at(0.9, None), Some(Edge::Right), "the sides split over the strip too");
        assert_eq!(Edge::at(0.5, None), None, "the strip reorders");
        assert_eq!(Edge::at(0.5, Some(0.1)), Some(Edge::Top));
        assert_eq!(Edge::at(0.6, Some(0.95)), Some(Edge::Bottom));
        assert_eq!(Edge::at(0.19, Some(0.1)), Some(Edge::Left), "sides win over top and bottom");
    }

    #[test]
    fn the_shape_is_saved_and_tabs_go_back_where_they_were() {
        let mut layout = Layout::new();
        for tab in ["s1", "s2", "x", "s3"] {
            layout.focused_mut().push(tab);
        }
        layout.move_tab(0, 1, 0, Edge::Right, None);
        layout.move_tab(0, 2, 1, Edge::Bottom, None);
        layout.set_ratio(&[], 0.7);
        let key = |tab: &&str| tab.starts_with('s').then(|| tab.to_string());
        let saved = layout.save(key);
        let text = serde_json::to_string(&saved).unwrap();
        let saved: Saved = serde_json::from_str(&text).unwrap();
        let mut back = Layout::restore(&saved);
        for tab in ["s3", "s1", "s2", "new"] {
            back.place(&saved, key(&tab).as_deref(), tab, key);
        }
        back.prune();
        // A tab it doesn't know opens in the pane that was focused.
        assert_eq!(tabs(&back), [vec!["s1"], vec!["s2"], vec!["s3", "new"]]);
        assert!(matches!(back.root, Node::Split { ratio, .. } if (ratio - 0.7).abs() < 1e-6));
        // Ratios stay inside their limits.
        back.set_ratio(&[], 0.99);
        assert!(matches!(back.root, Node::Split { ratio, .. } if ratio <= 1.0 - MIN_RATIO));
        // Panes nobody came back to close.
        let mut empty = Layout::<&str>::restore(&saved);
        empty.place(&saved, Some("s2"), "s2", key);
        empty.prune();
        assert_eq!(tabs(&empty), [vec!["s2"]]);
    }
}
