use crate::{Mode, State, network::Job};
use tokio::sync::mpsc;
use yolo_builtin_client_contract::ClientCapability;
use yolo_hub_identity::HubId;
pub(crate) use yolo_tui_tab::Placement;

pub(crate) fn create(
    state: &mut State,
    jobs: &mpsc::Sender<Job>,
    origin: HubId,
    cwd: String,
    name: Option<String>,
    placement: Placement,
) -> bool {
    if !crate::client_capabilities::require(
        state,
        ClientCapability::TerminalLifecycle,
        crate::client_capabilities::TERMINAL_LIFECYCLE_UNAVAILABLE,
    ) {
        return false;
    }
    if state.inventory.machine_access(origin, state.entry_hub)
        == yolo_tui_inventory::MachineAccess::Unknown
    {
        let action = crate::catalog_events::route::Action::Create {
            cwd,
            name,
            placement,
        };
        return crate::catalog_events::route::probe(state, jobs, origin, Some(action));
    }
    let occupied = state
        .creations
        .pending
        .values()
        .any(|pending| pending.binding_active && pending.tab == state.tabs.active().id);
    let tabs = match state.tab_snapshot().reserve_shell(placement, occupied) {
        Ok(destination) => destination,
        Err(error) => {
            state.status = error.to_string();
            return false;
        }
    };
    let previous = crate::creation_reservation::capture(state);
    state.replace_tabs(tabs);
    let previous_mode = std::mem::replace(&mut state.mode, Mode::Terminal);
    // Capture the new destination in the durable request, but defer view teardown
    // until enqueue succeeds. Failed validation/storage/queue admission preserves
    // selection, zoom, pointer capture and all existing input/query authority.
    let Some(request) = crate::shell_actions::enqueue_shell(state, jobs, origin, cwd, name) else {
        state.replace_tabs(previous.tabs);
        state.mode = previous_mode;
        return false;
    };
    super::terminal_picker::close(state);
    state.activate_tab_collection();
    crate::creation_reservation::retain(state, request, previous);
    true
}
