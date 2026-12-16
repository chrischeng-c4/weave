//! Reactive search query and roving candidate selection controller for
//! desktop Search Bars, Search Views, and command/tab pickers.

use surface_app::{Key, KeyPress};
use weave_reactive::{ReadSignal, WriteSignal, signal};

/// Result of routing a [`KeyPress`] through [`SearchState::handle_key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchKeyOutcome {
    /// Key was not handled by search navigation.
    Ignored,
    /// Selection moved to the reported candidate index.
    Moved(Option<usize>),
    /// User pressed `Enter` to confirm the reported candidate index.
    Confirm(Option<usize>),
    /// User pressed `Escape`; search was closed and selection reset.
    Dismissed,
}

/// Reactive query text, overlay open flag, and roving candidate index (`up`,
/// `down`, `first`, `last`, `reset`, `selected`) backed by `weave-reactive`.
#[derive(Clone, Copy)]
pub struct SearchState {
    query: (ReadSignal<String>, WriteSignal<String>),
    open: (ReadSignal<bool>, WriteSignal<bool>),
    selected: (ReadSignal<Option<usize>>, WriteSignal<Option<usize>>),
}

impl Default for SearchState {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchState {
    /// Create a fresh search state with an empty query and no active selection.
    pub fn new() -> Self {
        Self {
            query: signal(String::new()),
            open: signal(false),
            selected: signal(None),
        }
    }

    /// Current query string.
    pub fn query(&self) -> String {
        self.query.0.get()
    }

    /// Borrow the current query string without cloning.
    pub fn with_query<R>(&self, f: impl FnOnce(&str) -> R) -> R {
        self.query.0.with(|q| f(q.as_str()))
    }

    /// Update the query text and reset the roving candidate index so stale
    /// indices never outlive filtered results.
    pub fn set_query(&self, query: impl Into<String>) {
        self.query.1.set(query.into());
        self.selected.1.set(None);
    }

    /// Clear the query string and reset the roving candidate index.
    pub fn clear(&self) {
        self.query.1.set(String::new());
        self.selected.1.set(None);
    }

    /// Whether the associated search view/overlay is open.
    pub fn is_open(&self) -> bool {
        self.open.0.get()
    }

    /// Open the search view/overlay.
    pub fn open(&self) {
        self.open.1.set(true);
    }

    /// Close the search view/overlay and reset the roving candidate index.
    pub fn close(&self) {
        self.open.1.set(false);
        self.selected.1.set(None);
    }

    /// Currently highlighted candidate index, if any.
    pub fn selected(&self) -> Option<usize> {
        self.selected.0.get()
    }

    /// Currently highlighted candidate index clamped to `0..count` (`None` when
    /// `count == 0`).
    pub fn selected_clamped(&self, count: usize) -> Option<usize> {
        if count == 0 {
            return None;
        }
        self.selected.0.get().map(|idx| idx.min(count - 1))
    }

    /// Explicitly set the highlighted candidate index.
    pub fn set_selected(&self, index: Option<usize>) {
        self.selected.1.set(index);
    }

    /// Clear the highlighted candidate index.
    pub fn reset(&self) {
        self.selected.1.set(None);
    }

    /// Move selection to the next candidate in `0..count`, wrapping around.
    /// Starts at `0` when nothing is selected; returns `None` when `count == 0`.
    pub fn down(&self, count: usize) -> Option<usize> {
        let next = if count == 0 {
            None
        } else {
            match self.selected.0.get() {
                None => Some(0),
                Some(idx) if idx + 1 < count => Some(idx + 1),
                Some(_) => Some(0),
            }
        };
        self.selected.1.set(next);
        next
    }

    /// Move selection to the previous candidate in `0..count`, wrapping around.
    /// Starts at `count - 1` when nothing is selected; returns `None` when `count == 0`.
    pub fn up(&self, count: usize) -> Option<usize> {
        let next = if count == 0 {
            None
        } else {
            match self.selected.0.get() {
                None | Some(0) => Some(count - 1),
                Some(idx) => Some((idx.min(count - 1)).saturating_sub(1)),
            }
        };
        self.selected.1.set(next);
        next
    }

    /// Jump selection to the first candidate (`0`), or `None` when `count == 0`.
    pub fn first(&self, count: usize) -> Option<usize> {
        let next = (count > 0).then_some(0);
        self.selected.1.set(next);
        next
    }

    /// Jump selection to the last candidate (`count - 1`), or `None` when `count == 0`.
    pub fn last(&self, count: usize) -> Option<usize> {
        let next = count.checked_sub(1);
        self.selected.1.set(next);
        next
    }

    /// Route `ArrowDown`, `ArrowUp`, `Home`, `End`, `Enter`, and `Escape`
    /// presses against `count` filtered candidates.
    pub fn handle_key(&self, press: &KeyPress, count: usize) -> SearchKeyOutcome {
        if press.modifiers.control || press.modifiers.alt || press.modifiers.meta {
            return SearchKeyOutcome::Ignored;
        }
        match press.key {
            Key::ArrowDown if !press.modifiers.shift => SearchKeyOutcome::Moved(self.down(count)),
            Key::ArrowUp if !press.modifiers.shift => SearchKeyOutcome::Moved(self.up(count)),
            Key::Home if !press.modifiers.shift => SearchKeyOutcome::Moved(self.first(count)),
            Key::End if !press.modifiers.shift => SearchKeyOutcome::Moved(self.last(count)),
            Key::Enter if !press.modifiers.shift => {
                SearchKeyOutcome::Confirm(self.selected_clamped(count))
            }
            Key::Escape => {
                self.close();
                SearchKeyOutcome::Dismissed
            }
            _ => SearchKeyOutcome::Ignored,
        }
    }

    /// Return indices of `items` whose label matches the current trimmed query
    /// case-insensitively (all indices when the query is blank).
    pub fn filter_indices<T>(&self, items: &[T], label: impl Fn(&T) -> &str) -> Vec<usize> {
        self.with_query(|raw| {
            let needle = raw.trim().to_lowercase();
            items
                .iter()
                .enumerate()
                .filter_map(|(idx, item)| {
                    if needle.is_empty() || label(item).to_lowercase().contains(&needle) {
                        Some(idx)
                    } else {
                        None
                    }
                })
                .collect()
        })
    }
}
