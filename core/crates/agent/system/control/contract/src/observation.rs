use crate::{
    ControlContractError, NativeControlWitness, NativeInteraction, binding_digest,
    constants::{MAX_BINDING_TEXT_BYTES, NATIVE_CONTROL_SCHEMA_VERSION},
};
use serde::{Deserialize, Serialize};
use yolo_agent_contract::{AgentBinding, AgentState};

/// A provider turn-journal record that ends the turn. The Worker reads it from
/// the pinned transcript after the Stop hook result is final (`completed`) or
/// when a provider aborts a turn without a Stop hook (`aborted`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeTurnEnd {
    pub turn_id: String,
    pub kind: NativeTurnEndKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeTurnEndKind {
    Completed,
    Aborted,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ObservationFields")]
pub struct NativeControlObservation {
    schema_version: u16,
    binding: AgentBinding,
    witness: NativeControlWitness,
    prompt_input_ready: bool,
    turn_end: Option<NativeTurnEnd>,
    interaction: Option<NativeInteraction>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ObservationFields {
    schema_version: u16,
    binding: AgentBinding,
    witness: NativeControlWitness,
    prompt_input_ready: bool,
    #[serde(default)]
    turn_end: Option<NativeTurnEnd>,
    #[serde(default)]
    interaction: Option<NativeInteraction>,
}
impl NativeControlObservation {
    /// Every observation is authenticated independently. Content reads do not require
    /// unchanged hook activity, readiness or timestamps; they do require the same
    /// origin execution, Worker, native process, conversation and evidence association.
    pub fn same_native_run(&self, after: &Self) -> bool {
        let left = self.binding();
        let right = after.binding();
        let left_worker = self.witness().fields();
        let right_worker = after.witness().fields();
        left.terminal_id == right.terminal_id
            && left.kind == right.kind
            && left.provider_session_id == right.provider_session_id
            && left.executable == right.executable
            && left.cwd == right.cwd
            && left.evidence_path == right.evidence_path
            && left.data_home == right.data_home
            && left.process_pid == right.process_pid
            && left.process_start_time == right.process_start_time
            && left_worker.terminal_id == right_worker.terminal_id
            && left_worker.runtime_epoch == right_worker.runtime_epoch
            && left_worker.worker_id == right_worker.worker_id
            && left_worker.boot_id == right_worker.boot_id
    }

    pub fn new(
        binding: AgentBinding,
        witness: NativeControlWitness,
        prompt_input_ready: bool,
    ) -> Result<Self, ControlContractError> {
        Self::new_with_turn_end(binding, witness, prompt_input_ready, None)
    }

    /// Readiness may come from an idle PTY or from a verified provider
    /// turn-ending record. A record never authorizes an effect by itself; the
    /// Worker revalidates it at submission time.
    pub fn new_with_turn_end(
        binding: AgentBinding,
        witness: NativeControlWitness,
        prompt_input_ready: bool,
        turn_end: Option<NativeTurnEnd>,
    ) -> Result<Self, ControlContractError> {
        Self::new_with_interaction(binding, witness, prompt_input_ready, turn_end, None)
    }

    /// The pending interaction is an observation, not a response capability.
    /// The Worker revalidates its exact identity when a response is delivered.
    pub fn new_with_interaction(
        binding: AgentBinding,
        witness: NativeControlWitness,
        prompt_input_ready: bool,
        turn_end: Option<NativeTurnEnd>,
        interaction: Option<NativeInteraction>,
    ) -> Result<Self, ControlContractError> {
        let fields = witness.fields();
        let digest = binding_digest(&binding)?;
        let ready_without_idle = prompt_input_ready && binding.state != AgentState::WaitingForInput;
        let valid_turn_end = turn_end.as_ref().is_none_or(|end| {
            prompt_input_ready
                && matches!(
                    binding.state,
                    AgentState::WaitingForInput | AgentState::Active | AgentState::Running
                )
                && valid_turn_id(&end.turn_id)
        });
        if binding.terminal_id != fields.terminal_id
            || binding.kind != fields.kind
            || binding.process_pid != Some(fields.process_pid)
            || binding.process_start_time != Some(fields.process_start_time)
            || digest != fields.binding_digest
            || (ready_without_idle && turn_end.is_none())
            || !valid_turn_end
        {
            return Err(ControlContractError::BindingMismatch);
        }
        Ok(Self {
            schema_version: NATIVE_CONTROL_SCHEMA_VERSION,
            binding,
            witness,
            prompt_input_ready,
            turn_end,
            interaction,
        })
    }
    pub fn binding(&self) -> &AgentBinding {
        &self.binding
    }
    pub fn witness(&self) -> &NativeControlWitness {
        &self.witness
    }
    /// An observed input precondition, never a grant or a promise of delivery.
    pub fn prompt_input_ready(&self) -> bool {
        self.prompt_input_ready
    }
    pub fn turn_end(&self) -> Option<&NativeTurnEnd> {
        self.turn_end.as_ref()
    }
    pub fn interaction(&self) -> Option<&NativeInteraction> {
        self.interaction.as_ref()
    }
}
impl TryFrom<ObservationFields> for NativeControlObservation {
    type Error = ControlContractError;
    fn try_from(fields: ObservationFields) -> Result<Self, Self::Error> {
        if fields.schema_version != NATIVE_CONTROL_SCHEMA_VERSION {
            return Err(ControlContractError::UnsupportedSchema);
        }
        Self::new_with_interaction(
            fields.binding,
            fields.witness,
            fields.prompt_input_ready,
            fields.turn_end,
            fields.interaction,
        )
    }
}

fn valid_turn_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_BINDING_TEXT_BYTES
        && !value.chars().any(char::is_control)
}
