use crate::{InputError, constants::*};

/// Acknowledging a frame commits all its delimiters in order. A frame can
/// contain a complete queued paste followed by an ordinary key.
pub fn bracket_transition(frame: &[u8]) -> Option<bool> {
    frame.windows(PASTE_START.len()).rev().find_map(|window| {
        if window == PASTE_END.as_bytes() {
            Some(false)
        } else if window == PASTE_START.as_bytes() {
            Some(true)
        } else {
            None
        }
    })
}

pub fn encode_paste(text: &str, bracketed: bool) -> Result<Vec<u8>, InputError> {
    // An embedded bracket-end sequence could turn pasted text into terminal commands.
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err(InputError::UnsafePaste);
    }
    let overhead = if bracketed {
        PASTE_START.len() + PASTE_END.len()
    } else {
        0
    };
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let mut output = Vec::with_capacity(text.len() + overhead);
    if bracketed {
        output.extend_from_slice(PASTE_START.as_bytes());
    }
    output.extend_from_slice(text.as_bytes());
    if bracketed {
        output.extend_from_slice(PASTE_END.as_bytes());
    }
    Ok(output)
}
