use super::*;

impl Journal {
    pub fn runtime_epoch(&self) -> Uuid {
        self.runtime_epoch
    }

    pub fn retained_from_sequence(&self) -> u64 {
        self.retained_from_sequence
    }

    pub fn last_sequence(&self) -> u64 {
        self.last_sequence
    }

    pub fn disk_bytes(&self) -> Result<u64, JournalError> {
        self.identity.verify_file_bounded(
            &self.file,
            self.disk_bytes,
            self.entry.path(),
            self.max_disk_bytes,
        )?;
        Ok(self.disk_bytes)
    }

    pub fn max_disk_bytes(&self) -> u64 {
        self.max_disk_bytes
    }

    pub fn replay_after(
        &mut self,
        sequence: u64,
        byte_limit: usize,
    ) -> Result<Vec<OutputChunk>, JournalError> {
        self.identity.verify_file_bounded(
            &self.file,
            self.disk_bytes,
            self.entry.path(),
            self.max_disk_bytes,
        )?;
        let selected = self
            .records
            .iter()
            .filter(|record| record.sequence > sequence);
        let chunks = read_chunks(&mut self.file, selected, self.runtime_epoch, byte_limit)?;
        self.identity.verify_file_bounded(
            &self.file,
            self.disk_bytes,
            self.entry.path(),
            self.max_disk_bytes,
        )?;
        self.entry
            .verify_current_unchanged(self.identity, self.max_disk_bytes)?;
        Ok(chunks)
    }
}

fn read_chunks<'a>(
    file: &mut File,
    records: impl Iterator<Item = &'a RecordIndex>,
    runtime_epoch: Uuid,
    byte_limit: usize,
) -> Result<Vec<OutputChunk>, JournalError> {
    let mut remaining = byte_limit;
    let mut chunks = Vec::new();
    for record in records {
        let Some(after) = remaining.checked_sub(record.payload_len as usize) else {
            break;
        };
        let data = read_payload(file, record)?;
        if crc32fast::hash(&data) != record.checksum {
            return Err(JournalError::Corrupt {
                sequence: record.sequence,
            });
        }
        chunks.push(OutputChunk {
            runtime_epoch,
            sequence: record.sequence,
            data,
        });
        remaining = after;
    }
    Ok(chunks)
}

/// A reader pinned to the published journal prefix. It never runs the
/// writer's recovery, truncation or temporary-file cleanup paths.
pub struct CommittedJournal {
    file: File,
    entry: PrivateFileEntry,
    identity: FileIdentity,
    header: JournalHeader,
    committed: u64,
    epoch: Uuid,
    index: scan::ScanState,
}

impl CommittedJournal {
    pub fn open(entry: PrivateFileEntry, epoch: Uuid) -> Result<Self, JournalError> {
        let (mut file, identity) = entry.open_read(MAX_JOURNAL_DISK_BYTES)?.into_parts();
        let header = header::read_header(&mut file)?;
        let cursor = entry.sibling_with_suffix(COMMIT_FILE_SUFFIX)?;
        let committed = commit_cursor::observed_prefix(&cursor, header, identity.length())?;
        let index = scan::scan_committed(&mut file, committed, epoch)?;
        Ok(Self {
            file,
            entry,
            identity,
            header,
            committed,
            epoch,
            index,
        })
    }

    pub fn retained_from_sequence(&self) -> u64 {
        self.index.retained_from
    }

    pub fn last_sequence(&self) -> u64 {
        self.index.last_sequence
    }

    pub fn replay_after(
        &mut self,
        sequence: u64,
        limit: usize,
    ) -> Result<Vec<OutputChunk>, JournalError> {
        let selected = self
            .index
            .records
            .iter()
            .filter(|record| record.sequence > sequence);
        let chunks = read_chunks(&mut self.file, selected, self.epoch, limit)?;
        let cursor = self.entry.sibling_with_suffix(COMMIT_FILE_SUFFIX)?;
        if commit_cursor::observed_prefix(&cursor, self.header, self.identity.length())?
            != self.committed
        {
            return Err(JournalError::WriteStateUncertain);
        }
        self.entry
            .verify_current_unchanged(self.identity, MAX_JOURNAL_DISK_BYTES)?;
        Ok(chunks)
    }
}
