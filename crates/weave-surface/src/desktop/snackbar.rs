//! Reactive FIFO snackbar queue delegating to [`surface_material::SnackbarQueue`]
//! with pointer hover-pause timer suspension.

use std::time::Duration;

use surface_material::{SnackbarDuration, SnackbarId, SnackbarQueue as RawSnackbarQueue};
use weave_desktop::{Action, action};
use weave_reactive::{ReadSignal, WriteSignal, signal};

/// Identifies one notification within a [`SnackbarQueue`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnackbarTicket(SnackbarId);

impl SnackbarTicket {
    /// Numeric identifier suitable for building stable node IDs.
    pub const fn get(self) -> u64 {
        self.0.get()
    }

    /// Underlying [`surface_material::SnackbarId`].
    pub const fn id(self) -> SnackbarId {
        self.0
    }
}

impl From<SnackbarId> for SnackbarTicket {
    fn from(id: SnackbarId) -> Self {
        Self(id)
    }
}

/// Wraps `RawSnackbarQueue<T>` behind a monotonic virtual clock that freezes
/// while the pointer hovers over an active timed snackbar, avoiding any
/// duplicated FIFO / duration / actionable rules.
struct QueueInner<T> {
    raw: RawSnackbarQueue<T>,
    last_real_time: Duration,
    virtual_time: Duration,
    hovered: bool,
}

impl<T> Default for QueueInner<T> {
    fn default() -> Self {
        Self {
            raw: RawSnackbarQueue::default(),
            last_real_time: Duration::ZERO,
            virtual_time: Duration::ZERO,
            hovered: false,
        }
    }
}

impl<T> QueueInner<T> {
    fn advance_clock(&mut self, now: Duration) -> bool {
        if now < self.last_real_time {
            return false;
        }
        let delta = now.saturating_sub(self.last_real_time);
        self.last_real_time = now;
        if !self.hovered {
            self.virtual_time = self.virtual_time.saturating_add(delta);
        }
        true
    }

    fn real_deadline(&self) -> Option<Duration> {
        if self.hovered {
            return None;
        }
        let raw_deadline = self.raw.deadline()?;
        let remaining = raw_deadline.saturating_sub(self.virtual_time);
        self.last_real_time.checked_add(remaining)
    }
}

/// Reactive FIFO snackbar queue showing at most one notification at a time,
/// backed by [`surface_material::SnackbarQueue`] with pointer hover-pause
/// support so timed snackbars never disappear while the user hovers over them.
pub struct SnackbarQueue<T: 'static> {
    read: ReadSignal<QueueInner<T>>,
    write: WriteSignal<QueueInner<T>>,
}

impl<T: 'static> Clone for SnackbarQueue<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for SnackbarQueue<T> {}

impl<T: 'static> Default for SnackbarQueue<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: 'static> SnackbarQueue<T> {
    /// Create an empty reactive snackbar queue.
    pub fn new() -> Self {
        let (read, write) = signal(QueueInner::default());
        Self { read, write }
    }

    /// Enqueue a snackbar notification. Actionable snackbars stay visible until
    /// explicitly acted on or dismissed; passive timed snackbars expire after
    /// `duration` once they reach the front.
    pub fn push(
        &self,
        value: T,
        duration: SnackbarDuration,
        has_action: bool,
        now: Duration,
    ) -> Option<SnackbarTicket> {
        let mut ticket = None;
        self.write.update(|q| {
            if !q.advance_clock(now) {
                return;
            }
            if q.raw.current().is_none() {
                q.hovered = false;
            }
            ticket = q
                .raw
                .push(value, duration, has_action, q.virtual_time)
                .map(SnackbarTicket);
        });
        ticket
    }

    /// Inspect the currently visible snackbar without cloning `T`.
    pub fn current_with<R>(&self, f: impl FnOnce(Option<(SnackbarTicket, &T)>) -> R) -> R {
        self.read.with(|q| {
            let active = q.raw.current().map(|(id, val)| (SnackbarTicket(id), val));
            f(active)
        })
    }

    /// Clone the currently visible snackbar and its [`SnackbarTicket`].
    pub fn current(&self) -> Option<(SnackbarTicket, T)>
    where
        T: Clone,
    {
        self.current_with(|cur| cur.map(|(id, val)| (id, val.clone())))
    }

    /// Number of queued notifications waiting behind the visible snackbar.
    pub fn pending_len(&self) -> usize {
        self.read.with(|q| q.raw.pending_len())
    }

    /// Whether the active timed snackbar is currently paused due to pointer hover.
    pub fn is_paused(&self) -> bool {
        self.read.with(|q| q.hovered && q.raw.deadline().is_some())
    }

    /// Active expiration deadline, or `None` when empty, indefinite, actionable,
    /// or currently hover-paused.
    pub fn deadline(&self) -> Option<Duration> {
        self.read.with(QueueInner::real_deadline)
    }

    /// Pause the active timed snackbar's countdown at `now` (e.g. on pointer enter).
    pub fn pause(&self, now: Duration) -> bool {
        self.set_hovered(true, now)
    }

    /// Resume a hover-paused snackbar's countdown from `now` (e.g. on pointer leave),
    /// preserving the remaining duration captured when paused.
    pub fn resume(&self, now: Duration) -> bool {
        self.set_hovered(false, now)
    }

    /// Update pointer hover state to pause or resume the active snackbar timer.
    pub fn set_hovered(&self, hovered: bool, now: Duration) -> bool {
        let mut changed = false;
        self.write.update(|q| {
            if !q.advance_clock(now) || q.hovered == hovered {
                return;
            }
            q.hovered = hovered;
            changed = q.raw.deadline().is_some();
        });
        changed
    }

    /// Trigger the action on the visible snackbar and advance the queue.
    pub fn act(&self, id: SnackbarTicket, now: Duration) -> Option<T> {
        let mut result = None;
        self.write.update(|q| {
            if !q.advance_clock(now) {
                return;
            }
            result = q.raw.act(id.0, q.virtual_time);
            if result.is_some() {
                q.hovered = false;
            }
        });
        result
    }

    /// Dismiss the matching visible snackbar and advance the queue.
    pub fn dismiss(&self, id: SnackbarTicket, now: Duration) -> Option<T> {
        let mut result = None;
        self.write.update(|q| {
            if !q.advance_clock(now) {
                return;
            }
            result = q.raw.dismiss(id.0, q.virtual_time);
            if result.is_some() {
                q.hovered = false;
            }
        });
        result
    }

    /// Expire the visible timed snackbar if `now` is at or past its deadline.
    /// Does nothing while hover-paused.
    pub fn expire(&self, now: Duration) -> Option<T> {
        let mut result = None;
        self.write.update(|q| {
            if !q.advance_clock(now) || q.hovered {
                return;
            }
            result = q.raw.expire(q.virtual_time);
        });
        result
    }

    /// Build a dismiss [`Action`] for `id` using a caller-provided clock.
    pub fn dismiss_action(
        &self,
        id: SnackbarTicket,
        now: impl Fn() -> Duration + 'static,
    ) -> Action {
        let queue = *self;
        action(move || {
            queue.dismiss(id, now());
        })
    }
}
