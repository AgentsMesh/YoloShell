use yolo_conversation_protocol::*;
use yolo_conversation_transcript::PageSelection;
use yolo_crypto::Sha256Digest;

pub(super) fn project(
    descriptor: ConversationDescriptor,
    selection: PageSelection,
    generation: Sha256Digest,
    revision: Sha256Digest,
) -> ConversationPage {
    let next_cursor = selection
        .entries
        .front()
        .filter(|_| selection.has_older)
        .map(|(offset, _)| ConversationCursor {
            address: descriptor.address.clone(),
            history_generation: generation,
            before_offset: *offset,
        });
    let availability = if !selection.has_content && selection.partial.is_empty() {
        ConversationAvailability::NotYetWritten
    } else {
        ConversationAvailability::Available
    };
    let entries = selection
        .entries
        .into_iter()
        .map(|(offset, entry)| entry.project(generation, offset))
        .collect();
    ConversationPage {
        conversation: descriptor,
        history_generation: generation,
        revision,
        availability,
        partial: selection.partial,
        entries,
        next_cursor,
    }
}
