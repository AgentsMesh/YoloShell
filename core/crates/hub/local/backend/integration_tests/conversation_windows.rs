use super::{cleanup_rpc::*, conversation_support::*, native_support::*};
use std::{cell::Cell, fs::OpenOptions};
use yolo_conversation_protocol::{ConversationPart, ConversationReadResult};
use yolo_hub_rpc_protocol::{Command, Reply};

const LARGE_TRANSCRIPT_BYTES: u64 = 65 * 1024 * 1024;

#[tokio::test]
async fn a_public_read_crosses_large_internal_records_and_refences_the_execution() {
    let fixture = ProtocolFixture::new().with_agents();
    let evidence = Evidence::new();
    evidence.message("latest recorded answer");
    let view = &evidence.view;
    let agent = view.agent.as_ref().unwrap();
    OpenOptions::new()
        .write(true)
        .open(&agent.evidence_path)
        .unwrap()
        .set_len(LARGE_TRANSCRIPT_BYTES)
        .unwrap();
    let snapshot = observe(&fixture, view, Some(&observation(view, SOURCE_REVISION))).await;
    let descriptor = fixture
        .backend
        .conversations
        .resolve(agent, binding(&snapshot))
        .unwrap();
    let request = request(&descriptor);
    let command = Command::ReadConversation {
        request: request.clone(),
    };
    let _sweep = fixture.backend.begin_observation().await;
    let fences = Cell::new(0);
    let peer = async {
        loop {
            fence(&fixture, view).await;
            fences.set(fences.get() + 1);
        }
    };
    let reply = bounded(async {
        tokio::select! {
            reply = fixture.backend.execute(&command) => reply.unwrap(),
            () = peer => unreachable!(),
        }
    })
    .await;
    let Reply::ConversationRead {
        reading: ConversationReadResult::Page { page },
    } = reply
    else {
        panic!("expected the newest recorded turn")
    };
    page.validate_for(&request).unwrap();
    assert!(matches!(&page.entries[0].parts[0],
        ConversationPart::Text { text } if text == "latest recorded answer"));
    assert!(fences.get() > 2);
    fixture.assert_no_pending_connection();
}
