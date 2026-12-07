use super::*;
use std::io::Write;
use yolo_terminal_model::{ExitReason, ExitRecord};

const HISTORY_BUDGET: u32 = 1024;

#[test]
fn finished_output_is_observational_and_cannot_cross_resume_epochs() {
    let (_root, namespace, paths, id, epoch) = fixture();
    let mut manifest: TerminalManifest = namespace.read_json(&paths.manifest(id)).unwrap();
    manifest.archived = false;
    namespace
        .write_json(&paths.manifest(id), &manifest)
        .unwrap();
    let mut runtime: RuntimeRecord = namespace.read_json(&paths.runtime_record(id)).unwrap();
    runtime.schema_version = yolo_application_support::constants::RUNTIME_RECORD_SCHEMA_VERSION;
    runtime.worker_pid = std::process::id();
    runtime.worker_start_time =
        yolo_process_identity::process_start_time(runtime.worker_pid).unwrap();
    runtime.child_pid = runtime.worker_pid;
    runtime.child_start_time = runtime.worker_start_time;
    namespace
        .write_json(&paths.runtime_record(id), &runtime)
        .unwrap();

    let path = paths.journal(id);
    let mut journal = Journal::open(&path, epoch).unwrap();
    let confirmed = b"committed terminal output";
    journal.append(confirmed).unwrap();
    drop(journal);
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"uncommitted crash tail")
        .unwrap();
    let bytes_before = std::fs::read(&path).unwrap();
    let request = || RetainedHistoryRequest {
        terminal_id: id,
        runtime_epoch: epoch,
        max_bytes: HISTORY_BUDGET,
    };
    assert_eq!(
        read(&namespace, &paths, "boot", request())
            .unwrap_err()
            .code,
        yolo_wire::error_code::CONFLICT
    );

    // A live process cannot be made finished by a stale or stray exit marker.
    private(&paths.events_dir(id));
    let mut exit = ExitRecord {
        runtime_epoch: Uuid::new_v4(),
        code: Some(0),
        signal: None,
        reason: ExitReason::Natural,
        observed_at_ms: 1,
        last_output_sequence: 1,
    };
    namespace.write_json(&paths.exit_record(id), &exit).unwrap();
    assert!(read(&namespace, &paths, "boot", request()).is_err());
    exit.runtime_epoch = epoch;
    namespace.write_json(&paths.exit_record(id), &exit).unwrap();
    assert!(read(&namespace, &paths, "boot", request()).is_err());

    // The exact child has gone, but the Worker is still draining attachments.
    runtime.child_start_time = runtime.child_start_time.saturating_add(1);
    namespace
        .write_json(&paths.runtime_record(id), &runtime)
        .unwrap();
    // A live Worker may record Lost as a provisional fault before its final output drain.
    exit.reason = ExitReason::Lost;
    namespace.write_json(&paths.exit_record(id), &exit).unwrap();
    assert!(read(&namespace, &paths, "boot", request()).is_err());
    exit.reason = ExitReason::Natural;
    exit.last_output_sequence += 1;
    namespace.write_json(&paths.exit_record(id), &exit).unwrap();
    assert!(read(&namespace, &paths, "boot", request()).is_err());
    exit.last_output_sequence -= 1;
    namespace.write_json(&paths.exit_record(id), &exit).unwrap();
    let result = read(&namespace, &paths, "boot", request()).unwrap();
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(result.data_base64)
            .unwrap(),
        confirmed
    );

    // A previous-boot runtime can be proven lost without any exit record.
    std::fs::remove_file(paths.exit_record(id)).unwrap();
    let result = read(&namespace, &paths, "new-boot", request()).unwrap();
    assert_eq!(result.runtime_epoch, epoch);
    assert_eq!(std::fs::read(&path).unwrap(), bytes_before);
    assert!(
        !namespace
            .read_json::<TerminalManifest>(&paths.manifest(id))
            .unwrap()
            .archived
    );
    runtime.runtime_epoch = Uuid::new_v4();
    namespace
        .write_json(&paths.runtime_record(id), &runtime)
        .unwrap();
    assert!(read(&namespace, &paths, "new-boot", request()).is_err());
}

#[test]
fn compacted_history_replays_committed_output_after_the_snapshot() {
    let (_root, namespace, paths, id, epoch) = fixture();
    let mut journal = Journal::open(paths.journal(id), epoch).unwrap();
    journal.append(b"before").unwrap();
    let barrier = journal.last_sequence();
    journal.compact_through(barrier).unwrap();
    write_snapshot(
        &paths.snapshot(id),
        &TerminalSnapshot {
            runtime_epoch: epoch,
            barrier_sequence: barrier,
            data: b"snapshot".to_vec(),
            cols: 80,
            rows: 24,
        },
    )
    .unwrap();
    journal.append(b" and final output").unwrap();
    let result = read(
        &namespace,
        &paths,
        "boot",
        RetainedHistoryRequest {
            terminal_id: id,
            runtime_epoch: epoch,
            max_bytes: HISTORY_BUDGET,
        },
    )
    .unwrap();
    assert!(result.truncated);
    assert_eq!(result.from_sequence, barrier);
    assert_eq!(result.next_sequence, journal.last_sequence() + 1);
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(result.data_base64)
            .unwrap(),
        b"snapshot and final output"
    );
}
