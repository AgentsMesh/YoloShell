use crate::{evidence, history::Checkpoint};
use anyhow::Result;
use std::{fs::File, os::unix::fs::FileExt};
use yolo_conversation_protocol::{ConversationError, ConversationReadRequest};
use yolo_conversation_source::{ConversationReadOutcome, EvidenceFile, conversation_error};
use yolo_conversation_transcript::{SCAN_CHUNK_BYTES, TranscriptParser, scan};
use yolo_crypto::{Sha256Digest, Sha256Hasher};

pub(super) fn read(
    evidence_file: &EvidenceFile<'_>,
    previous: Option<&Checkpoint>,
    request: &ConversationReadRequest,
    key: Sha256Digest,
    parser: &dyn TranscriptParser,
) -> Result<ConversationReadOutcome, ConversationError> {
    guard(
        evidence_file.file(),
        evidence_file.length(),
        |file, length| {
            let stamp = evidence::snapshot_stamp(file, length)?;
            if let Some((checkpoint, cache)) = previous.and_then(|checkpoint| {
                checkpoint
                    .cache
                    .as_ref()
                    .filter(|cache| Some(cache.stamp) == stamp && cache.key == key)
                    .map(|cache| (checkpoint, cache))
            }) {
                return Ok((
                    ConversationReadOutcome::Cached(
                        cache.read(request.since_revision, request.since_generation),
                    ),
                    Some(checkpoint.digest.clone()),
                ));
            }
            let before = request
                .cursor
                .as_ref()
                .map_or(length, |cursor| cursor.before_offset);
            let object = evidence::object(file)?;
            let snapshot = scan(
                evidence::reader(file)?,
                length,
                previous.map_or(0, |entry| entry.length),
                before,
                request.limits,
                parser,
            )?;
            let digest = snapshot.digest.clone();
            Ok((
                ConversationReadOutcome::Scanned {
                    object,
                    stamp,
                    snapshot,
                },
                Some(digest),
            ))
        },
    )
    .map_err(conversation_error)
}

pub(super) fn guard<T>(
    file: &File,
    length: u64,
    read: impl FnOnce(&File, u64) -> Result<(T, Option<String>)>,
) -> Result<T> {
    let before = evidence::stamp(file)?;
    let (result, digest) = read(file, length)?;
    if let Some(digest) = digest
        && evidence::stamp(file)? != before
        && hash(file, length)? != digest
    {
        return Err(ConversationError::EvidenceChanged.into());
    }
    Ok(result)
}

pub(super) fn hash(file: &File, length: u64) -> Result<String> {
    let mut digest = Sha256Hasher::new();
    let mut chunk = [0; SCAN_CHUNK_BYTES];
    let mut offset = 0;
    while offset < length {
        let wanted = (length - offset).min(SCAN_CHUNK_BYTES as u64) as usize;
        let count = file.read_at(&mut chunk[..wanted], offset)?;
        if count == 0 {
            return Err(ConversationError::EvidenceChanged.into());
        }
        digest.update(&chunk[..count]);
        offset += count as u64;
    }
    Ok(digest.finish_hex())
}
