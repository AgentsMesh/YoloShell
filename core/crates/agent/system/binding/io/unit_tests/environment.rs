use super::*;
use std::os::unix::fs::PermissionsExt;
use yolo_agent_contract::{
    AgentBinding, AgentKind, AgentRecoveryAvailability, AgentState, ObservedProcess,
};

#[test]
fn sealed_values_require_the_original_host_key_and_scope() {
    let directory = tempfile::tempdir().unwrap();
    let home = directory.path().canonicalize().unwrap();
    std::fs::set_permissions(&home, std::fs::Permissions::from_mode(0o700)).unwrap();
    let ns = NamespaceLease::capture(&[("test", home.as_path())]).unwrap();
    let secret = b"SESSION_TEST=fixture\xff\0EMPTY=\0";
    let saved = cipher::seal(&ns, &home, b"scope A", secret).unwrap();
    assert!(!saved.windows(secret.len()).any(|w| w == secret));
    assert_eq!(
        cipher::open(&ns, &home, b"scope A", saved.clone())
            .unwrap()
            .as_slice(),
        secret
    );
    assert!(cipher::open(&ns, &home, b"scope B", saved.clone()).is_err());
    let mut damaged = saved.clone();
    damaged[0] ^= 1;
    assert!(cipher::open(&ns, &home, b"scope A", damaged).is_err());
    let other = home.join("other");
    ns.ensure_directory(&other).unwrap();
    cipher::seal(&ns, &other, b"scope A", secret).unwrap();
    assert!(cipher::open(&ns, &other, b"scope A", saved).is_err());
}

#[test]
fn a_new_launch_without_a_snapshot_replaces_the_same_sessions_old_association() {
    let directory = tempfile::tempdir().unwrap();
    let paths = Paths::new(directory.path().canonicalize().unwrap().join("runtime"));
    let terminal_id = Uuid::new_v4();
    let epoch = Uuid::new_v4();
    let id = Uuid::new_v4();
    paths.ensure_base().unwrap();
    paths.ensure_session(terminal_id).unwrap();
    let ns = NamespaceLease::capture(&[("test", paths.home())]).unwrap();
    let kind = AgentKind::Other("test-agent".into());
    let binding = AgentBinding {
        schema_version: 1,
        terminal_id,
        kind,
        provider_session_id: "history".into(),
        executable: "/test/agent".into(),
        cwd: "/test".into(),
        evidence_path: "/test/history".into(),
        data_home: "/test".into(),
        process_pid: Some(1),
        process_start_time: Some(1),
        state: AgentState::Active,
        recovery_availability: AgentRecoveryAvailability::Available,
        detected_at_ms: 1,
        updated_at_ms: 1,
    };
    let mut process = ObservedProcess {
        pid: 1,
        start_time: 1,
        parent_pid: 1,
        process_group: 1,
        foreground_group: 1,
        executable: binding.executable.clone(),
        argv: vec![],
        cwd: None,
        evidence_paths: None,
        environment: Some([(LAUNCH_ID.into(), id.to_string())].into()),
    };
    assert_eq!(bound_id(&ns, &paths, &binding, epoch).unwrap(), None);
    let dir = paths.session_dir(terminal_id).join(DIRECTORY);
    ns.ensure_directory(&dir).unwrap();
    ns.write_json(&dir.join(blob_name(binding.kind.as_str(), id)), &true)
        .unwrap();
    let register = |process: &ObservedProcess| {
        bind_launch(
            &ns,
            &paths.agent_binding(terminal_id),
            epoch,
            binding.kind.as_str(),
            &binding.provider_session_id,
            process,
            || Ok(()),
        )
        .unwrap()
    };
    register(&process);
    assert_eq!(bound_id(&ns, &paths, &binding, epoch).unwrap(), Some(id));
    assert_eq!(
        bound_id(&ns, &paths, &binding, Uuid::new_v4()).unwrap(),
        None
    );
    process.environment = None;
    register(&process);
    assert_eq!(bound_id(&ns, &paths, &binding, epoch).unwrap(), None);
}
