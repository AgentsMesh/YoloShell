use std::{fs::File, os::unix::fs::FileExt};
use yolo_conversation_protocol::ConversationError;
use yolo_conversation_transcript::{JsonlFramer, SCAN_CHUNK_BYTES, TranscriptParser};

/// A later watch may inherit an unfinished head only if its newly captured
/// tail adds no conversation content, reset or partial-record notice.
pub(super) fn internal(
    file: &File,
    mut offset: u64,
    end: u64,
    parser: &dyn TranscriptParser,
) -> Result<bool, ConversationError> {
    if offset >= end || end - offset >= crate::window_read::SCAN_BYTES {
        return Ok(false);
    }
    let mut byte = [0];
    file.read_exact_at(&mut byte, offset - 1)
        .map_err(|_| ConversationError::EvidenceChanged)?;
    if byte != [b'\n'] {
        return Ok(false);
    }
    let mut framer = JsonlFramer::default();
    let mut chunk = [0; SCAN_CHUNK_BYTES];
    while offset < end {
        let len = (end - offset).min(chunk.len() as u64) as usize;
        file.read_exact_at(&mut chunk[..len], offset)
            .map_err(|_| ConversationError::EvidenceChanged)?;
        let mut internal = true;
        framer.push(&chunk[..len], |_, _, record| {
            internal &= record.is_ok_and(|value| {
                let parsed = parser.parse(&value);
                !parsed.clear
                    && !parsed.branch_unresolved
                    && !parsed.unsupported
                    && parsed.entry.is_none()
            });
        });
        if !internal {
            return Ok(false);
        }
        offset += len as u64;
    }
    Ok(!framer.incomplete())
}
