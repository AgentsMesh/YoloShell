use crate::{activation, execution::Endpoint, install_lifecycle};
use std::{
    fs,
    path::{Path, PathBuf},
};
use yolo_trusted_plugin_registry::{Registry, RegistryPaths, RegistryRecord, source_digest};

fn plugin(root: &Path, version: &str, extra: &str) -> PathBuf {
    let path = root.join(version);
    fs::create_dir(&path).unwrap();
    let mut manifest = super::manifest("audit.demo", version);
    manifest.platforms = vec![
        yolo_plugin_api::Platform::Linux,
        yolo_plugin_api::Platform::Macos,
    ];
    let command = |verb: &str| vec!["sh".into(), "hook".into(), verb.to_owned()];
    manifest.startup = Some(yolo_trusted_plugin_manifest::Command {
        command: command("start"),
    });
    manifest.actions.push(yolo_trusted_plugin_manifest::Action {
        id: "stop".into(),
        title: "Stop".into(),
        command: command("stop"),
    });
    fs::write(
        path.join("yolo-plugin.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(
        path.join("hook"),
        format!(
            "set -eu\nprintf '%s\\n' \"$1 {version}\" >> '{}'\n{extra}\n",
            root.join("observed").display()
        ),
    )
    .unwrap();
    path
}

fn run_candidate(extra: &str) -> (tempfile::TempDir, RegistryPaths, anyhow::Result<()>) {
    activate_versions("", extra, true)
}

fn activate_versions(
    old_extra: &str,
    extra: &str,
    can_stop: bool,
) -> (tempfile::TempDir, RegistryPaths, anyhow::Result<()>) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let paths = RegistryPaths::new(root.join("config"), root.join("data"), root.join("state"));
    let old = plugin(root, "1.0.0", old_extra);
    if !can_stop {
        let mut manifest = yolo_trusted_plugin_manifest::load(&old).unwrap();
        manifest.actions.clear();
        fs::write(
            old.join("yolo-plugin.json"),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
    }
    let new = plugin(root, "2.0.0", extra);
    let mut registry = Registry::load_locked(&paths).unwrap();
    let previous = registry.link(&old, &paths).unwrap();
    let candidate = RegistryRecord::prepare(&new, &source_digest(&new).unwrap()).unwrap();
    let outcome = install_lifecycle::activate(&paths, &mut registry, &previous, candidate, || {
        Ok(Endpoint {
            socket: root.join("isolated.sock"),
            hub: None,
        })
    });
    (tmp, paths, outcome)
}

#[test]
fn failed_candidate_with_compatible_data_restores_previous_hook_and_selection() {
    let (root, paths, outcome) = run_candidate("if [ \"$1\" = start ]; then exit 1; fi");
    assert!(format!("{:#}", outcome.unwrap_err()).contains("restored version 1.0.0"));
    let registry = Registry::load_locked(&paths).unwrap();
    let old = registry.get("audit.demo").unwrap();
    assert_eq!(
        old.source,
        root.path().join("1.0.0").canonicalize().unwrap()
    );
    assert!(old.last_startup.unwrap().success);
    assert!(
        activation::pending(&paths, &registry, "audit.demo")
            .unwrap()
            .is_none()
    );
    assert_eq!(
        fs::read_to_string(root.path().join("observed")).unwrap(),
        "stop 1.0.0\nstart 2.0.0\nstop 2.0.0\nstart 1.0.0\n"
    );
}

#[test]
fn changed_shared_data_retains_previous_selection_and_records_failed_phase() {
    let (root, paths, outcome) = run_candidate(
        "if [ \"$1\" = start ]; then echo new > \"$YOLO_PLUGIN_DATA/schema\"; exit 1; fi",
    );
    let message = format!("{:#}", outcome.unwrap_err());
    assert!(
        message.contains("starting candidate")
            && message.contains(crate::constants::RECOVER_DATA_FLAG)
    );
    let registry = Registry::load_locked(&paths).unwrap();
    let old = registry.get("audit.demo").unwrap();
    assert_eq!(
        old.source,
        root.path().join("1.0.0").canonicalize().unwrap()
    );
    assert!(!old.last_startup.unwrap().success);
    assert!(activation::ready(&paths, &registry, "audit.demo").is_err());
    assert_eq!(
        fs::read_to_string(root.path().join("observed")).unwrap(),
        "stop 1.0.0\nstart 2.0.0\nstop 2.0.0\n"
    );
}

#[test]
fn selection_changes_after_successful_start() {
    let (root, paths, outcome) = run_candidate("");
    outcome.unwrap();
    let registry = Registry::load(&paths).unwrap();
    let new = registry.get("audit.demo").unwrap();
    assert_eq!(
        new.source,
        root.path().join("2.0.0").canonicalize().unwrap()
    );
    assert!(new.last_startup.unwrap().success);
    assert!(
        activation::pending(&paths, &registry, "audit.demo")
            .unwrap()
            .is_none()
    );
}

#[test]
fn an_unmanaged_daemon_leaves_the_new_version_installed_for_manual_startup() {
    let (root, paths, result) = activate_versions("", "exit 1", false);
    result.unwrap();
    assert!(!root.path().join("observed").exists());
    let registry = Registry::load(&paths).unwrap();
    let installed = registry.get("audit.demo").unwrap();
    assert_eq!(
        installed.source,
        root.path().join("2.0.0").canonicalize().unwrap()
    );
    assert!(installed.last_startup.is_none());
    assert!(
        activation::pending(&paths, &registry, &installed.id)
            .unwrap()
            .is_none()
    );
}

#[test]
fn rollback_revalidates_each_payload_before_running_its_hook() {
    let id = "audit.demo";
    let rewrite = r#"printf '%s\n' 'touch "$YOLO_PLUGIN_DATA/rebuilt-hook-ran"' > replacement
mv replacement hook"#;
    let rewrite_and_fail = format!("{rewrite}\nexit 1");
    for (old, new, stage, events) in [
        (
            "",
            rewrite_and_fail.as_str(),
            "verify candidate",
            "stop 1.0.0\nstart 2.0.0\n",
        ),
        (
            rewrite,
            "if [ \"$1\" = start ]; then exit 1; fi",
            "previous plugin",
            "stop 1.0.0\nstart 2.0.0\nstop 2.0.0\n",
        ),
    ] {
        let (root, paths, outcome) = activate_versions(old, new, true);
        let rewritten_hook_ran = paths.data_dir(id).join("rebuilt-hook-ran");
        assert!(!rewritten_hook_ran.exists());
        let observed = fs::read_to_string(root.path().join("observed")).unwrap();
        assert_eq!(observed, events);
        let message = format!("{:#}", outcome.unwrap_err());
        assert!(message.contains(stage) && message.contains(crate::constants::RECOVER_DATA_FLAG));
        let registry = Registry::load(&paths).unwrap();
        assert!(!registry.get(id).unwrap().last_startup.unwrap().success);
        let pending = activation::pending(&paths, &registry, id).unwrap().unwrap();
        assert_eq!(pending.previous, "1.0.0");
    }
}
