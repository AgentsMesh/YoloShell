use crate::constants::*;
use yolo_hub_terminal_protocol::MAX_INPUT_BYTES;
use yolo_tui_input::{InputError, encode_paste};

#[test]
fn paste_respects_remote_bracket_mode_and_empty_paste_has_no_side_effect() {
    assert_eq!(encode_paste(PASTE_TEXT, true).unwrap(), BRACKETED);
    assert_eq!(
        encode_paste(PASTE_TEXT, false).unwrap(),
        PASTE_TEXT.as_bytes()
    );
    assert!(encode_paste("", false).unwrap().is_empty());
    assert!(encode_paste("", true).unwrap().is_empty());
}

#[test]
fn a_complete_bracketed_paste_followed_by_keys_has_already_closed() {
    use yolo_tui_input::{bracket_transition, PASTE_END, PASTE_START};
    let mut frame = encode_paste(PASTE_TEXT, true).unwrap();
    frame.extend_from_slice(b"\r");
    assert_eq!(bracket_transition(&frame), Some(false));
    frame.extend_from_slice(PASTE_START.as_bytes());
    assert_eq!(bracket_transition(&frame), Some(true));
    assert_eq!(bracket_transition(PASTE_END.as_bytes()), Some(false));
    assert_eq!(bracket_transition(PASTE_TEXT.as_bytes()), None);
}

#[test]
fn embedded_controls_are_rejected_even_in_a_large_gesture() {
    for text in [PASTE_CONTROL, PASTE_NUL] {
        assert_eq!(encode_paste(text, true), Err(InputError::UnsafePaste));
        assert_eq!(encode_paste(text, false), Err(InputError::UnsafePaste));
    }
    let text = "a".repeat(MAX_INPUT_BYTES + 1);
    assert_eq!(encode_paste(&text, false).unwrap(), text.as_bytes());
    assert_eq!(
        encode_paste(&text, true).unwrap(),
        format!("\x1b[200~{text}\x1b[201~").as_bytes()
    );
    assert_eq!(
        encode_paste(&format!("{text}\0"), true),
        Err(InputError::UnsafePaste)
    );
    for error in [
        InputError::UnsafePaste,
        InputError::PayloadTooLarge,
        InputError::UnsupportedKey,
    ] {
        assert!(!error.to_string().is_empty());
    }
}
