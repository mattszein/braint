pub mod batch;
pub mod capture;
pub mod detail;
pub mod help;
pub mod link;
pub mod review;
pub mod triage;

use crate::tui::app::App;
use crate::tui::app::overlay::Overlay;
use crate::tui::effects::{EffectId, overlay_open_effect};
use ratatui::{Frame, layout::Rect};

pub fn render(app: &mut App, f: &mut Frame, area: Rect) {
    let Some(overlay) = app.active_overlay.clone() else {
        return;
    };

    match &overlay {
        Overlay::Help => help::render(app, f, area),
        Overlay::Detail(state) => detail::render(app, state, f, area),
        Overlay::QuickCapture(state) => capture::render(app, state, f, area),
        Overlay::ScratchTriage(state) => triage::render(app, state, f, area),
        Overlay::Link(state) => link::render(app, state, f, area),
        Overlay::Review(state) => review::render(app, state, f, area),
        Overlay::WeekAssign(state) => batch::render_week_assign(app, state, f, area),
        Overlay::BatchTag(state) => batch::render_batch_tag(app, state, f, area),
        Overlay::BatchDelete(ids) => batch::render_batch_delete(app, ids, f, area),
        Overlay::DeleteDocumentConfirm { title, .. } => {
            batch::render_delete_doc_confirm(app, title, f, area)
        }
    }
}

pub fn trigger_open_effect(app: &mut App, id: EffectId, popup: Rect) {
    if !app.effects_enabled {
        app.pending_effects.clear();
        return;
    }
    if app.pending_effects.contains(&id) {
        app.pending_effects.retain(|k| *k != id);
        app.effects
            .add_unique_effect(id, overlay_open_effect().with_area(popup));
    }
}
