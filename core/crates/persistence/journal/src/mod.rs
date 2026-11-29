use crc32fast::Hasher;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use uuid::Uuid;

use crate::model::{OutputChunk, TerminalSnapshot};
pub use yolo_journal_format::JournalError;
use yolo_journal_format::{commit_cursor_format, header, snapshot_format};
use crate::paths::identity::FileIdentity;
use crate::paths::private_file::PrivateFileEntry;

#[path = "append.rs"]
mod append;
#[path = "append_batch.rs"]
mod append_batch;
#[path = "commit_cursor.rs"]
mod commit_cursor;
#[path = "compact.rs"]
mod compact;
#[path = "constants.rs"]
mod constants;
#[path = "open.rs"]
mod open;
#[path = "read.rs"]
mod read;
#[path = "reconcile.rs"]
mod reconcile;
#[path = "reconcile_retained.rs"]
mod reconcile_retained;
#[path = "reconcile_retained_batch.rs"]
mod reconcile_retained_batch;
#[path = "reconcile_retained_confirm.rs"]
mod reconcile_retained_confirm;
#[path = "reconcile_retained_outcome.rs"]
mod reconcile_retained_outcome;
#[path = "record.rs"]
mod record;
#[path = "retained_evidence.rs"]
mod retained_evidence;
#[path = "scan.rs"]
mod scan;
#[path = "snapshot.rs"]
mod snapshot;
#[cfg(any(test, feature = "runtime-component-tests"))]
#[path = "../test_support/tests_retained_hooks.rs"]
mod tests_retained_hooks;

#[cfg(any(test, feature = "runtime-component-tests"))]
#[path = "../test_support/append.rs"]
mod append_test_support;
#[cfg(any(test, feature = "runtime-component-tests"))]
pub use append_test_support::AppendStage;
#[cfg(any(test, feature = "runtime-component-tests"))]
#[path = "../test_support/runtime_api.rs"]
mod runtime_test_support;
use commit_cursor::{CommitCursor, LoadedCursor};
use constants::*;
use header::JournalHeader;
pub use reconcile::AppendAttempt;
pub use reconcile_retained_outcome::{RetainedAppendBatchOutcome, RetainedAppendOutcome};
use record::{checksum_payload, read_payload, write_record};
pub use retained_evidence::RetainedJournalEvidence;
#[cfg(any(test, feature = "yolo-test-support"))]
#[path = "../test_support/retained_cursor.rs"]
mod retained_cursor_test_support;
#[cfg(any(test, feature = "yolo-test-support"))]
pub use retained_cursor_test_support::retained_cursor_path_for_test;
pub use snapshot::write_snapshot_retained;
pub use snapshot::{read_snapshot, write_snapshot};
pub use read::CommittedJournal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecordKind {
    Output,
    Cursor,
}

#[derive(Debug, Clone)]
struct RecordIndex {
    runtime_epoch: Uuid,
    sequence: u64,
    payload_offset: u64,
    payload_len: u32,
    checksum: u32,
}

#[derive(Debug)]
pub struct Journal {
    entry: PrivateFileEntry,
    file: File,
    identity: FileIdentity,
    header: JournalHeader,
    commit_cursor: CommitCursor,
    runtime_epoch: Uuid,
    records: VecDeque<RecordIndex>,
    retained_from_sequence: u64,
    last_sequence: u64,
    disk_bytes: u64,
    max_disk_bytes: u64,
    write_healthy: bool,
    #[cfg(any(test, feature = "runtime-component-tests"))]
    append_fault: Option<append_test_support::AppendFault>,
    #[cfg(any(test, feature = "runtime-component-tests"))]
    reconcile_faults: usize,
    #[cfg(any(test, feature = "runtime-component-tests"))]
    retained_reconcile_faults: usize,
}

#[cfg(test)]
#[cfg(any(not(test), feature = "yolo-unit-tests"))]
include!("../unit_tests/module_wiring.rs");
