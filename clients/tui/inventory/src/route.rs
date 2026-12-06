use crate::TreeSelection;
use std::collections::BTreeSet;
use uuid::Uuid;
use yolo_hub_identity::{HubId, TerminalAddress};

#[derive(Eq, PartialEq)]
pub struct RouteView<M> {
    pub epoch: u64,
    pub tab: Uuid,
    pub pane: Uuid,
    pub terminal: Option<TerminalAddress>,
    pub selection: Option<TreeSelection>,
    pub mode: M,
}

/// The latest user action may await an observation already in flight.
/// Completing a read retires only the matching origin's continuation.
pub struct RouteProbes<C, A> {
    queries: BTreeSet<HubId>,
    continuation: Option<(HubId, C, A)>,
}

impl<C, A> Default for RouteProbes<C, A> {
    fn default() -> Self {
        Self {
            queries: BTreeSet::new(),
            continuation: None,
        }
    }
}

impl<C: PartialEq, A> RouteProbes<C, A> {
    pub fn querying(&self, target: HubId) -> bool {
        self.queries.contains(&target)
    }

    pub fn requested(&mut self, target: HubId, view: C, action: Option<A>) {
        self.queries.insert(target);
        self.continuation = action.map(|action| (target, view, action));
    }

    pub fn retain_view(&mut self, current: Option<&C>) {
        self.continuation
            .take_if(|(_, view, _)| Some(&*view) != current);
    }

    pub fn complete(&mut self, target: HubId) -> Option<A> {
        self.queries.remove(&target);
        self.continuation
            .take_if(|pending| pending.0 == target)
            .map(|(_, _, action)| action)
    }
}
