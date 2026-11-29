use crate::{State, network::Job};
use std::collections::{BTreeSet, VecDeque};
use tokio::sync::mpsc;
use uuid::Uuid;
use yolo_hub_identity::TerminalAddress;
use yolo_hub_terminal_protocol::LeaseGrant;

use yolo_tui_input::pregrant::retarget;
pub(crate) use yolo_tui_input::pregrant::{PregrantInput, PregrantTarget};

pub(crate) fn enqueue_pregrant(state: &mut State, address: TerminalAddress, data: Vec<u8>) -> bool {
    prune_pregrant(state);
    let Some(generation) = state
        .control_generation
        .filter(|_| state.focused_terminal() == Some(address))
    else {
        return false;
    };
    if !push_pregrant(
        state,
        PregrantTarget::Address(address),
        Some(generation),
        data,
    ) {
        state.inputs.overflowed.insert(address);
        return false;
    }
    true
}

/// Bytes typed into a new shell's vacant pane before the creation result names
/// its address.
pub(crate) fn enqueue_creation_pregrant(state: &mut State, data: Vec<u8>) -> bool {
    prune_pregrant(state);
    let Some(generation) = state.control_generation else {
        return false;
    };
    let Some(request_id) = current_creation(state) else {
        return false;
    };
    push_pregrant(
        state,
        PregrantTarget::Creation(request_id),
        Some(generation),
        data,
    )
}

/// Bytes typed while an explicit `attach` or `new` startup intent is waiting
/// for the catalogue/control handshake.
pub(crate) fn enqueue_startup_pregrant(state: &mut State, data: Vec<u8>) -> bool {
    prune_pregrant(state);
    push_pregrant(state, PregrantTarget::Startup, None, data)
}

fn push_pregrant(
    state: &mut State,
    target: PregrantTarget,
    generation: Option<Uuid>,
    data: Vec<u8>,
) -> bool {
    if yolo_tui_input::pregrant::push(
        &mut state.inputs.pregrant,
        crate::constants::PREGRANT_INPUT_CAPACITY,
        target,
        generation,
        data,
    ) {
        return true;
    }
    state.status = crate::constants::INPUT_OVERFLOW_LABEL.into();
    false
}

/// The startup attach resolved to an address; bind its bytes to this connection.
pub(crate) fn adopt_startup_pregrant(state: &mut State, address: TerminalAddress) -> bool {
    let Some(generation) = state.control_generation else {
        return false;
    };
    retarget(
        &mut state.inputs.pregrant,
        PregrantTarget::Startup,
        PregrantTarget::Address(address),
        Some(generation),
    )
}

/// The startup `new` resolved to a pending creation; keep the bytes tied to it.
pub(crate) fn adopt_startup_creation(state: &mut State) {
    let Some(generation) = state.control_generation else {
        return;
    };
    let Some(request_id) = current_creation(state) else {
        return;
    };
    retarget(
        &mut state.inputs.pregrant,
        PregrantTarget::Startup,
        PregrantTarget::Creation(request_id),
        Some(generation),
    );
}

/// A creation was bound to an address; its bytes now wait for the initial grant.
pub(crate) fn adopt_creation_pregrant(
    state: &mut State,
    pending: &crate::creation_state::PendingCreation,
    address: TerminalAddress,
) {
    let generation = state.control_generation;
    retarget(
        &mut state.inputs.pregrant,
        PregrantTarget::Creation(pending.request.fields().request_id),
        PregrantTarget::Address(address),
        generation,
    );
}

include!("pregrant_lifecycle.rs");
