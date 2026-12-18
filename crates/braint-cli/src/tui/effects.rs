use ratatui::style::{Color, Style};
use tachyonfx::{Effect, Interpolation, fx, fx::EvolveSymbolSet, pattern::RadialPattern};

/// Keys for tachyonfx's EffectManager — unique effects replace prior ones with same key.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum EffectId {
    #[default]
    OverlayOpen,
    HelpOpen,
    TabChange,
}

/// One-shot evolve-into reveal for overlays (detail / help).
pub fn overlay_open_effect() -> Effect {
    let style = Style::default()
        .fg(Color::from_u32(0x32302F))
        .bg(Color::from_u32(0x1D2021));
    let pattern = RadialPattern::center().with_transition_width(20.0);
    fx::evolve_into(
        (EvolveSymbolSet::Shaded, style),
        (1500, Interpolation::CubicOut),
    )
    .with_pattern(pattern)
}

/// One-shot tab-change: dissolve then coalesce.
pub fn tab_change_effect() -> Effect {
    fx::sequence(&[
        fx::dissolve((80, Interpolation::CircOut)),
        fx::coalesce((120, Interpolation::CircIn)),
    ])
}
