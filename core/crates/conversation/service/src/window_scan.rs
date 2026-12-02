use crate::{evidence, window_read::WindowProof};
use std::fs::File;
use yolo_conversation_protocol::{ConversationError, ConversationLimits};
use yolo_conversation_source::conversation_error;
use yolo_conversation_transcript::{ReversePage, TranscriptParser};
use yolo_crypto::Sha256Digest;

/// The projection and its later verification both start at the same captured EOF.
/// Each pass retains one digest, independently of the number of ignored windows.
pub(super) struct WindowScan {
    pub page: ReversePage,
    pub stamp: Sha256Digest,
    pub generation: Sha256Digest,
    pub end: u64,
    pub steps: u64,
    digest: Option<Sha256Digest>,
    lower: u64,
    replay: Option<(u64, Option<Sha256Digest>)>,
    verified_from: Sha256Digest,
}

impl WindowScan {
    pub fn new(
        before: u64,
        limits: ConversationLimits,
        stamp: Sha256Digest,
        generation: Sha256Digest,
    ) -> Self {
        Self {
            page: ReversePage::new(before, limits),
            stamp,
            generation,
            end: before,
            steps: 0,
            digest: None,
            lower: before,
            replay: None,
            verified_from: stamp,
        }
    }

    pub fn recheck_for(&mut self, stamp: Sha256Digest) {
        // A newer request cannot inherit verification done before it captured a
        // different file stamp. Its replay still skips JSON parsing.
        if self.replay.is_some() && self.verified_from != stamp {
            self.replay = Some((self.end, None));
        }
        self.verified_from = stamp;
    }

    pub fn needs_recheck(&self, stamp: Sha256Digest) -> bool {
        self.verified_from != stamp
    }

    pub fn step(
        &mut self,
        file: &File,
        parser: &dyn TranscriptParser,
        older: bool,
    ) -> Result<Option<Sha256Digest>, ConversationError> {
        self.steps += 1;
        if let Some((end, digest)) = &mut self.replay {
            let proof = WindowProof::replay(file, self.lower, *end)?;
            *end = proof.start;
            *digest = Some(extend(*digest, &proof)?);
            if *end > self.lower {
                return Ok(None);
            }
            if *digest != self.digest {
                return Err(ConversationError::EvidenceChanged);
            }
            return Ok(self.digest);
        }
        let proof = WindowProof::read(file, &mut self.page, parser)?;
        self.lower = proof.start;
        self.digest = Some(extend(self.digest, &proof)?);
        let changed = evidence::stamp(file).map_err(conversation_error)? != self.stamp;
        if older && changed {
            return Err(ConversationError::HistoryChanged);
        }
        if !self.page.complete && self.page.selection.entries.is_empty() {
            return Ok(None);
        }
        if changed {
            self.replay = Some((self.end, None));
            return Ok(None);
        }
        Ok(self.digest)
    }
}

fn extend(
    previous: Option<Sha256Digest>,
    proof: &WindowProof,
) -> Result<Sha256Digest, ConversationError> {
    Sha256Digest::capture(&(previous, proof.start, &proof.digest))
        .map_err(|_| ConversationError::EvidenceUnavailable)
}
