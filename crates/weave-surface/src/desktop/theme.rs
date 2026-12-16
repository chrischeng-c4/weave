//! Ergonomic Material 3 desktop theme defaulting to Expressive motion and
//! `TargetMode::Auto`, with configurable two-tier [`Density`] (`0..-3`) and
//! optional reactive density state ([`ReactiveDesktopTheme`]).

use std::ops::Deref;

use surface::Color;
use surface_material::{ColorScheme, Density, TargetMode, Theme, motion::MotionScheme};
use weave_reactive::{ReadSignal, WriteSignal, signal};

/// Plain `Copy` Material 3 desktop theme wrapper around [`surface_material::Theme`].
///
/// Defaults to [`MotionScheme::Expressive`] and [`TargetMode::Auto`] so
/// fine-pointer desktop controls hug their compact visual bounds while coarse
/// touch pointers retain `48 x 48 dp` hit targets. Because it holds no
/// thread-local reactive handles, it can be cached in `OnceLock` / static
/// theme tables; for a reactive [`Density`] signal, use
/// [`Self::with_density_signal`] or [`ReactiveDesktopTheme`].
///
/// Implements [`Deref<Target = Theme>`] so every `surface_material::Theme`
/// builder (buttons, dialogs, data tables, selects, banners, menus, etc.) can
/// be called directly on `&DesktopTheme`.
#[derive(Clone, Copy, Debug)]
pub struct DesktopTheme {
    inner: Theme,
}

impl Default for DesktopTheme {
    fn default() -> Self {
        Self::light(Density::Standard)
    }
}

impl DesktopTheme {
    /// Create a dark Material 3 desktop theme at `density` with
    /// [`MotionScheme::Expressive`] and [`TargetMode::Auto`].
    pub fn dark(density: Density) -> Self {
        Self::from_theme(Theme::dark()).with_density(density)
    }

    /// Create a light Material 3 desktop theme at `density` with
    /// [`MotionScheme::Expressive`] and [`TargetMode::Auto`].
    pub fn light(density: Density) -> Self {
        Self::from_theme(Theme::light()).with_density(density)
    }

    /// Generate a tonal-spot desktop theme from `seed` at `density` with
    /// [`MotionScheme::Expressive`] and [`TargetMode::Auto`].
    pub fn from_seed(seed: Color, dark: bool, density: Density) -> Self {
        Self::from_theme(Theme::from_seed(seed, dark)).with_density(density)
    }

    /// Wrap an existing [`Theme`], normalizing defaults to
    /// [`TargetMode::Auto`] and [`MotionScheme::Expressive`].
    pub fn from_theme(theme: Theme) -> Self {
        Self {
            inner: theme
                .with_target_mode(TargetMode::Auto)
                .with_motion_scheme(MotionScheme::Expressive),
        }
    }

    /// Return a copy configured with `density` (`Standard`, `Comfortable`,
    /// `Compact`, or `Dense`).
    pub fn with_density(mut self, density: Density) -> Self {
        self.inner = self.inner.with_density(density);
        self
    }

    /// Subscribe to a reactive [`ReadSignal<Density>`] and return a copy
    /// configured with its active density.
    pub fn with_density_signal(self, density: ReadSignal<Density>) -> Self {
        self.with_density(density.get())
    }

    /// Return a copy configured with `mode` (`Auto`, `Pointer`, or `Touch`).
    pub fn with_target_mode(mut self, mode: TargetMode) -> Self {
        self.inner = self.inner.with_target_mode(mode);
        self
    }

    /// Tell [`TargetMode::Auto`] whether the host's primary pointer is coarse
    /// (touch) or fine (mouse/trackpad).
    pub fn with_coarse_pointer(mut self, coarse: bool) -> Self {
        self.inner = self.inner.with_coarse_pointer(coarse);
        self
    }

    /// Return a copy configured with `scheme` (`Expressive` or `Standard`).
    pub fn with_motion_scheme(mut self, scheme: MotionScheme) -> Self {
        self.inner = self.inner.with_motion_scheme(scheme);
        self
    }

    /// Replace the full [`ColorScheme`] and dark/light flag while recomputing
    /// every derived [`Theme`] color field (including `disabled`).
    pub fn with_color_scheme(mut self, colors: ColorScheme, dark: bool) -> Self {
        self.inner = self.inner.with_color_scheme(colors, dark);
        self
    }

    /// Customize palette roles in-place while recomputing every derived
    /// [`Theme`] color field (including `disabled`, `primary`, `container`,
    /// `tonal`, `outline`, and `input_container`).
    pub fn with_colors(mut self, customize: impl FnOnce(&mut ColorScheme)) -> Self {
        customize(&mut self.inner.colors);
        self.inner.sync_derived_colors();
        self
    }

    /// Borrow the underlying [`surface_material::Theme`].
    pub const fn theme(&self) -> &Theme {
        &self.inner
    }

    /// Consume this wrapper and return the underlying [`Theme`].
    pub const fn into_theme(self) -> Theme {
        self.inner
    }

    /// Active two-tier Material 3 density scale.
    pub const fn density(&self) -> Density {
        self.inner.density
    }

    /// Active interactive hit-target routing mode.
    pub const fn target_mode(&self) -> TargetMode {
        self.inner.target_mode
    }

    /// Active Material 3 motion physics scheme.
    pub const fn motion_scheme(&self) -> MotionScheme {
        self.inner.motion_scheme
    }

    /// Whether this theme targets dark appearance.
    pub const fn is_dark(&self) -> bool {
        self.inner.is_dark
    }

    /// Borrow the resolved Material 3 [`ColorScheme`].
    pub const fn colors(&self) -> &ColorScheme {
        &self.inner.colors
    }
}

impl Deref for DesktopTheme {
    type Target = Theme;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl AsRef<Theme> for DesktopTheme {
    fn as_ref(&self) -> &Theme {
        &self.inner
    }
}

impl From<DesktopTheme> for Theme {
    fn from(value: DesktopTheme) -> Self {
        value.inner
    }
}

/// Reactive desktop theme controller combining a base [`DesktopTheme`] with a
/// `weave-reactive` `Signal<Density>` so views rebuild automatically whenever
/// the user switches density (`0..-3`).
#[derive(Clone, Copy)]
pub struct ReactiveDesktopTheme {
    base: DesktopTheme,
    density: (ReadSignal<Density>, WriteSignal<Density>),
}

impl ReactiveDesktopTheme {
    /// Create a reactive desktop theme initialized from `base` and its density.
    pub fn new(base: DesktopTheme) -> Self {
        Self {
            base,
            density: signal(base.density()),
        }
    }

    /// Create a reactive dark desktop theme starting at `density`.
    pub fn dark(density: Density) -> Self {
        Self::new(DesktopTheme::dark(density))
    }

    /// Create a reactive light desktop theme starting at `density`.
    pub fn light(density: Density) -> Self {
        Self::new(DesktopTheme::light(density))
    }

    /// Read the active [`Density`] (subscribes the current reactive scope).
    pub fn density(&self) -> Density {
        self.density.0.get()
    }

    /// Update the active [`Density`] and notify subscribed views.
    pub fn set_density(&self, density: Density) {
        self.density.1.set(density);
    }

    /// Access the underlying `(ReadSignal<Density>, WriteSignal<Density>)` pair.
    pub const fn density_signal(&self) -> (ReadSignal<Density>, WriteSignal<Density>) {
        self.density
    }

    /// Resolve a [`DesktopTheme`] snapshot at the active reactive [`Density`].
    pub fn current(&self) -> DesktopTheme {
        self.base.with_density(self.density.0.get())
    }
}
