//! Ergonomic Material 3 desktop banner builders bound to
//! [`weave_desktop::Action`].

use surface_app::View;
use surface_material::{
    BannerAction, BannerOptions, BannerSeverity, Density, MaterialSymbol, Theme, VectorIcon,
    shape::LayoutDirection,
};
use weave_desktop::Action;

/// Create a [`BannerAction`] bound to a [`weave_desktop::Action`] with a
/// caller-controlled stable `id`.
pub fn banner_action<'a>(
    id: &'a str,
    label: &'a str,
    on_press: Action,
) -> BannerAction<'a, Action> {
    BannerAction::new(id, label, on_press)
}

/// Render a Material 3 banner directly from [`BannerOptions`], `0..=2`
/// [`BannerAction`]s, and an optional dismiss [`Action`].
pub fn banner<'a>(
    theme: &Theme,
    options: BannerOptions<'a>,
    actions: impl IntoIterator<Item = BannerAction<'a, Action>>,
    on_dismiss: Option<Action>,
) -> View<Action> {
    theme.banner(options, actions, on_dismiss)
}

/// Fluent builder for a Material 3 desktop banner wrapping [`Theme::banner`].
///
/// Honors severity roles, optional leading icon override, supporting message,
/// up to two action buttons with caller-specified IDs, optional dismiss control
/// (`{id}-dismiss`), and two-tier [`Density`] scaling.
pub struct BannerView<'a> {
    options: BannerOptions<'a>,
    actions: Vec<BannerAction<'a, Action>>,
    on_dismiss: Option<Action>,
}

impl<'a> BannerView<'a> {
    /// Start a banner with stable container `id` and primary supporting `message`.
    pub fn new(id: &'a str, message: &'a str) -> Self {
        Self {
            options: BannerOptions::new(id, message),
            actions: Vec::new(),
            on_dismiss: None,
        }
    }

    /// Add an optional concise title above the message.
    pub fn title(mut self, title: &'a str) -> Self {
        self.options = self.options.with_title(title);
        self
    }

    /// Set the semantic [`BannerSeverity`] (`Info`, `Success`, `Warning`, `Error`).
    pub fn severity(mut self, severity: BannerSeverity) -> Self {
        self.options = self.options.with_severity(severity);
        self
    }

    /// Override the leading severity icon using a built-in [`MaterialSymbol`].
    pub fn symbol(mut self, symbol: MaterialSymbol) -> Self {
        self.options = self.options.with_icon(symbol.icon());
        self
    }

    /// Override the leading severity icon with a custom [`VectorIcon`].
    pub fn icon(mut self, icon: &'a VectorIcon) -> Self {
        self.options = self.options.with_icon(icon);
        self
    }

    /// Customize the accessible label for the dismiss button (defaults to `"Dismiss"`).
    pub fn dismiss_label(mut self, label: &'a str) -> Self {
        self.options = self.options.with_dismiss_label(label);
        self
    }

    /// Set layout direction (`LeftToRight` or `RightToLeft`).
    pub fn direction(mut self, direction: LayoutDirection) -> Self {
        self.options = self.options.with_direction(direction);
        self
    }

    /// Override the theme's [`Density`] for this banner alone.
    pub fn density(mut self, density: Density) -> Self {
        self.options = self.options.with_density(density);
        self
    }

    /// Append an enabled text action button with caller-controlled `id`.
    pub fn action(mut self, id: &'a str, label: &'a str, on_press: Action) -> Self {
        self.actions.push(BannerAction::new(id, label, on_press));
        self
    }

    /// Append a text action button that can be conditionally disabled.
    pub fn action_with_disabled(
        mut self,
        id: &'a str,
        label: &'a str,
        disabled: bool,
        on_press: Action,
    ) -> Self {
        self.actions
            .push(BannerAction::new(id, label, on_press).with_disabled(disabled));
        self
    }

    /// Attach a dismiss action rendered at `{id}-dismiss`.
    pub fn on_dismiss(mut self, on_dismiss: Action) -> Self {
        self.on_dismiss = Some(on_dismiss);
        self
    }

    /// Build the Material 3 banner [`View<Action>`].
    pub fn build(self, theme: &Theme) -> View<Action> {
        theme.banner(self.options, self.actions, self.on_dismiss)
    }
}
