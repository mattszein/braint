use std::time::Instant;

use ratatui::{
    layout::{Margin, Rect},
    style::{Color, Style},
};
use tachyonfx::{
    CellFilter, ColorSpace, Effect, Interpolation, color_from_hsl, color_to_hsl, fx,
    fx::EvolveSymbolSet, pattern::RadialPattern,
};

/// Keys for tachyonfx's EffectManager — unique effects replace prior ones with same key.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum EffectId {
    #[default]
    BorderGlow,
    OverlayOpen,
    HelpOpen,
    TitlePulse,
    TabChange,
}

// ── ColorCycle ────────────────────────────────────────────────────────────────

/// Smooth interpolated color cycle — matches exabind's ColorCycle<RepeatingCycle>.
#[derive(Clone)]
pub struct ColorCycle(Vec<Color>);

impl ColorCycle {
    pub fn new(initial: Color, stops: &[(usize, Color)]) -> Self {
        let cs = ColorSpace::Hsl;
        let mut colors = vec![initial];
        let mut prev = initial;
        for (len, target) in stops {
            for i in 1..=*len {
                colors.push(cs.lerp(&prev, target, i as f32 / *len as f32));
            }
            prev = *target;
        }
        ColorCycle(colors)
    }

    pub fn color_at(&self, idx: usize) -> &Color {
        &self.0[idx % self.0.len()]
    }
}

/// 6 stops — dark, light, hue-left, desaturated, hue-right, saturated.
/// Stays in accent hue family; light stop reaches toward white/pastel.
pub fn select_category_color_cycle(base_color: Color, length_multiplier: usize) -> ColorCycle {
    let step = 7 * length_multiplier;
    let (h, s, l) = color_to_hsl(&base_color);
    let dark = color_from_hsl(h, s, 40.0);
    let light = color_from_hsl(h, s, 80.0);
    ColorCycle::new(
        base_color,
        &[
            (4 * length_multiplier, dark),
            (2 * length_multiplier, light),
            (
                4 * length_multiplier,
                color_from_hsl((h - 25.0).rem_euclid(360.0), s, (l + 10.0).min(100.0)),
            ),
            (
                step,
                color_from_hsl(h, (s - 20.0).max(0.0), (l + 10.0).min(100.0)),
            ),
            (
                step,
                color_from_hsl((h + 25.0) % 360.0, s, (l + 10.0).min(100.0)),
            ),
            (
                step,
                color_from_hsl(h, (s + 20.0).min(100.0), (l + 10.0).min(100.0)),
            ),
        ],
    )
}

// ── Effect constructors ───────────────────────────────────────────────────────

/// Border effect — matches exabind's selected_category pattern:
/// clockwise color sweep + fade_from_fg overlay, both targeting the border cells.
/// Area is baked in at creation; no .with_area() needed from caller.
pub fn border_glow_effect(base_color: Color, area: Rect) -> Effect {
    let color_cycle = select_category_color_cycle(base_color, 1usize);

    let sweep = fx::effect_fn_buf(Instant::now(), u32::MAX, move |started_at, ctx, buf| {
        let elapsed = started_at.elapsed().as_secs_f32();
        let idx = (elapsed * 30.0) as usize;
        let area = ctx.area;

        let mut paint = |(x, y): (u16, u16), i: usize| {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_fg(*color_cycle.color_at(idx + i));
            }
        };

        (area.x..area.right())
            .enumerate()
            .for_each(|(i, x)| paint((x, area.y), i));
        let off1 = area.width as usize;
        (area.y + 1..area.bottom() - 1)
            .enumerate()
            .for_each(|(i, y)| paint((area.right() - 1, y), off1 + i));
        let off2 = off1 + area.height.saturating_sub(2) as usize;
        (area.x..area.right())
            .rev()
            .enumerate()
            .for_each(|(i, x)| paint((x, area.bottom() - 1), off2 + i));
        let off3 = off2 + area.width as usize;
        (area.y + 1..area.bottom())
            .rev()
            .enumerate()
            .for_each(|(i, y)| paint((area.x, y), off3 + i));
    })
    .with_area(area);

    fx::parallel(&[
        sweep,
        fx::fade_from_fg(base_color, (200, Interpolation::BounceInOut))
            .with_area(area)
            .with_filter(CellFilter::Outer(Margin::new(1, 1))),
    ])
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

/// One-shot title pulse: fade foreground to accent and back.
pub fn title_pulse_effect(accent_color: Color) -> Effect {
    fx::sequence(&[
        fx::fade_to_fg(accent_color, (120, Interpolation::SineOut)),
        fx::fade_from_fg(accent_color, (180, Interpolation::SineIn)),
    ])
}

/// One-shot tab-change: dissolve then coalesce.
pub fn tab_change_effect() -> Effect {
    fx::sequence(&[
        fx::dissolve((80, Interpolation::CircOut)),
        fx::coalesce((120, Interpolation::CircIn)),
    ])
}
