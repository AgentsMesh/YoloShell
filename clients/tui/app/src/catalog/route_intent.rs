use crate::{Mode, State, constants::*, events::enqueue, network::Job, tabs::creation::Placement};
use tokio::sync::mpsc;
use yolo_hub_identity::HubId;
use yolo_hub_rpc_protocol::{Command, RouteCapabilities};
use yolo_tui_inventory::MachineAccess;

pub(crate) enum Action {
    OpenMachine,
    Create {
        cwd: String,
        name: Option<String>,
        placement: Placement,
    },
}

pub(crate) type View = yolo_tui_inventory::RouteView<Mode>;

fn view(state: &State) -> View {
    View {
        epoch: state.ui_epoch,
        tab: state.tabs.active().id,
        pane: state.tab_layout().focused(),
        terminal: state.focused_terminal(),
        selection: state.inventory.selected_tree(),
        mode: state.mode,
    }
}

pub(crate) type Probes = yolo_tui_inventory::RouteProbes<View, Action>;

pub(crate) fn probe(
    state: &mut State,
    jobs: &mpsc::Sender<Job>,
    target: HubId,
    action: Option<Action>,
) -> bool {
    if state.inventory.machine_access(target, state.entry_hub) != MachineAccess::Unknown {
        return false;
    }
    if !state.inventory.current || state.control_generation.is_none() {
        state.status = MACHINE_ACCESS_UNKNOWN_LABEL.into();
        return false;
    }
    let command = Job::Call {
        generation: state.control_generation,
        origin: state.entry_hub,
        command: Command::GetRouteCapabilities { target },
    };
    if !state.creations.routes.querying(target) && !enqueue(state, jobs, command) {
        return false;
    }
    let view = view(state);
    state.creations.routes.requested(target, view, action);
    state.status = MACHINE_ACCESS_CHECKING_LABEL.into();
    true
}

pub(crate) fn failed(state: &mut State, target: HubId) {
    state.creations.routes.complete(target);
    state.inventory.route_capabilities.remove(&target);
}

pub(crate) fn prune(state: &mut State) {
    let visible = !state.help && state.tab_manager.is_none() && state.hub_manager.is_none();
    let view = visible.then(|| view(state));
    state.creations.routes.retain_view(view.as_ref());
}

pub(crate) fn observed(
    state: &mut State,
    jobs: &mpsc::Sender<Job>,
    target: HubId,
    route: RouteCapabilities,
) {
    prune(state);
    let pending = state.creations.routes.complete(target);
    if !state.inventory.current
        || !state
            .inventory
            .machines
            .get(&target)
            .is_some_and(|hub| hub.reachable)
    {
        return;
    }
    state.inventory.set_route_capabilities(target, route);
    if state.status == MACHINE_ACCESS_CHECKING_LABEL {
        state.status = if route.lifecycle {
            CONNECTED_LABEL
        } else {
            MACHINE_OBSERVATION_ONLY_LABEL
        }
        .into();
    }
    let Some(pending) = pending else { return };
    match pending {
        Action::OpenMachine => crate::machine_activation::activate(state, jobs, target),
        Action::Create {
            cwd,
            name,
            placement,
        } => {
            if !crate::tabs::creation::create(state, jobs, target, cwd, name, placement)
                && state.mode == Mode::Directory
            {
                crate::form_input::fail(state, state.status.clone());
            }
        }
    }
}
