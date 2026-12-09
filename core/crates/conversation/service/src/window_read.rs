use std::{fs::File, os::unix::fs::FileExt};
use yolo_conversation_protocol::ConversationError;
use yolo_conversation_transcript::{
    READ_WINDOW_BYTES, ReversePage, SCAN_CHUNK_BYTES, TranscriptParser,
};
use yolo_crypto::Sha256Hasher;

// A fresh watch can inspect an appended tail and advance a pending scan in
// the same work unit. Together those operations stay within the read budget.
pub(super) const SCAN_BYTES: u64 = READ_WINDOW_BYTES / 2;

/// The digest covers every byte fetched, in the same block order used to parse it.
pub(super) struct WindowProof {
    pub start: u64,
    pub digest: String,
}

impl WindowProof {
    pub fn read(
        file: &File,
        page: &mut ReversePage,
        parser: &dyn TranscriptParser,
    ) -> Result<Self, ConversationError> {
        let end = page.position;
        read_back(file, end.saturating_sub(SCAN_BYTES), end, |bytes| {
            page.prepend(bytes, parser);
            !page.complete
        })
    }

    pub fn replay(file: &File, start: u64, end: u64) -> Result<Self, ConversationError> {
        read_back(file, start.max(end.saturating_sub(SCAN_BYTES)), end, |_| {
            true
        })
    }
}

fn read_back(
    file: &File,
    lower: u64,
    end: u64,
    mut consume: impl FnMut(&[u8]) -> bool,
) -> Result<WindowProof, ConversationError> {
    let mut digest = Sha256Hasher::new();
    let mut buffer = [0; SCAN_CHUNK_BYTES];
    let mut start = end;
    while start > lower {
        let size = (start - lower).min(buffer.len() as u64) as usize;
        start -= size as u64;
        let bytes = &mut buffer[..size];
        file.read_exact_at(bytes, start)
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::UnexpectedEof => ConversationError::EvidenceChanged,
                _ => ConversationError::EvidenceUnavailable,
            })?;
        digest.update(bytes);
        if !consume(bytes) {
            break;
        }
    }
    Ok(WindowProof {
        start,
        digest: digest.finish_hex(),
    })
}
