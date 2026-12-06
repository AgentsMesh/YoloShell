use super::{GrantMachine, HubId, LOCAL_KEY, grant_change, snapshot};
use yolo_hub_delegation::PeerIdentity;
use yolo_hub_routing::{Right, Rights};

#[test]
fn additive_grants_preserve_shared_defaults_and_verify_the_provider() {
    let mut snapshot = snapshot();
    let provider = snapshot.state.identity.hub();
    let mut args = GrantMachine {
        provider: Some(provider),
        consumer: HubId::new(),
        public_key: "33".repeat(32),
        json: false,
    };
    assert!(grant_change(&snapshot, &args).unwrap().is_none());
    snapshot.state.configuration.ssh_peers.require_registration = true;
    let registered = grant_change(&snapshot, &args).unwrap().unwrap();
    assert_eq!(
        registered.configuration.peers[0].exports[0].rights,
        Rights::machine_control()
    );
    let shared = &mut snapshot.state.configuration.ssh_peers;
    shared.require_registration = false;
    shared.rights = [Right::Observe, Right::FileRead].into_iter().collect();
    let added = grant_change(&snapshot, &args).unwrap().unwrap();
    let rights = &added.configuration.peers[0].exports[0].rights;
    assert!(rights.allows(&Rights::machine_control()));
    assert!(rights.allows(&[Right::FileRead].into_iter().collect()));
    args.provider = Some(HubId::new());
    assert!(grant_change(&snapshot, &args).is_err());
    args.provider = Some(provider);
    snapshot.state.configuration = registered.configuration;
    snapshot.state.configuration.peers[0].identity =
        PeerIdentity::new(args.consumer, LOCAL_KEY).unwrap();
    assert!(grant_change(&snapshot, &args).is_err());
}
