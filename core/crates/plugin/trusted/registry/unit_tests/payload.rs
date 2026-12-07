use super::write_versioned_manifest;
use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::PermissionsExt, path::Path};
use yolo_trusted_plugin_registry::{Registry, RegistryPaths, publish_payload, source_digest};

fn paths(root: &Path) -> RegistryPaths {
    RegistryPaths::new(root.join("config"), root.join("data"), root.join("state"))
}

#[test]
fn linked_actions_use_the_approved_snapshot_and_ignore_only_git_metadata() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("repo");
    fs::create_dir_all(source.join(".git/refs/tags")).unwrap();
    write_versioned_manifest(&source, "1.0.0");
    fs::write(source.join("helper"), b"approved").unwrap();
    let paths = paths(root.path());
    let mut registry = Registry::load_locked(&paths).unwrap();
    let linked = registry.link(&source, &paths).unwrap();
    fs::write(source.join(".git/refs/tags/v1"), b"git metadata").unwrap();
    let (payload, _) = registry.verified(&linked.id, &paths).unwrap();
    assert_ne!(payload, source);
    assert!(!payload.join(".git").exists());
    assert_eq!(fs::read(payload.join("helper")).unwrap(), b"approved");
    fs::write(source.join("helper"), b"changed untracked code").unwrap();
    assert!(registry.verified(&linked.id, &paths).is_err());
    assert_eq!(fs::read(payload.join("helper")).unwrap(), b"approved");
    fs::write(source.join("helper"), b"approved").unwrap();
    fs::create_dir(payload.join(".git")).unwrap();
    assert!(registry.verified(&linked.id, &paths).is_err());
}

#[test]
fn old_approval_migrates_only_from_the_exact_approved_tree() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("repo");
    fs::create_dir_all(source.join(".git")).unwrap();
    fs::write(source.join(".git/HEAD"), b"old").unwrap();
    write_versioned_manifest(&source, "1.0.0");
    let paths = paths(root.path());
    let mut registry = Registry::load(&paths).unwrap();
    let row = registry.link(&source, &paths).unwrap();
    let mut hash = Sha256::new();
    for name in [".git/HEAD", "yolo-plugin.json"] {
        let bytes = fs::read(source.join(name)).unwrap();
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    let mut doc: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.registry_file()).unwrap()).unwrap();
    doc["plugins"][0]["digest"] = format!("{:x}", hash.finalize()).into();
    fs::write(paths.registry_file(), doc.to_string()).unwrap();
    let mut migrated = Registry::load_locked(&paths).unwrap();
    fs::write(source.join(".git/HEAD"), b"changed").unwrap();
    assert!(migrated.verified(&row.id, &paths).is_err());
    fs::write(source.join(".git/HEAD"), b"old").unwrap();
    assert!(migrated.verified(&row.id, &paths).is_ok());
    fs::write(source.join(".git/HEAD"), b"new tag").unwrap();
    assert!(migrated.verified(&row.id, &paths).is_ok());
    assert_eq!(
        Registry::load(&paths).unwrap().get(&row.id).unwrap().digest,
        row.digest
    );
}

#[test]
fn a_failed_stage_leaves_no_target_and_executable_changes_invalidate_its_approval() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("run"), b"command").unwrap();
    let digest = source_digest(&source).unwrap();
    fs::set_permissions(source.join("run"), fs::Permissions::from_mode(0o700)).unwrap();
    let target = root.path().join("store/plugin");
    assert!(publish_payload(&source, &target, &digest).is_err());
    assert!(!target.exists());
    publish_payload(&source, &target, &source_digest(&source).unwrap()).unwrap();
}

#[test]
fn scoped_registry_writers_merge_independent_plugin_selections() {
    let root = tempfile::tempdir().unwrap();
    let paths = paths(root.path());
    let mut first = Registry::for_plugin(&paths, "acme.test").unwrap();
    let mut second = Registry::for_plugin(&paths, "acme.other").unwrap();
    let base = root.path().join("first");
    let other = root.path().join("second");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&other).unwrap();
    write_versioned_manifest(&base, "1.0.0");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(base.join("yolo-plugin.json")).unwrap()).unwrap();
    manifest["id"] = "acme.other".into();
    fs::write(other.join("yolo-plugin.json"), manifest.to_string()).unwrap();
    first.link(&base, &paths).unwrap();
    second.link(&other, &paths).unwrap();
    assert_eq!(Registry::load(&paths).unwrap().records().count(), 2);
    assert!(first.set_enabled("acme.other", false, &paths).is_err());
}
