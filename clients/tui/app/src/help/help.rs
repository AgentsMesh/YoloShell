use crate::State;
use crossterm::event::Event;
pub(crate) use yolo_tui_render::help::{Viewport, draw};

pub(crate) fn handle(state: &mut State, event: &Event) -> bool {
    if !state.help {
        return false;
    }
    let viewport = state.presentation.help.unwrap_or_default();
    if !yolo_tui_render::help::navigate(viewport, &mut state.help_offset, event) {
        state.help = false;
        state.prefix = false;
    }
    true
}

pub(crate) fn open(state: &mut State) {
    state.help = true;
    state.help_offset = 0;
    state.prefix = false;
    state.presentation = Default::default();
    crate::selection_actions::cancel(state);
    state.sync_query_authority();
}
