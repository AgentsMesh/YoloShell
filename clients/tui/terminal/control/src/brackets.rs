use std::{collections::BTreeMap, time::Instant};
use uuid::Uuid;
use yolo_hub_client_channels::{ControlError, ControlRequest, RequestScope};
use yolo_hub_identity::TerminalAddress;
use yolo_hub_rpc_protocol::{Command, Reply};
use yolo_hub_terminal_protocol::{InputFields, InputRequest, LeaseGrant};
use yolo_tui_input::{PASTE_END, bracket_transition};

struct Bracket {
    generation: Uuid,
    grant: LeaseGrant,
    open: bool,
    cancelled: bool,
    pending: Option<(Uuid, Option<bool>)>,
    cleanup: Option<(ControlRequest, RequestScope)>,
}

#[derive(Default)]
pub struct Brackets(BTreeMap<TerminalAddress, Bracket>);

impl Brackets {
    pub fn frame(&mut self, generation: Uuid, grant: LeaseGrant, id: Uuid, data: &[u8]) {
        let address = grant.fields().target.address;
        let boundary = bracket_transition(data);
        if self
            .0
            .get(&address)
            .is_some_and(|p| p.generation != generation || !same_writer(p.grant, grant))
        {
            self.0.remove(&address);
        }
        if boundary == Some(true) {
            self.0.entry(address).or_insert(Bracket {
                generation,
                grant,
                open: false,
                cancelled: false,
                pending: None,
                cleanup: None,
            });
        }
        if let Some(paste) = self.0.get_mut(&address) {
            paste.pending = Some((id, boundary));
        }
    }

    pub fn cancel(&mut self, grant: LeaseGrant) {
        if let Some(p) = self
            .0
            .get_mut(&grant.fields().target.address)
            .filter(|p| same_writer(p.grant, grant))
        {
            p.cancelled = true;
        }
    }

    pub fn closing(&self, grant: LeaseGrant) -> bool {
        self.0
            .get(&grant.fields().target.address)
            .is_some_and(|p| p.cancelled && same_writer(p.grant, grant))
    }

    pub fn forgotten(&mut self, id: Uuid) {
        for p in self.0.values_mut() {
            if p.pending.is_some_and(|pending| pending.0 == id) {
                p.pending = None;
            }
        }
    }

    pub fn receipt(
        &mut self,
        request: &ControlRequest,
        result: Option<&Result<Reply, ControlError>>,
        original: bool,
    ) -> bool {
        let Command::Input { request: input } = &request.command else {
            return false;
        };
        let fields = input.fields();
        let address = fields.grant.fields().target.address;
        let Some(p) = self.0.get_mut(&address) else {
            return false;
        };
        if request.generation != Some(p.generation) || !same_writer(fields.grant, p.grant) {
            return false;
        }
        if let Some((expected, _)) = &p.cleanup {
            if expected.command != request.command
                || !expected
                    .validity
                    .as_ref()
                    .zip(request.validity.as_ref())
                    .is_some_and(|(expected, actual)| expected.same_scope(actual))
            {
                return false;
            }
            if matches!(result, None | Some(Err(ControlError::Invalidated))) {
                p.cleanup = None;
            } else {
                self.0.remove(&address);
            }
            return true;
        }
        if !original {
            return false;
        }
        let Some((_, boundary)) = p.pending.take_if(|pending| pending.0 == fields.request_id)
        else {
            return false;
        };
        match result {
            Some(Ok(Reply::Input { .. })) => {
                if let Some(open) = boundary {
                    p.open = open;
                }
            }
            None | Some(Err(ControlError::Invalidated)) => {
                p.cancelled = true;
            }
            _ => {
                self.0.remove(&address);
                return false;
            }
        }
        if !p.open {
            self.0.remove(&address);
        }
        false
    }

    /// Discharge only a confirmed opener after pending frame receipts settle.
    /// Retaining the scope keeps the closer cancellable until its exact receipt.
    pub fn pump(
        &mut self,
        generation: Option<Uuid>,
        authority: impl Fn(LeaseGrant) -> Option<Instant>,
        mut send: impl FnMut(ControlRequest) -> bool,
    ) {
        self.0.retain(|_, p| {
            if Some(p.generation) != generation {
                return false;
            }
            let Some(expires) = authority(p.grant) else {
                return false;
            };
            if !p.cancelled || p.pending.is_some() || p.cleanup.is_some() {
                return true;
            }
            if !p.open {
                return false;
            }
            let scope = RequestScope::leased_inputs(expires);
            let input = InputRequest::new(InputFields {
                request_id: Uuid::new_v4(),
                grant: p.grant,
                data: PASTE_END.as_bytes().to_vec(),
            })
            .expect("bracket delimiter is valid terminal input");
            let request = ControlRequest {
                generation,
                destination: p.grant.fields().target.address.hub_id,
                command: Command::Input { request: input },
                validity: Some(scope.validity_until(expires)),
            };
            if send(request.clone()) {
                p.cleanup = Some((request, scope));
            }
            true
        });
    }
}

pub fn same_writer(left: LeaseGrant, right: LeaseGrant) -> bool {
    let (left, right) = (left.fields(), right.fields());
    left.target == right.target
        && left.principal == right.principal
        && left.generation == right.generation
        && left.capability == right.capability
}
