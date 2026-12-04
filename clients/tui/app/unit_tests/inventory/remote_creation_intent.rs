use super::inventory_machine_open::remote_state;
use crate::{Mode, State, network::Job};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use tokio::sync::mpsc;
use yolo_hub_client_channels::{ControlEvent, ControlRequest};
use yolo_hub_identity::HubId;
use yolo_hub_rpc_protocol::{Command, Reply, RouteCapabilities};

fn key(state: &mut State, jobs: &mpsc::Sender<Job>, key: KeyCode) {
    crate::actions::handle(
        state,
        jobs,
        state.entry_hub,
        Event::Key(KeyEvent::new(key, KeyModifiers::NONE)),
    );
}

fn query(rx: &mut mpsc::Receiver<Job>, remote: HubId) -> ControlRequest {
    let Job::Call {
        generation,
        origin,
        command,
    } = rx.try_recv().unwrap()
    else {
        panic!("expected route probe");
    };
    assert!(matches!(command, Command::GetRouteCapabilities { target } if target == remote));
    ControlRequest {
        generation,
        destination: origin,
        command,
        validity: None,
    }
}

fn answer(state: &mut State, jobs: &mpsc::Sender<Job>, request: ControlRequest) {
    crate::channel_events::apply(
        state,
        jobs,
        ControlEvent::Finished {
            request,
            result: Ok(Reply::RouteCapabilities {
                capabilities: RouteCapabilities {
                    lifecycle: true,
                    ..Default::default()
                },
            }),
            connected: true,
        },
    );
}

#[test]
fn observing_directory_access_never_submits_an_edited_or_cancelled_form() {
    for cancel in [false, true] {
        let (mut state, remote) = remote_state(None);
        let (jobs, mut rx) = mpsc::channel(8);
        key(&mut state, &jobs, KeyCode::Char('n'));
        let request = query(&mut rx, remote);
        key(&mut state, &jobs, KeyCode::Char('z'));
        if cancel {
            key(&mut state, &jobs, KeyCode::Esc);
        }
        answer(&mut state, &jobs, request);
        assert!(rx.try_recv().is_err());
        assert_eq!(
            state.mode,
            if cancel {
                Mode::Inventory
            } else {
                Mode::Directory
            }
        );
    }
}

#[test]
fn explicit_submission_resumes_once_with_the_selected_directory() {
    let (mut state, remote) = remote_state(None);
    let (jobs, mut rx) = mpsc::channel(8);
    key(&mut state, &jobs, KeyCode::Char('n'));
    let request = query(&mut rx, remote);
    state.entry = "/tmp/remote-project".into();
    key(&mut state, &jobs, KeyCode::Enter);
    assert!(rx.try_recv().is_err());
    answer(&mut state, &jobs, request.clone());
    let Job::Call {
        origin,
        command: Command::Create { request: shell },
        ..
    } = rx.try_recv().unwrap()
    else {
        panic!("expected an explicit create");
    };
    assert_eq!(origin, remote);
    assert_eq!(shell.fields().cwd, "/tmp/remote-project");
    answer(&mut state, &jobs, request);
    assert!(rx.try_recv().is_err());
}

#[test]
fn leaving_a_machine_while_its_activation_is_pending_keeps_the_new_focus() {
    let (mut state, remote) = remote_state(None);
    let (jobs, mut rx) = mpsc::channel(8);
    key(&mut state, &jobs, KeyCode::Enter);
    let request = query(&mut rx, remote);
    let local = state.entry_hub;
    crate::machine_activation::select_machine(&mut state, local);
    answer(&mut state, &jobs, request);
    assert_eq!(state.tabs.machine(), local);
    assert!(rx.try_recv().is_err());
}

#[test]
fn confirmed_access_allows_new_tab_on_a_machine_with_an_existing_terminal() {
    let (mut state, remote) = remote_state(None);
    let session = super::fixtures::agent().1;
    let address = session.fields().address;
    // Build the machine catalogue from the same terminal identity used for selection.
    let mut summary = state.inventory.machines.remove(&remote).unwrap();
    summary.hub_id = address.hub_id;
    state.inventory.machines.insert(address.hub_id, summary);
    state.replace_terminals(vec![session]);
    crate::machine_activation::select_machine(&mut state, address.hub_id);
    let (jobs, mut rx) = mpsc::channel(8);
    crate::machine_activation::activate(&mut state, &jobs, address.hub_id);
    assert_eq!(state.focused_terminal(), Some(address));
    while rx.try_recv().is_ok() {}
    state.prefix = true;
    key(&mut state, &jobs, KeyCode::Char('c'));
    let request = query(&mut rx, address.hub_id);
    answer(&mut state, &jobs, request);
    assert!(matches!(rx.try_recv(), Ok(Job::Call {
        origin, command: Command::Create { .. }, ..
    }) if origin == address.hub_id));
    assert!(rx.try_recv().is_err());
}

#[test]
fn cancel_or_edit_after_submit_retires_the_submitted_directory() {
    for navigation in [KeyCode::Esc, KeyCode::Char('x')] {
        let (mut state, remote) = remote_state(None);
        let (jobs, mut rx) = mpsc::channel(8);
        key(&mut state, &jobs, KeyCode::Char('n'));
        let request = query(&mut rx, remote);
        key(&mut state, &jobs, KeyCode::Enter);
        key(&mut state, &jobs, navigation);
        answer(&mut state, &jobs, request);
        assert!(rx.try_recv().is_err());
    }
}
