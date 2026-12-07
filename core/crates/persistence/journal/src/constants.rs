pub(super) use yolo_journal_format::constants::*;
pub(super) const MAX_JOURNAL_DISK_BYTES: u64 = 64 * 1024 * 1024;
pub(super) const DEFAULT_MAX_DISK_BYTES: u64 = MAX_JOURNAL_DISK_BYTES;
pub(super) const CHECKSUM_BUFFER_BYTES: usize = 16 * 1024;
pub(super) const INITIAL_RETAINED_SEQUENCE: u64 = 1;
pub(super) const INITIAL_CURSOR_REVISION: u64 = 0;
pub(super) const CURSOR_REVISION_INCREMENT: u64 = 1;
pub(super) const TEMPORARY_SUFFIX: &str = ".tmp";
pub(super) const COMPACT_TEMPORARY_PREFIX: &str = ".yolo-journal-compact-";
pub(super) const SNAPSHOT_TEMPORARY_PREFIX: &str = ".yolo-snapshot-";
pub(super) const COMMIT_TEMPORARY_PREFIX: &str = ".yolo-journal-commit-";
pub(super) const COMMIT_FILE_SUFFIX: &str = ".commit";
#[cfg(any(test, feature = "runtime-component-tests"))]
pub(super) const APPEND_FAULT_MESSAGE: &str = "injected journal append uncertainty";
#[cfg(any(test, feature = "runtime-component-tests"))]
pub(super) const RECONCILE_FAULT_MESSAGE: &str = "injected journal reconcile failure";
