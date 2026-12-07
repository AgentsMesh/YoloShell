use super::query_support::Fixture;
use crate::{Mode, network::Job, terminal_input};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use yolo_hub_client_channels::{ControlError, ControlRequest};
use yolo_hub_rpc_protocol::{Command, Reply};
use yolo_hub_terminal_protocol::MAX_INPUT_BYTES;

const PASTE_TAIL_BYTES: usize = 99;
const SINGLE_JOB: usize = 1;

fn input(fixture: &mut Fixture, event: Event) {
    let hub = fixture.state.entry_hub;
    crate::actions::handle(&mut fixture.state, &fixture.jobs, hub, event);
}

fn next(fixture: &mut Fixture) -> ControlRequest {
    let Job::UserInput(request) = fixture.incoming.try_recv().unwrap() else {
        panic!("expected input");
    };
    request
}

fn bytes(request: &ControlRequest) -> &[u8] {
    let Command::Input { request } = &request.command else {
        panic!("expected input command")
    };
    &request.fields().data
}

fn accept(fixture: &mut Fixture, request: ControlRequest) {
    fixture.finish(request, Ok(Reply::Input { duplicate: false }), true);
    terminal_input::paste::pump(&mut fixture.state, &fixture.jobs);
}

#[test]
fn one_large_gesture_is_delivered_exactly_once_in_order_before_enter() {
    for bracketed in [true, false] {
        let mut fixture = Fixture::with_capacity(SINGLE_JOB);
        fixture.state.mode = Mode::Terminal;
        if bracketed {
            fixture.emit(b"\x1b[?2004h");
        }
        // The three-byte character straddles an input frame boundary.
        let body = format!(
            "{}中{}",
            "x".repeat(MAX_INPUT_BYTES - 1),
            "z".repeat(MAX_INPUT_BYTES + PASTE_TAIL_BYTES)
        );
        input(&mut fixture, Event::Paste(body.clone()));
        input(
            &mut fixture,
            Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        );
        let mut output = Vec::new();
        while !fixture.state.inputs.pending.is_empty() {
            let request = next(&mut fixture);
            assert!(bytes(&request).len() <= MAX_INPUT_BYTES);
            output.extend_from_slice(bytes(&request));
            terminal_input::paste::pump(&mut fixture.state, &fixture.jobs);
            assert!(fixture.incoming.try_recv().is_err());
            accept(&mut fixture, request);
        }
        let expected = if bracketed {
            format!("\x1b[200~{body}\x1b[201~\r")
        } else {
            format!("{body}\r")
        };
        assert_eq!(output.as_slice(), expected.as_bytes());
    }
}

#[test]
fn lost_receipt_or_navigation_discards_the_unissued_suffix_and_queued_enter() {
    for lose_receipt in [true, false] {
        let mut fixture = Fixture::new();
        fixture.state.mode = Mode::Terminal;
        input(&mut fixture, Event::Paste("y".repeat(MAX_INPUT_BYTES + 1)));
        let first = next(&mut fixture);
        input(
            &mut fixture,
            Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        );
        if lose_receipt {
            fixture.finish(
                first,
                Err(ControlError::Client(yolo_hub_client::ClientError::Remote(
                    yolo_hub_terminal_protocol::PublicError::OutcomeUnknown,
                ))),
                false,
            );
        } else {
            crate::tabs::sidebar(&mut fixture.state);
            fixture.state.sync_query_authority();
            fixture.state.mode = Mode::Terminal;
            accept(&mut fixture, first);
        }
        terminal_input::paste::pump(&mut fixture.state, &fixture.jobs);
        assert!(fixture.incoming.try_recv().is_err());
        assert!(fixture.state.inputs.pending.is_empty());
    }
}

#[test]
fn replacing_the_writer_between_frames_never_sends_the_suffix_to_the_new_writer() {
    let mut fixture = Fixture::new();
    fixture.state.mode = Mode::Terminal;
    input(&mut fixture, Event::Paste("x".repeat(MAX_INPUT_BYTES + 1)));
    let first = next(&mut fixture);
    fixture.state.retire_writer(fixture.target.address);
    fixture.state.sync_query_authority();
    let replacement = super::control_recovery_support::replacement(&fixture);
    fixture
        .state
        .record_grant(replacement, std::time::Instant::now());
    accept(&mut fixture, first);
    assert!(fixture.incoming.try_recv().is_err());
}

#[test]
fn navigation_closes_an_acknowledged_bracket_on_the_original_writer_only() {
    for lose_writer in [false, true] {
        let mut fixture = Fixture::new();
        fixture.state.mode = Mode::Terminal;
        fixture.emit(b"\x1b[?2004h");
        input(&mut fixture, Event::Paste("q".repeat(MAX_INPUT_BYTES * 2)));
        let opener = next(&mut fixture);
        assert!(bytes(&opener).starts_with(yolo_tui_input::PASTE_START.as_bytes()));
        crate::tabs::sidebar(&mut fixture.state);
        fixture.state.sync_query_authority();
        if lose_writer {
            fixture.state.retire_writer(fixture.target.address);
            let grant = super::control_recovery_support::replacement(&fixture);
            fixture.state.record_grant(grant, std::time::Instant::now());
        }
        accept(&mut fixture, opener);
        if !lose_writer {
            let closer = next(&mut fixture);
            assert_eq!(bytes(&closer), yolo_tui_input::PASTE_END.as_bytes());
            assert_eq!(closer.generation, fixture.state.control_generation);
            let Command::Input { request } = &closer.command else {
                unreachable!()
            };
            assert_eq!(request.fields().grant, fixture.grant);
            accept(&mut fixture, closer);
        }
        assert!(fixture.incoming.try_recv().is_err());
    }
}

#[test]
fn a_never_sent_closer_can_be_delivered_once_and_an_uncertain_closer_is_not_replayed() {
    let mut fixture = Fixture::new();
    fixture.state.mode = Mode::Terminal;
    fixture.emit(b"\x1b[?2004h");
    input(&mut fixture, Event::Paste("q".repeat(MAX_INPUT_BYTES + 1)));
    let opener = next(&mut fixture);
    crate::tabs::sidebar(&mut fixture.state);
    fixture.state.sync_query_authority();
    accept(&mut fixture, opener);
    let unsent = next(&mut fixture);
    assert_eq!(bytes(&unsent), yolo_tui_input::PASTE_END.as_bytes());
    crate::channel_events::not_sent(&mut fixture.state, unsent);
    terminal_input::paste::pump(&mut fixture.state, &fixture.jobs);
    let closer = next(&mut fixture);
    assert_eq!(bytes(&closer), yolo_tui_input::PASTE_END.as_bytes());
    let error = yolo_hub_client::ClientError::Remote(
        yolo_hub_terminal_protocol::PublicError::OutcomeUnknown,
    );
    fixture.finish(closer, Err(ControlError::Client(error)), true);
    terminal_input::paste::pump(&mut fixture.state, &fixture.jobs);
    assert!(fixture.incoming.try_recv().is_err());
}
