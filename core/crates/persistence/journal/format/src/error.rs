use thiserror::Error;

#[derive(Debug, Error)]
pub enum JournalError {
    #[error("journal I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("journal record {sequence} is corrupt")]
    Corrupt { sequence: u64 },
    #[error("journal format is invalid")]
    InvalidFormat,
    #[error("journal payload is too large")]
    PayloadTooLarge,
    #[error("journal disk limit would be exceeded")]
    DiskLimitExceeded,
    #[error("journal sequence is exhausted")]
    SequenceExhausted,
    #[error("journal cursor publication revision is exhausted")]
    CursorRevisionExhausted,
    #[error("journal write state is uncertain; reopen is required")]
    WriteStateUncertain,
    #[error("durable journal validation failed: {0}")]
    Durability(#[from] anyhow::Error),
    #[error("snapshot encoding failed: {0}")]
    SnapshotEncode(rmp_serde::encode::Error),
    #[error("snapshot decoding failed: {0}")]
    SnapshotDecode(rmp_serde::decode::Error),
}

impl JournalError {
    pub fn retryable_without_reconcile(&self) -> bool {
        matches!(self, Self::Io(_) | Self::Durability(_))
    }
}
