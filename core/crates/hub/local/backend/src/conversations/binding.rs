use yolo_agent_control_contract::NativeControlObservation;
use yolo_conversation_protocol::ConversationError;

pub(crate) fn recheck(
    before: &NativeControlObservation,
    after: Result<NativeControlObservation, ConversationError>,
) -> Result<(), ConversationError> {
    before
        .same_native_run(&after?)
        .then_some(())
        .ok_or(ConversationError::BindingChanged)
}
