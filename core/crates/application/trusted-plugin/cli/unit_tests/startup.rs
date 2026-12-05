use crate::execution::{Endpoint, startup_with};
use std::{fs, path::Path};
use yolo_plugin_api::Platform;
use yolo_trusted_plugin_manifest::Command;
use yolo_trusted_plugin_registry::{Registry, RegistryError, RegistryPaths, StartupStatus};

fn register(paths: &RegistryPaths, root: &Path, id: &str, platform: Platform, command: &str) {
    let dir = root.join(id);
    fs::create_dir(&dir).unwrap();
    let mut manifest = super::manifest(id, "1.0.0");
    manifest.platforms = vec![platform];
    manifest.startup = Some(Command {
        command: vec![command.into()],
    });
    fs::write(
        dir.join("yolo-plugin.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    Registry::for_plugin(paths, id)
        .unwrap()
        .link(&dir, paths)
        .unwrap();
}

fn with_busy_plugin(applicable: bool) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let paths = RegistryPaths::new(root.join("config"), root.join("data"), root.join("state"));
    let current = Platform::current();
    let other = if current == Platform::Macos {
        Platform::Linux
    } else {
        Platform::Macos
    };
    register(
        &paths,
        root,
        "audit.busy",
        if applicable { current } else { other },
        "true",
    );
    register(&paths, root, "audit.ready", current, "true");
    let _lock = Registry::for_plugin(&paths, "audit.busy").unwrap();
    let result = startup_with(
        &paths,
        false,
        || {
            Ok(Endpoint {
                socket: root.join("isolated.sock"),
                hub: None,
            })
        },
        Registry::set_startup,
    );
    assert_eq!(result.is_err(), applicable);
    let registry = Registry::load(&paths).unwrap();
    assert!(registry.get("audit.busy").unwrap().last_startup.is_none());
    assert!(
        registry
            .get("audit.ready")
            .unwrap()
            .last_startup
            .unwrap()
            .success
    );
}

#[test]
fn a_busy_plugin_is_reported_and_other_startups_run() {
    with_busy_plugin(true);
}

#[test]
fn an_ineligible_plugin_does_not_need_its_lifecycle_lock() {
    with_busy_plugin(false);
}

fn startup_with_recorded_writes(command: &str, busy: bool) -> (Vec<bool>, Option<StartupStatus>) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let paths = RegistryPaths::new(root.join("config"), root.join("data"), root.join("state"));
    let id = "audit.status";
    register(&paths, root, id, Platform::current(), command);
    let mut writes = Vec::new();
    let result = startup_with(
        &paths,
        false,
        || {
            Ok(Endpoint {
                socket: root.join("isolated.sock"),
                hub: None,
            })
        },
        |registry, id, status, paths| {
            writes.push(status.success);
            if busy && writes.len() == 1 {
                return Err(RegistryError::Busy);
            }
            registry.set_startup(id, status, paths)
        },
    );
    assert!(result.is_err());
    let registry = Registry::load(&paths).unwrap();
    (writes, registry.get(id).unwrap().last_startup)
}

#[test]
fn a_failed_hook_records_its_status_once() {
    let (writes, saved) = startup_with_recorded_writes("false", false);
    assert_eq!(writes, [false]);
    assert!(!saved.unwrap().success);
}

#[test]
fn a_successful_hook_is_not_recorded_as_failed_when_saving_is_busy() {
    let (writes, saved) = startup_with_recorded_writes("true", true);
    assert_eq!(writes, [true]);
    assert!(saved.is_none());
}
