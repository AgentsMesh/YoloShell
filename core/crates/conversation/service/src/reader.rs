use crate::cache::CachedPage;
use crate::{descriptor::resolve_conversation, prefix, registry::Registry};
use std::sync::Mutex;
use yolo_agent_contract::AgentBinding;
use yolo_conversation_protocol::*;
use yolo_conversation_source::{ConversationReadOutcome, ConversationSources};
use yolo_conversation_transcript::FULL_PREFIX_BUDGET;
use yolo_crypto::Sha256Digest;

const REVISION_DOMAIN: &str = "yolo.conversation.page.v1";

pub struct ConversationReader {
    histories: Mutex<Registry>,
    sources: ConversationSources,
}

impl ConversationReader {
    pub fn new(sources: ConversationSources) -> Self {
        Self {
            histories: Mutex::default(),
            sources,
        }
    }

    pub fn resolve(
        &self,
        binding: &AgentBinding,
        target: ConversationBinding,
    ) -> Result<ConversationDescriptor, ConversationError> {
        let descriptor = resolve_conversation(binding, target, &self.sources)?;
        self.sources
            .source_for_token(&descriptor.provider)
            .ok_or(ConversationError::UnsupportedProvider)?
            .verify(binding)?;
        Ok(descriptor)
    }

    pub fn read(
        &self,
        binding: &AgentBinding,
        request: &ConversationReadRequest,
    ) -> Result<ConversationReadResult, ConversationError> {
        let mut continuation = None;
        loop {
            if let Some(result) = self.read_step(binding, request, &mut continuation)? {
                return Ok(result);
            }
            std::thread::yield_now();
        }
    }

    /// One bounded work unit. A caller can yield, cancel or recheck execution authority between units.
    pub fn read_step(
        &self,
        binding: &AgentBinding,
        request: &ConversationReadRequest,
        continuation: &mut Option<(Sha256Digest, u64)>,
    ) -> Result<Option<ConversationReadResult>, ConversationError> {
        request.validate()?;
        let descriptor = resolve_conversation(binding, request.binding, &self.sources)?;
        if descriptor.address != request.address {
            return Err(ConversationError::BindingChanged);
        }
        let source = self
            .sources
            .source_for_token(&descriptor.provider)
            .ok_or(ConversationError::UnsupportedProvider)?;
        let parser = source.parser();
        let context = self
            .histories
            .lock()
            .map_err(|_| ConversationError::EvidenceUnavailable)?
            .lease(&request.address)?;
        let mut history = context
            .lock()
            .map_err(|_| ConversationError::EvidenceUnavailable)?;
        let cache_key = Sha256Digest::capture(&(&descriptor, &request.cursor, request.limits))
            .map_err(|_| ConversationError::InvalidRequest)?;
        let read = source.with_evidence(binding, &mut |file| {
            if file.length() > FULL_PREFIX_BUDGET {
                history.forget(&request.address);
                return crate::window::read(
                    &mut history.window,
                    file,
                    &descriptor,
                    request,
                    cache_key,
                    parser,
                    continuation.as_ref().map(|(stamp, _)| *stamp),
                );
            }
            history.window = None;
            prefix::read(
                file,
                history.get(&request.address),
                request,
                cache_key,
                parser,
            )
        });
        let read = read.inspect_err(|error| {
            if !matches!(
                error,
                ConversationError::HistoryChanged | ConversationError::ReaderBusy
            ) {
                history.window = None;
            }
        })?;
        let (object, stamp, snapshot) = match read {
            ConversationReadOutcome::Pending { stamp, steps } => {
                if continuation
                    .replace((stamp, steps))
                    .is_some_and(|(old, previous)| old != stamp || steps <= previous)
                {
                    return Err(ConversationError::ReaderBusy);
                }
                return Ok(None);
            }
            ConversationReadOutcome::Cached(result) => return Ok(Some(result)),
            ConversationReadOutcome::Scanned {
                object,
                stamp,
                snapshot,
            } => (object, stamp, snapshot),
        };
        let generation = history.record(&request.address, object, &snapshot);
        if request.cursor.as_ref().is_some_and(|cursor| {
            cursor.history_generation != generation
                || cursor.before_offset > snapshot.length
                || cursor.before_offset < snapshot.selection.floor
        }) {
            return Err(ConversationError::HistoryChanged);
        }
        let revision = Sha256Digest::capture(&(
            REVISION_DOMAIN,
            &descriptor,
            generation,
            &snapshot.digest,
            &request.cursor,
            request.limits,
        ))
        .map_err(|_| ConversationError::InvalidRequest)?;
        if request.since_revision == Some(revision) && request.since_generation == Some(generation)
        {
            return Ok(Some(ConversationReadResult::Unchanged {
                history_generation: generation,
                revision,
            }));
        }
        let page = crate::page::project(descriptor, snapshot.selection, generation, revision);
        if let Some(stamp) = stamp {
            history.cache_page(
                &request.address,
                CachedPage {
                    stamp,
                    key: cache_key,
                    page: page.clone(),
                },
            );
        }
        Ok(Some(ConversationReadResult::Page { page }))
    }
}
