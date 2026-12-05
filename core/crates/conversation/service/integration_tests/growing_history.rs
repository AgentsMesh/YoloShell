use super::{constants::*, fixtures::Fixture};
use serde_json::json;
use std::{fs::OpenOptions, io::Write, os::unix::fs::FileExt};
use yolo_agent_contract::AgentKind;
use yolo_conversation_protocol::*;
use yolo_conversation_transcript::{FULL_PREFIX_BUDGET, READ_WINDOW_BYTES};

const TURN: &str = "last visible turn before the internal traffic";
const RECORD_PADDING: usize = 128 * 1024;
const MAX_STEPS: usize = 12;
const INTERIOR_DISTANCE: u64 = 40;

fn internal(fixture: &Fixture) -> &'static str {
    if fixture.binding.kind == AgentKind::Codex {
        TURN_CONTEXT
    } else {
        "progress"
    }
}

fn sparse_session(kind: AgentKind) -> Fixture {
    let fixture = Fixture::new(kind);
    let mut file = OpenOptions::new().append(true).open(&fixture.path).unwrap();
    file.set_len(FULL_PREFIX_BUDGET).unwrap();
    file.write_all(b"\n").unwrap();
    fixture.message(TURN);
    let ignored = format!(
        "{}\n",
        json!({"type":internal(&fixture),"padding":"x".repeat(RECORD_PADDING)})
    );
    for _ in 0..=READ_WINDOW_BYTES / ignored.len() as u64 {
        file.write_all(ignored.as_bytes()).unwrap();
    }
    fixture
}

fn visible(page: &ConversationPage) -> &str {
    match page.entries.last().unwrap().parts.last().unwrap() {
        ConversationPart::Text { text } => text,
        other => panic!("unexpected part {other:?}"),
    }
}

#[test]
fn growing_head_finishes_a_pinned_scan_without_restarting_on_each_append() {
    for kind in [AgentKind::Codex, AgentKind::ClaudeCode] {
        let mut fixture = sparse_session(kind);
        let mut continuation = None;
        let mut page = None;
        for _ in 0..MAX_STEPS {
            let step = fixture
                .reader
                .read_step(&fixture.binding, &fixture.request, &mut continuation)
                .unwrap();
            if let Some(ConversationReadResult::Page { page: found }) = step {
                page = Some(found);
                break;
            }
            fixture.append(json!({"type":internal(&fixture)}));
        }
        let head = page.expect("a new append between every bounded step must not restart the head");
        assert_eq!(visible(&head), TURN);
        head.validate_for(&fixture.request).unwrap();
        fixture.request.cursor = head.next_cursor;
        assert!(matches!(
            fixture.reader.read(&fixture.binding, &fixture.request),
            Err(ConversationError::HistoryChanged)
        ));
        fixture.request.cursor = None;
        fixture.message("new head after the capture");
        assert_eq!(visible(&fixture.page()), "new head after the capture");
    }
}

#[test]
fn cursorless_growth_rechecks_all_consumed_windows_after_an_interior_rewrite() {
    let fixture = sparse_session(AgentKind::Codex);
    let mut continuation = None;
    assert!(
        fixture
            .reader
            .read_step(&fixture.binding, &fixture.request, &mut continuation)
            .unwrap()
            .is_none()
    );
    let file = OpenOptions::new().write(true).open(&fixture.path).unwrap();
    file.write_all_at(b"y", file.metadata().unwrap().len() - INTERIOR_DISTANCE)
        .unwrap();
    fixture.append(json!({"type":TURN_CONTEXT}));
    let result = loop {
        match fixture
            .reader
            .read_step(&fixture.binding, &fixture.request, &mut continuation)
        {
            Ok(None) => {}
            other => break other,
        }
    };
    assert_eq!(result, Err(ConversationError::EvidenceChanged));
    assert_eq!(visible(&fixture.page()), TURN);
}

#[test]
fn later_watch_can_finish_a_captured_page_after_an_internal_append() {
    let fixture = sparse_session(AgentKind::Codex);
    let mut first_watch = None;
    assert!(
        fixture
            .reader
            .read_step(&fixture.binding, &fixture.request, &mut first_watch)
            .unwrap()
            .is_none()
    );
    let (snapshot, _) = first_watch.unwrap();
    fixture.append(json!({"type":TURN_CONTEXT}));
    let mut later_watch = None;
    assert!(
        fixture
            .reader
            .read_step(&fixture.binding, &fixture.request, &mut later_watch)
            .unwrap()
            .is_none()
    );
    assert_eq!(later_watch.unwrap().0, snapshot);
    let mut page = None;
    for _ in 0..MAX_STEPS {
        if let Some(ConversationReadResult::Page { page: found }) = fixture
            .reader
            .read_step(&fixture.binding, &fixture.request, &mut None)
            .unwrap()
        {
            page = Some(found);
            break;
        }
    }
    assert_eq!(
        visible(&page.expect("successive short watch requests should finish")),
        TURN
    );
}

#[test]
fn later_watch_observes_a_native_reset_after_an_earlier_watch_timed_out() {
    for kind in [AgentKind::Codex, AgentKind::ClaudeCode] {
        let fixture = sparse_session(kind);
        assert!(
            fixture
                .reader
                .read_step(&fixture.binding, &fixture.request, &mut None)
                .unwrap()
                .is_none()
        );
        fixture.append(if fixture.binding.kind == AgentKind::Codex {
            json!({"type":EVENT_MESSAGE,"payload":{"type":THREAD_ROLLED_BACK}})
        } else {
            json!({"type":"system","subtype":"clear"})
        });
        fixture.message("after native reset");
        let current = fixture.page();
        assert_eq!(current.entries.len(), 1);
        assert_eq!(visible(&current), "after native reset");
        assert!(current.next_cursor.is_none());
    }
}
