use std::collections::VecDeque;
use uuid::Uuid;
use yolo_hub_identity::TerminalAddress;

/// Where admitted bytes belong while their terminal is being established.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PregrantTarget {
    Address(TerminalAddress),
    Creation(Uuid),
    Startup,
}

/// Keyboard bytes admitted while the exact destination writer is in flight.
pub struct PregrantInput {
    pub target: PregrantTarget,
    /// Bound to one connection as soon as the destination is concrete. Startup
    /// bytes are bound when their attach or creation resolves.
    pub generation: Option<Uuid>,
    pub data: Vec<u8>,
}

/// Adjacent bytes for one destination form one contiguous admission batch, so
/// a fast command is not rejected by the per-batch capacity.
pub fn push(
    entries: &mut VecDeque<PregrantInput>,
    capacity: usize,
    target: PregrantTarget,
    generation: Option<Uuid>,
    data: Vec<u8>,
) -> bool {
    if let Some(last) = entries.back_mut()
        && last.target == target
        && last.generation == generation
        && last.data.len() + data.len() <= yolo_hub_terminal_protocol::MAX_INPUT_BYTES
    {
        last.data.extend_from_slice(&data);
        return true;
    }
    // One received gesture may exceed a frame. Bound all remaining admitted bytes
    // by the existing pregrant window without splitting or partially accepting it.
    let frame = yolo_hub_terminal_protocol::MAX_INPUT_BYTES;
    let mut sizes = entries
        .iter()
        .map(|item| item.data.len())
        .chain([data.len()]);
    let (total, largest) = sizes
        .try_fold((0usize, 0), |(sum, max), size| {
            sum.checked_add(size).map(|sum| (sum, max.max(size)))
        })
        .unwrap_or((usize::MAX, 0));
    if entries.len() >= capacity || total - largest > (capacity - 1) * frame {
        return false;
    }
    entries.push_back(PregrantInput {
        target,
        generation,
        data,
    });
    true
}

pub fn retarget(
    entries: &mut VecDeque<PregrantInput>,
    from: PregrantTarget,
    to: PregrantTarget,
    generation: Option<Uuid>,
) -> bool {
    let mut found = false;
    for item in entries {
        if item.target == from {
            item.target = to;
            item.generation = generation;
            found = true;
        }
    }
    found
}
