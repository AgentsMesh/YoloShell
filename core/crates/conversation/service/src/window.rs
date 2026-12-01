use crate::{cache::CachedPage, evidence, history::new_generation, page, window_scan::WindowScan};
use yolo_conversation_protocol::*;
use yolo_conversation_source::{ConversationReadOutcome, EvidenceFile, conversation_error};
use yolo_conversation_transcript::TranscriptParser;
use yolo_crypto::Sha256Digest;

pub(super) struct WindowHistory {
    stamp: Sha256Digest,
    object: Sha256Digest,
    length: u64,
    generation: Sha256Digest,
    /// The suffix back to the oldest issued cursor has been checked for resets.
    oldest_cursor: u64,
    cache: Option<CachedPage>,
    pending: Option<(Sha256Digest, WindowScan)>,
}

pub(super) fn read(
    context: &mut Option<WindowHistory>,
    evidence_file: &EvidenceFile<'_>,
    descriptor: &ConversationDescriptor,
    request: &ConversationReadRequest,
    key: Sha256Digest,
    parser: &dyn TranscriptParser,
    continuation: Option<Sha256Digest>,
) -> Result<ConversationReadOutcome, ConversationError> {
    let file = evidence_file.file();
    let length = evidence_file.length();
    let (observed, sampled_length) = evidence::sample(file).map_err(conversation_error)?;
    if sampled_length < length {
        return Err(ConversationError::EvidenceChanged);
    }
    // A writer can append between the provider's EOF capture and this metadata
    // sample. Give that prefix its own stamp so it can never cache future bytes.
    let stamp = if sampled_length == length {
        observed
    } else {
        Sha256Digest::capture(&(observed, length))
            .map_err(|_| ConversationError::EvidenceUnavailable)?
    };
    if context.as_ref().is_none_or(|state| state.stamp != stamp) {
        let object = evidence::object(file).map_err(conversation_error)?;
        // The native cursor and cache belong to the old stamp. An unfinished head
        // query can prove its own captured suffix when only the same file grew.
        let pending = context
            .as_mut()
            .filter(|state| state.object == object && state.length < length)
            .and_then(|state| state.pending.take());
        *context = Some(WindowHistory {
            stamp,
            object,
            length,
            generation: new_generation(),
            oldest_cursor: length,
            cache: None,
            pending,
        });
    }
    let state = context.as_mut().expect("window established above");
    let before = match &request.cursor {
        Some(cursor)
            if cursor.history_generation != state.generation
                || cursor.before_offset < state.oldest_cursor
                || cursor.before_offset > length =>
        {
            return Err(ConversationError::HistoryChanged);
        }
        Some(cursor) => cursor.before_offset,
        None => length,
    };
    if let Some(cache) = state.cache.as_ref().filter(|cache| cache.key == key) {
        return Ok(ConversationReadOutcome::Cached(
            cache.read(request.since_revision, request.since_generation),
        ));
    }
    let pending = state.pending.take_if(|(query, _)| *query == key);
    let fresh = || WindowScan::new(before, request.limits, stamp, state.generation);
    let mut scan = pending.map_or_else(fresh, |(_, scan)| scan);
    if continuation != Some(scan.stamp) && scan.needs_recheck(stamp) {
        if crate::window_growth::internal(file, scan.end, length, parser)? {
            scan.recheck_for(stamp);
        } else {
            scan = fresh();
        }
    }
    let Some(digest) = scan.step(file, parser, request.cursor.is_some())? else {
        return Ok(state.defer(key, scan));
    };
    scan.page.selection.has_older |= !scan.page.complete;
    scan.page.selection.has_content |= request.cursor.is_some();
    let revision = Sha256Digest::capture(&(scan.generation, scan.stamp, key, digest))
        .map_err(|_| ConversationError::InvalidRequest)?;
    let page = page::project(
        descriptor.clone(),
        scan.page.selection,
        scan.generation,
        revision,
    );
    let current = scan.stamp == stamp;
    if current && let Some(next) = &page.next_cursor {
        state.oldest_cursor = state.oldest_cursor.min(next.before_offset);
    }
    let cache = CachedPage {
        stamp: scan.stamp,
        key,
        page,
    };
    let result = cache.read(request.since_revision, request.since_generation);
    if current {
        state.cache = Some(cache);
    }
    Ok(ConversationReadOutcome::Cached(result))
}

impl WindowHistory {
    fn defer(&mut self, key: Sha256Digest, scan: WindowScan) -> ConversationReadOutcome {
        let checkpoint = ConversationReadOutcome::Pending {
            stamp: scan.stamp,
            steps: scan.steps,
        };
        self.pending = Some((key, scan));
        checkpoint
    }
}
