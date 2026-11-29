use super::enqueue_current;
use crate::{
    State,
    constants::{DEFERRED_INPUT_CAPACITY, INPUT_OVERFLOW_LABEL},
    network::Job,
};
use tokio::sync::mpsc;
use uuid::Uuid;
use yolo_hub_client_channels::RequestValidity;
use yolo_hub_terminal_protocol::{InputFields, InputRequest, LeaseGrant, MAX_INPUT_BYTES};
use yolo_tui_input::Gesture;

/// The source gesture stays owned while the Hub acknowledges one frame at a time.
/// Keystrokes received behind it share its exact view and writer scope.
pub(crate) struct Delivery {
    scope: RequestValidity,
    grant: LeaseGrant,
    gesture: Gesture,
    in_flight: Option<Uuid>,
}

fn frame(
    state: &mut State,
    jobs: &mpsc::Sender<Job>,
    grant: LeaseGrant,
    data: &[u8],
) -> Option<Uuid> {
    let id = Uuid::new_v4();
    let request = InputRequest::new(InputFields {
        request_id: id,
        grant,
        data: data.to_vec(),
    })
    .ok()?;
    if !enqueue_current(state, jobs, request) { return None; }
    state.inputs.brackets.frame(state.control_generation?, grant, id, data);
    Some(id)
}

pub(crate) fn admit(
    state: &mut State,
    jobs: &mpsc::Sender<Job>,
    grant: LeaseGrant,
    data: Vec<u8>,
) -> Result<(), Vec<u8>> {
    sync(state);
    if state
        .inputs
        .overflowed
        .contains(&grant.fields().target.address)
    {
        state.status = INPUT_OVERFLOW_LABEL.into();
        return Err(data);
    }
    if let Some(delivery) = &mut state.inputs.paste {
        let result = delivery
            .gesture
            .append(data, DEFERRED_INPUT_CAPACITY * MAX_INPUT_BYTES);
        if result.is_err() {
            state
                .inputs
                .overflowed
                .insert(grant.fields().target.address);
            state.status = INPUT_OVERFLOW_LABEL.into();
        }
        return result;
    }
    if state.inputs.brackets.closing(grant) { return Err(data); }
    if data.len() <= MAX_INPUT_BYTES {
        return frame(state, jobs, grant, &data).map(|_| ()).ok_or(data);
    }
    let Some(id) = frame(state, jobs, grant, &data[..Gesture::frame_len(&data)]) else {
        return Err(data);
    };
    let scope = state.inputs.pending[&id]
        .validity
        .clone()
        .expect("terminal input has a view scope");
    state.inputs.paste = Some(Delivery {
        scope,
        grant,
        gesture: Gesture::after_first(data),
        in_flight: Some(id),
    });
    Ok(())
}

pub(crate) fn sync(state: &mut State) {
    if state.inputs.paste.as_ref().is_some_and(|delivery| {
        !delivery.scope.is_current()
            || !state.inputs.scope.as_ref().is_some_and(|scope| {
                scope.current(state)
                    && delivery
                        .scope
                        .same_scope(&scope.queue.validity_until(delivery.scope.deadline()))
            })
    }) {
        if let Some(delivery) = state.inputs.paste.take() { state.inputs.brackets.cancel(delivery.grant); }
    }
}

pub(crate) fn settled(state: &mut State, id: Uuid, accepted: bool) {
    if let Some(delivery) = state
        .inputs
        .paste
        .as_mut()
        .filter(|d| d.in_flight == Some(id))
    {
        if accepted {
            delivery.in_flight = None;
        } else {
            state.inputs.paste = None;
        }
    }
}

pub(crate) fn pump(state: &mut State, jobs: &mpsc::Sender<Job>) {
    sync(state);
    let mut brackets = std::mem::take(&mut state.inputs.brackets);
    brackets.pump(state.control_generation, |grant| {
        let writer = state.writers.get(&grant.fields().target.address)?;
        (writer.expires > std::time::Instant::now() && crate::query_state::same_writer(grant, writer.grant)
            && crate::observation_events::current(state, grant.fields().target)).then_some(writer.expires)
    }, |request| jobs.try_send(Job::UserInput(request)).is_ok());
    state.inputs.brackets = brackets;
    let Some(mut delivery) = state.inputs.paste.take_if(|d| d.in_flight.is_none()) else {
        return;
    };
    let address = delivery.grant.fields().target.address;
    let Some(grant) = state.grant(address, std::time::Instant::now()) else {
        return;
    };
    // A rejected later gesture fences new input. Previously admitted bytes still drain.
    let Some(bytes) = delivery.gesture.next_frame() else {
        return;
    };
    let len = bytes.len();
    let overflowed = state.inputs.overflowed.remove(&address);
    delivery.in_flight = frame(state, jobs, grant, bytes);
    if overflowed {
        state.inputs.overflowed.insert(address);
    }
    delivery.gesture.admitted(len);
    if delivery.in_flight.is_some() {
        state.inputs.paste = Some(delivery);
    }
}
