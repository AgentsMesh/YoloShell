use super::*;

pub(in crate::journal) fn observed_prefix(
    entry: &PrivateFileEntry,
    header: JournalHeader,
    length: u64,
) -> Result<u64, JournalError> {
    let record = match read_cursor(entry)? {
        Some((current, _)) => {
            compatible_retired_identity(entry, current)?;
            (current.generation == header.generation).then_some(current)
        }
        None => read_retired_cursor(entry)?.map(|(retired, _)| retired),
    };
    match record {
        Some(record) => committed_prefix(record, header, length),
        None if length == header.sealed_bytes => Ok(length),
        None => Err(JournalError::InvalidFormat),
    }
}

pub(super) fn committed_prefix(
    record: CursorRecord,
    header: JournalHeader,
    length: u64,
) -> Result<u64, JournalError> {
    if record.generation != header.generation
        || !(header.sealed_bytes..=length).contains(&record.committed_bytes)
    {
        return Err(JournalError::InvalidFormat);
    }
    Ok(record.committed_bytes)
}

pub(super) fn restore_retired_cursor(
    entry: &PrivateFileEntry,
    header: JournalHeader,
    file_len: u64,
) -> Result<Option<(CursorRecord, FileIdentity)>, JournalError> {
    let Some((record, identity)) = read_retired_cursor(entry)? else {
        return Ok(None);
    };
    committed_prefix(record, header, file_len)?;
    entry.restore_isolated_retained(identity, RETAINED_CURSOR_BYTES as u64)?;
    Ok(Some(retained::read_retained_cursor(entry)?))
}

pub(super) fn settle_retired_cursor(
    entry: &PrivateFileEntry,
    current: CursorRecord,
) -> Result<(), JournalError> {
    if let Some(identity) = compatible_retired_identity(entry, current)? {
        entry.recycle_isolated_retained(identity, RETAINED_CURSOR_BYTES as u64)?;
    }
    Ok(())
}

fn compatible_retired_identity(
    entry: &PrivateFileEntry,
    current: CursorRecord,
) -> Result<Option<FileIdentity>, JournalError> {
    let Some((retired, identity)) = read_retired_cursor(entry)? else {
        return Ok(None);
    };
    let same_revision = retired.publication_revision == current.publication_revision;
    if retired.generation != current.generation
        || retired.publication_revision > current.publication_revision
        || (same_revision && retired != current)
    {
        return Err(JournalError::InvalidFormat);
    }
    Ok(Some(identity))
}

fn read_retired_cursor(
    entry: &PrivateFileEntry,
) -> Result<Option<(CursorRecord, FileIdentity)>, JournalError> {
    let Some(opened) = entry.open_isolated_retained(RETAINED_CURSOR_BYTES as u64)? else {
        return Ok(None);
    };
    let identity = opened.identity();
    let record = super::slots::read_active_cursor(opened.file(), identity, entry.path())?;
    entry.verify_isolated_retained(identity, RETAINED_CURSOR_BYTES as u64)?;
    Ok(Some((record, identity)))
}
