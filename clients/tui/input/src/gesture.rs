use std::collections::VecDeque;
use yolo_hub_terminal_protocol::MAX_INPUT_BYTES;

/// A paste and the keystrokes ordered behind it. The current frame remains in
/// the buffer until its caller admits it for the current terminal writer.
pub struct Gesture {
    active: std::vec::IntoIter<u8>,
    following: VecDeque<Vec<u8>>,
    bytes: usize,
}

impl Gesture {
    pub fn frame_len(data: &[u8]) -> usize {
        let limit = data.len().min(MAX_INPUT_BYTES);
        if limit < data.len() && data.ends_with(crate::PASTE_END.as_bytes()) {
            limit.min(data.len() - crate::PASTE_END.len())
        } else {
            limit
        }
    }

    pub fn after_first(data: Vec<u8>) -> Self {
        let mut active = data.into_iter();
        let len = Self::frame_len(active.as_slice());
        active.nth(len - 1);
        Self {
            active,
            following: VecDeque::new(),
            bytes: 0,
        }
    }

    pub fn append(&mut self, data: Vec<u8>, budget: usize) -> Result<(), Vec<u8>> {
        if self.bytes.saturating_add(data.len()) > budget {
            return Err(data);
        }
        self.bytes += data.len();
        if let Some(last) = self.following.back_mut()
            && last.len() + data.len() <= MAX_INPUT_BYTES
        {
            last.extend(data);
        } else {
            self.following.push_back(data);
        }
        Ok(())
    }

    pub fn next_frame(&mut self) -> Option<&[u8]> {
        if self.active.len() == 0 {
            let next = self.following.pop_front()?;
            self.bytes -= next.len();
            self.active = next.into_iter();
        }
        Some(&self.active.as_slice()[..Self::frame_len(self.active.as_slice())])
    }

    pub fn admitted(&mut self, len: usize) {
        self.active.nth(len - 1);
    }
}
