use super::constants::{EVENT_MESSAGE, SINGLE_ENTRY_PAGE, THREAD_ROLLED_BACK, TURN_CONTEXT};
use super::fixtures::Fixture;
use serde_json::json;
use std::{fs::OpenOptions, io::Write, os::unix::fs::FileExt};
use yolo_agent_contract::AgentKind;
use yolo_conversation_protocol::*;
use yolo_conversation_transcript::FULL_PREFIX_BUDGET;

const PADDING_BYTES: usize = 256 * 1024;
const EXPECTED_TURNS: [&str; 3] = ["oldest valid turn", "recent turn", "newest turn"];

fn write_large_history(fixture: &Fixture) {
    fixture.message(EXPECTED_TURNS[0]);
    write_internal_history(fixture);
    fixture.message(EXPECTED_TURNS[1]);
    fixture.message(EXPECTED_TURNS[2]);
}

fn write_internal_history(fixture: &Fixture) {
    let mut file = OpenOptions::new().append(true).open(&fixture.path).unwrap();
    let ignored = match fixture.binding.kind {
        AgentKind::Codex => TURN_CONTEXT,
        _ => "progress",
    };
    let line = format!(
        "{}\n",
        json!({"type": ignored, "padding": "x".repeat(PADDING_BYTES)})
    );
    for _ in 0..=FULL_PREFIX_BUDGET / line.len() as u64 {
        file.write_all(line.as_bytes()).unwrap();
    }
    assert!(file.metadata().unwrap().len() > FULL_PREFIX_BUDGET);
}

fn reset(fixture: &Fixture) {
    fixture.append(match fixture.binding.kind {
        AgentKind::Codex => json!({"type":EVENT_MESSAGE,"payload":{"type":THREAD_ROLLED_BACK}}),
        _ => json!({"type":"system","subtype":"clear"}),
    });
}

fn text(page: &ConversationPage) -> &str {
    match &page.entries[0].parts[0] {
        ConversationPart::Text { text } => text,
        other => panic!("unexpected part {other:?}"),
    }
}

#[test]
fn recent_and_older_pages_cross_large_native_histories_with_bounded_progress() {
    for kind in [AgentKind::Codex, AgentKind::ClaudeCode] {
        let mut fixture = Fixture::new(kind);
        write_large_history(&fixture);
        fixture.request.limits.entries = SINGLE_ENTRY_PAGE;
        let newest = fixture.page();
        assert_eq!(text(&newest), EXPECTED_TURNS[2]);
        fixture.request.since_revision = Some(newest.revision);
        fixture.request.since_generation = Some(newest.history_generation);
        assert!(matches!(
            fixture.reader.read(&fixture.binding, &fixture.request),
            Ok(ConversationReadResult::Unchanged { .. })
        ));
        fixture.request.cursor = newest.next_cursor;
        let recent = fixture.page();
        assert_eq!(text(&recent), EXPECTED_TURNS[1]);
        fixture.request.cursor = recent.next_cursor;
        let mut continuation = None;
        assert!(
            fixture
                .reader
                .read_step(&fixture.binding, &fixture.request, &mut continuation)
                .unwrap()
                .is_none()
        );
        assert!(continuation.is_some());
        let oldest = fixture.page();
        assert_eq!(text(&oldest), EXPECTED_TURNS[0]);
        assert!(oldest.next_cursor.is_none());
        assert_eq!(oldest.history_generation, newest.history_generation);
        oldest.validate_for(&fixture.request).unwrap();
        fixture.request.cursor = None;
        fixture.message("new turn in the running session");
        let appended = fixture.page();
        assert_eq!(text(&appended), "new turn in the running session");
        fixture.request.cursor = appended.next_cursor;
        assert_eq!(text(&fixture.page()), EXPECTED_TURNS[2]);
    }
}

#[test]
fn large_rewrite_and_provider_resets_retire_cursors_and_concealed_turns() {
    for kind in [AgentKind::Codex, AgentKind::ClaudeCode] {
        let mut fixture = Fixture::new(kind.clone());
        write_large_history(&fixture);
        fixture.request.limits.entries = SINGLE_ENTRY_PAGE;
        let initial = fixture.page();
        let file = OpenOptions::new().write(true).open(&fixture.path).unwrap();
        file.write_all_at(b"y", FULL_PREFIX_BUDGET / 2).unwrap();
        fixture.message("after an interior rewrite");
        fixture.request.cursor = initial.next_cursor;
        assert_eq!(
            fixture.reader.read(&fixture.binding, &fixture.request),
            Err(ConversationError::HistoryChanged)
        );
        fixture.request.cursor = None;
        let changed = fixture.page();
        assert_ne!(changed.history_generation, initial.history_generation);
        reset(&fixture);
        fixture.message("after native reset");
        fixture.request.cursor = changed.next_cursor;
        assert_eq!(
            fixture.reader.read(&fixture.binding, &fixture.request),
            Err(ConversationError::HistoryChanged)
        );
        fixture.request.cursor = None;
        let current = fixture.page();
        assert_eq!(text(&current), "after native reset");
        assert!(current.next_cursor.is_none());
        assert_eq!(
            current
                .partial
                .contains(&ConversationPartialReason::UnresolvedBranch),
            kind == AgentKind::Codex
        );
        fixture.request.cursor = Some(ConversationCursor {
            address: fixture.request.address.clone(),
            history_generation: current.history_generation,
            before_offset: 1,
        });
        assert_eq!(
            fixture.reader.read(&fixture.binding, &fixture.request),
            Err(ConversationError::HistoryChanged)
        );
    }
}

#[test]
fn pagination_stops_at_a_reset_several_windows_behind_the_latest_message() {
    for kind in [AgentKind::Codex, AgentKind::ClaudeCode] {
        let mut fixture = Fixture::new(kind.clone());
        fixture.message("before the reset");
        reset(&fixture);
        write_internal_history(&fixture);
        fixture.message("after the reset");
        let latest = fixture.page();
        assert_eq!(text(&latest), "after the reset");
        let cursor = latest.next_cursor.unwrap();
        fixture.request.cursor = Some(ConversationCursor {
            before_offset: 1,
            ..cursor.clone()
        });
        assert_eq!(
            fixture.reader.read(&fixture.binding, &fixture.request),
            Err(ConversationError::HistoryChanged)
        );
        fixture.request.cursor = Some(cursor);
        let older = fixture.page();
        assert!(older.entries.is_empty());
        assert!(older.next_cursor.is_none());
        assert_eq!(older.history_generation, latest.history_generation);
        assert_eq!(
            older
                .partial
                .contains(&ConversationPartialReason::UnresolvedBranch),
            kind == AgentKind::Codex
        );
    }
}
