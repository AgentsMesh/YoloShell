use super::*;
use crate::window;
use std::{cell::Cell, os::unix::fs::FileExt};
use yolo_conversation_source::{ConversationReadOutcome, EvidenceFile};
use yolo_conversation_transcript::{NativeEntry, ParsedRecord, TranscriptParser};
use yolo_crypto::Sha256Digest;

const ONE_ENTRY: u32 = 1;
const SPARSE_PREFIX: u64 = 1024 * 1024 * 1024;

struct Count(Cell<usize>);

impl TranscriptParser for Count {
    fn parse(&self, _: &serde_json::Value) -> ParsedRecord {
        self.0.set(self.0.get() + 1);
        ParsedRecord {
            entry: Some(NativeEntry {
                native_id: None,
                parent_id: None,
                timestamp: None,
                role: ConversationRole::User,
                parts: vec![ConversationPart::Text {
                    text: "turn".into(),
                }],
            }),
            ..ParsedRecord::default()
        }
    }
}

#[test]
fn append_rejects_old_cursors_before_parsing_and_only_projects_recent_turns() {
    let (native, binding) = binding();
    let descriptor = resolve_conversation(&native, binding, &sources()).unwrap();
    let mut request = ConversationReadRequest {
        address: descriptor.address.clone(),
        binding,
        limits: ConversationLimits {
            entries: ONE_ENTRY,
            ..Default::default()
        },
        cursor: None,
        since_revision: None,
        since_generation: None,
    };
    let file = tempfile::tempfile().unwrap();
    file.write_all_at(b"\n{}\n{}\n{}\n", SPARSE_PREFIX).unwrap();
    let mut state = None;
    let parser = Count(Cell::new(0));
    let mut read = |query: &ConversationReadRequest| {
        let key = Sha256Digest::capture(&query.cursor).unwrap();
        window::read(
            &mut state,
            &EvidenceFile::new(&file, file.metadata().unwrap().len()),
            &descriptor,
            query,
            key,
            &parser,
            None,
        )
    };
    let Ok(ConversationReadOutcome::Cached(ConversationReadResult::Page { page })) = read(&request)
    else {
        panic!("expected the newest page")
    };
    assert_eq!(parser.0.get(), 2);
    let cursor = page.next_cursor.unwrap();
    request.since_generation = Some(page.history_generation);
    request.since_revision = Some(page.revision);
    assert!(matches!(
        read(&request),
        Ok(ConversationReadOutcome::Cached(
            ConversationReadResult::Unchanged { .. }
        ))
    ));
    assert_eq!(parser.0.get(), 2);
    file.write_all_at(b"{}\n", file.metadata().unwrap().len())
        .unwrap();
    request.cursor = Some(cursor);
    assert!(matches!(
        read(&request),
        Err(ConversationError::HistoryChanged)
    ));
    assert_eq!(parser.0.get(), 2);
    request.cursor = None;
    assert!(matches!(
        read(&request),
        Ok(ConversationReadOutcome::Cached(
            ConversationReadResult::Page { .. }
        ))
    ));
    assert_eq!(parser.0.get(), 4);
}
