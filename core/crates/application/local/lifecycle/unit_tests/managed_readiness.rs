use std::time::Duration;
use tokio::net::UnixListener;
use tokio::time::{Instant, sleep};
use yolo_hub_identity::HubId;
use yolo_hub_jsonrpc_protocol::{Answer, Call};
use yolo_hub_jsonrpc_transport::{Framed, Incoming};
use yolo_hub_rpc_protocol::{HUB_PROTOCOL_VERSION, Hello, Method, Reply};

const BUDGET: Duration = Duration::from_secs(3);
const DELAY_BIND: Duration = Duration::from_millis(100);

#[tokio::test]
async fn managed_start_waits_for_the_selected_hub_to_publish_its_socket() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let socket = dir.path().join("ready.sock");
    let hub = HubId::new();
    for publish_expected_identity in [true, false] {
        let _ = std::fs::remove_file(&socket);
        let deadline = Instant::now() + BUDGET;
        let wait = yolo_hub_local_startup::wait_for_managed_hub(&socket, hub, deadline);
        let server = async {
            sleep(DELAY_BIND).await;
            let listener = UnixListener::bind(&socket).unwrap();
            let (stream, _) = listener.accept().await.unwrap();
            let mut wire = Framed::new(stream);
            let Incoming::Message(call) = wire.receive::<Call>(deadline).await.unwrap() else {
                panic!()
            };
            let hello = Hello {
                version: HUB_PROTOCOL_VERSION,
                hub_id: if publish_expected_identity {
                    hub
                } else {
                    HubId::new()
                },
                methods: vec![Method::Hello],
            };
            wire.send(
                &Answer::new(&call, Reply::Hello { hello }).unwrap(),
                deadline,
            )
            .await
            .unwrap();
            // Keep the socket name alive: retrying a wrong identity would use the whole budget.
            listener
        };
        let (result, _listener) = tokio::join!(wait, server);
        assert_eq!(result.is_ok(), publish_expected_identity);
        assert!(Instant::now() < deadline);
    }
}
