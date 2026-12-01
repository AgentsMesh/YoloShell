use super::*;

#[test]
fn backwards_framing_preserves_offsets_across_torn_utf8_and_oversized_ranges() {
    let concealed = b"{\"text\":\"retired\"}\n{\"clear\":true,\"branch\":true}\n";
    let mut bytes = concealed.to_vec();
    bytes.extend(std::iter::repeat_n(b'x', MAX_RECORD_BYTES + 1));
    bytes.extend_from_slice(b"\ninvalid\n");
    let visible = bytes.len() as u64;
    bytes.extend_from_slice("{\"text\":\"繁體\"}\n{\"text\":".as_bytes());
    let mut page = ReversePage::new(bytes.len() as u64, ConversationLimits::default());
    for chunk in bytes.rchunks(23) {
        page.prepend(chunk, &TestParser);
        if page.complete {
            break;
        }
    }
    assert_eq!(page.selection.floor, concealed.len() as u64);
    assert_eq!(page.selection.entries.len(), 1);
    assert_eq!(page.selection.entries[0].0, visible);
    assert!(!page.selection.has_older);
    for reason in [
        ConversationPartialReason::IncompleteRecord,
        ConversationPartialReason::MalformedRecord,
        ConversationPartialReason::OversizedRecord,
        ConversationPartialReason::UnresolvedBranch,
    ] {
        assert!(page.selection.partial.contains(&reason));
    }
}
