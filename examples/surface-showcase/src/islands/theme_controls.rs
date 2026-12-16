//! Live interactive Density (`0 | -1 | -2 | -3`) and Motion (`Expressive | Standard`)
//! control bar island mutating `data-sm-density` and `data-sm-motion` on `<html>`.

use weave::{View, island, signal, view};
use weave_surface::{
    ButtonAction, ButtonAppearance, ButtonOptions, ButtonSize, DENSITY_ATTR, Density, MOTION_ATTR,
    MotionScheme, button, on_event,
};

#[cfg(target_arch = "wasm32")]
fn set_root_attr(name: &str, value: &str) {
    if let Some(root) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    {
        let _ = root.set_attribute(name, value);
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn set_root_attr(_name: &str, _value: &str) {}

#[island]
pub fn ThemeControls() -> View {
    let (density, set_density) = signal(String::from(Density::Standard.as_str()));
    let (motion, set_motion) = signal(String::from(MotionScheme::Expressive.as_str()));

    let make_density_btn = |id: &'static str, label: &'static str, level: Density| {
        let val = level.as_str();
        button(
            ButtonOptions::new(
                id,
                label,
                ButtonAction::Command(on_event(move |_| {
                    set_density.set(String::from(val));
                    set_root_attr(DENSITY_ATTR, val);
                })),
            )
            .appearance(ButtonAppearance::Outlined)
            .size(ButtonSize::Small),
        )
    };

    let make_motion_btn = |id: &'static str, label: &'static str, scheme: MotionScheme| {
        let val = scheme.as_str();
        button(
            ButtonOptions::new(
                id,
                label,
                ButtonAction::Command(on_event(move |_| {
                    set_motion.set(String::from(val));
                    set_root_attr(MOTION_ATTR, val);
                })),
            )
            .appearance(ButtonAppearance::Tonal)
            .size(ButtonSize::Small),
        )
    };

    let d0 = make_density_btn("density-0", "0 Standard", Density::Standard);
    let d1 = make_density_btn("density--1", "-1 Comfortable", Density::Comfortable);
    let d2 = make_density_btn("density--2", "-2 Compact", Density::Compact);
    let d3 = make_density_btn("density--3", "-3 Dense", Density::Dense);

    let m_exp = make_motion_btn("motion-expressive", "Expressive", MotionScheme::Expressive);
    let m_std = make_motion_btn("motion-standard", "Standard", MotionScheme::Standard);

    view! {
        <div
            id="theme-controls-root"
            class="theme-controls-bar"
            on:mount=move |el| {
                #[cfg(target_arch = "wasm32")]
                {
                    let _ = el.set_attribute("data-hydrated", "true");
                    set_root_attr(DENSITY_ATTR, Density::Standard.as_str());
                    set_root_attr(MOTION_ATTR, MotionScheme::Expressive.as_str());
                }
                #[cfg(not(target_arch = "wasm32"))]
                let _ = el;
            }
        >
            <div class="theme-controls-group" role="group" aria-label="Density scale">
                <span class="theme-controls-label">"Density ("<strong id="active-density-value">{density}</strong>"):"</span>
                {d0}
                {d1}
                {d2}
                {d3}
            </div>
            <div class="theme-controls-group" role="group" aria-label="Motion scheme">
                <span class="theme-controls-label">"Motion ("<strong id="active-motion-value">{motion}</strong>"):"</span>
                {m_exp}
                {m_std}
            </div>
        </div>
    }
}
