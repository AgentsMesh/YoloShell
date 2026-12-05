//! Read the committed output of an exact finished or archived runtime.

use base64::Engine;
use yolo_host_runtime_views::{process_identity_is_gone, runtime_loss};
use yolo_journal::{CommittedJournal, read_snapshot};
use yolo_paths::Paths;
use yolo_paths::namespace_lease::NamespaceLease;
use yolo_runtime_protocol::{RetainedHistoryRequest, RetainedHistoryResult};
use yolo_terminal_model::{ExitReason, ExitRecord, RuntimeRecord, TerminalManifest};
use yolo_wire::ErrorBody;

const MAX_BYTES: u32 = 4 * 1024 * 1024;
const UNAVAILABLE: &str = "retained history is unavailable";
const NOT_FINISHED: &str = "retained history requires a settled terminal runtime";
const RUNTIME_MISMATCH: &str = "retained history runtime epoch does not match";

/// Keep the epoch frozen against Resume even if the calling RPC disconnects
/// while the blocking journal read finishes.
pub async fn read_locked(
    guard: tokio::sync::OwnedMutexGuard<()>,
    namespace: std::sync::Arc<NamespaceLease>,
    paths: Paths,
    boot: String,
    request: RetainedHistoryRequest,
) -> Result<RetainedHistoryResult, ErrorBody> {
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        read(&namespace, &paths, &boot, request)
    })
    .await
    .map_err(|_| ErrorBody::internal("terminal history reader stopped"))?
}

pub fn read(
    namespace: &NamespaceLease,
    paths: &Paths,
    boot: &str,
    request: RetainedHistoryRequest,
) -> Result<RetainedHistoryResult, ErrorBody> {
    if request.max_bytes == 0 || request.max_bytes > MAX_BYTES {
        return Err(ErrorBody::invalid(
            "retained history byte budget is invalid",
        ));
    }
    let terminal_id = request.terminal_id;
    let manifest: TerminalManifest = namespace
        .read_json(&paths.manifest(terminal_id))
        .map_err(|_| ErrorBody::not_found(UNAVAILABLE))?;
    if manifest.terminal_id != terminal_id {
        return Err(ErrorBody::conflict(RUNTIME_MISMATCH));
    }
    let runtime: RuntimeRecord = namespace
        .read_json(&paths.runtime_record(terminal_id))
        .map_err(|_| ErrorBody::not_found(UNAVAILABLE))?;
    if runtime.terminal_id != terminal_id || runtime.runtime_epoch != request.runtime_epoch {
        return Err(ErrorBody::conflict(RUNTIME_MISMATCH));
    }
    let completed = if manifest.archived || runtime_loss::identities_proven_gone(&runtime, boot) {
        None
    } else {
        let exit = namespace
            .read_json::<ExitRecord>(&paths.exit_record(terminal_id))
            .ok()
            .filter(|exit| {
                exit.runtime_epoch == request.runtime_epoch && exit.reason == ExitReason::Natural
            });
        if !runtime_loss::runtime_record_identity_is_verifiable(&runtime, terminal_id)
            || !process_identity_is_gone(runtime.child_pid, runtime.child_start_time)
            || exit.is_none()
        {
            return Err(ErrorBody::conflict(NOT_FINISHED));
        }
        exit
    };
    let (data, from_sequence, next_sequence, truncated) =
        read_stream(namespace, paths, &request, completed.as_ref())?;
    if let Some(expected) = completed {
        let exit = namespace
            .read_json::<ExitRecord>(&paths.exit_record(terminal_id))
            .ok();
        if exit.as_ref() != Some(&expected) {
            return Err(ErrorBody::conflict(NOT_FINISHED));
        }
    }
    let current: RuntimeRecord = namespace
        .read_json(&paths.runtime_record(terminal_id))
        .map_err(|_| ErrorBody::conflict(RUNTIME_MISMATCH))?;
    if !current.has_same_process_identity(&runtime) {
        return Err(ErrorBody::conflict(RUNTIME_MISMATCH));
    }
    Ok(RetainedHistoryResult {
        runtime_epoch: request.runtime_epoch,
        data_base64: base64::engine::general_purpose::STANDARD.encode(data),
        from_sequence,
        next_sequence,
        truncated,
    })
}

fn read_stream(
    namespace: &NamespaceLease,
    paths: &Paths,
    request: &RetainedHistoryRequest,
    completed: Option<&ExitRecord>,
) -> Result<(Vec<u8>, u64, u64, bool), ErrorBody> {
    let path = paths.journal(request.terminal_id);
    if namespace
        .file_is_missing(&path)
        .map_err(|_| ErrorBody::internal(UNAVAILABLE))?
    {
        return Err(ErrorBody::not_found(UNAVAILABLE));
    }
    let entry = namespace
        .file(&path)
        .map_err(|_| ErrorBody::not_found(UNAVAILABLE))?;
    let mut journal = CommittedJournal::open(entry, request.runtime_epoch)
        .map_err(|_| ErrorBody::internal(UNAVAILABLE))?;
    let last = journal.last_sequence();
    if completed.is_some_and(|exit| exit.last_output_sequence != last) {
        return Err(ErrorBody::conflict(NOT_FINISHED));
    }
    let retained_from = journal.retained_from_sequence();
    let screen = if retained_from > 1 {
        snapshot(namespace, paths, request).filter(|snap| {
            snap.barrier_sequence <= last
                && snap.barrier_sequence.saturating_add(1) >= retained_from
        })
    } else {
        None
    };
    let (barrier, mut data) = screen.map_or_else(
        || (None, Vec::new()),
        |snap| {
            (
                Some(snap.barrier_sequence),
                bounded(snap.data, request.max_bytes),
            )
        },
    );
    let chunks = journal
        .replay_after(
            barrier.unwrap_or(0),
            request.max_bytes as usize - data.len(),
        )
        .map_err(|_| ErrorBody::internal(UNAVAILABLE))?;
    let from = barrier
        .or_else(|| chunks.first().map(|c| c.sequence))
        .unwrap_or(retained_from);
    let through = chunks.last().map(|c| c.sequence).or(barrier).unwrap_or(0);
    for chunk in chunks {
        data.extend_from_slice(&chunk.data);
    }
    Ok((
        data,
        from,
        last.saturating_add(1),
        retained_from > 1 || through < last,
    ))
}

fn snapshot(
    namespace: &NamespaceLease,
    paths: &Paths,
    request: &RetainedHistoryRequest,
) -> Option<yolo_terminal_model::TerminalSnapshot> {
    let path = paths.snapshot(request.terminal_id);
    if namespace.file_is_missing(&path).ok()? {
        return None;
    }
    let snapshot = read_snapshot(&path).ok()?;
    (snapshot.runtime_epoch == request.runtime_epoch).then_some(snapshot)
}

fn bounded(mut data: Vec<u8>, max_bytes: u32) -> Vec<u8> {
    let limit = max_bytes as usize;
    if data.len() <= limit {
        return data;
    }
    let excess = data.len() - limit;
    data.drain(..excess);
    data
}
