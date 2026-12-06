use crate::{MAX_RECORD_BYTES, PageSelection, TranscriptParser};
use yolo_conversation_protocol::{ConversationLimits, ConversationPartialReason};

/// Reads consecutive windows ending at a record boundary or at the captured EOF.
/// A line split across windows retains at most one record of reversed bytes.
pub struct ReversePage {
    pub selection: PageSelection,
    pub position: u64,
    pub complete: bool,
    end: u64,
    terminated: bool,
    oversized: bool,
    line: Vec<u8>,
}

impl ReversePage {
    pub fn new(before: u64, limits: ConversationLimits) -> Self {
        Self {
            selection: PageSelection::new(before, limits),
            position: before,
            complete: before == 0,
            end: before,
            terminated: false,
            oversized: false,
            line: Vec::new(),
        }
    }

    pub fn prepend(&mut self, bytes: &[u8], parser: &dyn TranscriptParser) {
        for &byte in bytes.iter().rev() {
            self.position -= 1;
            if byte == b'\n' {
                let boundary = self.position + 1;
                self.finish_line(boundary, parser);
                if self.complete {
                    return;
                }
                self.end = boundary;
                self.terminated = true;
            } else if self.line.len() < MAX_RECORD_BYTES {
                self.line.push(byte);
            } else {
                self.oversized = true;
            }
        }
        if self.position == 0 {
            self.finish_line(0, parser);
            self.complete = true;
        }
    }

    fn finish_line(&mut self, start: u64, parser: &dyn TranscriptParser) {
        if !self.terminated {
            if !self.line.is_empty() {
                self.selection
                    .issue(ConversationPartialReason::IncompleteRecord);
            }
        } else if self.oversized {
            self.selection
                .issue(ConversationPartialReason::OversizedRecord);
        } else if !self.line.iter().all(u8::is_ascii_whitespace) {
            self.line.reverse();
            match serde_json::from_slice(&self.line) {
                Ok(record) => {
                    self.complete =
                        self.selection
                            .accept_older(start, self.end, parser.parse(&record));
                }
                Err(_) => self
                    .selection
                    .issue(ConversationPartialReason::MalformedRecord),
            }
        }
        self.line.clear();
        self.oversized = false;
    }
}
