use anyhow::Result;
use std::path::{Path, PathBuf};
use yolo_trusted_plugin_lifecycle::{LifecycleContext, run_action_with, run_startup_with};
use yolo_trusted_plugin_manifest::TrustedPluginManifest;
use yolo_trusted_plugin_registry::{
    Registry, RegistryError, RegistryPaths, RegistryRecord, StartupStatus,
};

pub(crate) fn startup(paths: &RegistryPaths, json: bool) -> Result<()> {
    startup_with(paths, json, endpoint, Registry::set_startup)
}

fn eligible(record: &RegistryRecord) -> bool {
    record.enabled
        && record
            .platforms
            .iter()
            .any(|p| p.runs_on(yolo_plugin_api::Platform::current()))
}

pub(crate) fn startup_with(
    paths: &RegistryPaths,
    json: bool,
    connect: impl Fn() -> Result<Endpoint>,
    mut save_status: impl FnMut(
        &mut Registry,
        &str,
        StartupStatus,
        &RegistryPaths,
    ) -> Result<(), RegistryError>,
) -> Result<()> {
    let ids: Vec<_> = Registry::load(paths)?
        .records()
        .filter(|r| eligible(r))
        .map(|r| r.id.clone())
        .collect();
    let mut failed = false;
    let mut endpoint_value = None;
    for id in ids {
        let mut registry = match Registry::for_plugin(paths, &id) {
            Ok(registry) => registry,
            Err(error) => {
                eprintln!("{id}: {error}");
                failed = true;
                continue;
            }
        };
        if !registry.get(&id).is_some_and(eligible) {
            continue;
        }
        let result: Result<Option<()>> = (|| {
            crate::activation::ready(paths, &registry, &id)?;
            let (root, manifest) = registry.verified(&id, paths)?;
            if manifest.startup.is_none() {
                return Ok(None);
            }
            if endpoint_value.is_none() {
                endpoint_value = Some(connect()?);
            }
            run_payload(
                paths,
                &root,
                &manifest,
                endpoint_value.as_ref().unwrap(),
                None,
            )?;
            Ok(Some(()))
        })();
        let success = match result {
            Ok(None) => continue,
            Ok(Some(())) => true,
            Err(error) => {
                eprintln!("{id}: {error:#}");
                failed = true;
                false
            }
        };
        if let Err(error) = save_status(&mut registry, &id, status(success), paths) {
            let outcome = if success { "successful" } else { "failed" };
            eprintln!("{id}: could not record {outcome} startup: {error}");
            failed = true;
        }
    }
    if json {
        crate::commands::print_json(&Registry::load(paths)?.records().collect::<Vec<_>>())?;
    }
    anyhow::ensure!(!failed, "plugin startup completed with errors");
    Ok(())
}

pub(crate) fn invoke_action(
    paths: &RegistryPaths,
    id: &str,
    action: &str,
    json: bool,
) -> Result<()> {
    let mut registry = Registry::for_plugin(paths, id)?;
    crate::activation::ready(paths, &registry, id)?;
    let result = execute(&mut registry, paths, id, &endpoint()?, Some(action))?;
    if json {
        crate::commands::print_json(&result)?;
    }
    Ok(())
}

pub(crate) fn execute(
    registry: &mut Registry,
    paths: &RegistryPaths,
    id: &str,
    endpoint: &Endpoint,
    action: Option<&str>,
) -> Result<serde_json::Value> {
    let (root, manifest) = registry.verified(id, paths)?;
    run_payload(paths, &root, &manifest, endpoint, action)
}

pub(crate) fn run_payload(
    paths: &RegistryPaths,
    root: &Path,
    manifest: &TrustedPluginManifest,
    endpoint: &Endpoint,
    action: Option<&str>,
) -> Result<serde_json::Value> {
    let id = &manifest.id;
    let context = LifecycleContext {
        plugin_id: id.clone(),
        root: root.to_owned(),
        data: paths.data_dir(id),
        log: paths.log_dir(id),
        hub_socket: endpoint.socket.clone(),
        hub_id: endpoint.hub,
        action_id: action.map(str::to_owned),
    };
    private_dir(&context.data)?;
    let outcome = match action {
        Some(action) => run_action_with(&context, action, manifest)?,
        None => run_startup_with(&context, manifest)?,
    };
    Ok(serde_json::json!({"id": id, "success": true, "log": outcome.log}))
}

pub(crate) fn status(success: bool) -> StartupStatus {
    StartupStatus {
        success,
        finished_at_unix_ms: now_ms(),
    }
}

pub(crate) struct Endpoint {
    pub(crate) socket: PathBuf,
    pub(crate) hub: Option<yolo_hub_identity::HubId>,
}

pub(crate) fn endpoint() -> Result<Endpoint> {
    if let Some(socket) = std::env::var_os("YOLO_HUB_SOCKET") {
        let raw = std::env::var("YOLO_HUB_ID")
            .map_err(|_| anyhow::anyhow!("YOLO_HUB_SOCKET requires YOLO_HUB_ID"))?;
        let hub = raw
            .parse()
            .map_err(|_| anyhow::anyhow!("YOLO_HUB_ID is invalid"))?;
        return Ok(Endpoint {
            socket: PathBuf::from(socket),
            hub: Some(hub),
        });
    }
    let profile = yolo_local_profile::current()?;
    let executable = std::env::current_exe()?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let launch = yolo_hub_local_startup::Launch {
        state: profile.state,
        host_home: profile.host_home,
        host_executable: executable.clone(),
        hub_executable: executable,
    };
    let deadline = tokio::time::Instant::now() + yolo_hub_local_startup::STARTUP_TIMEOUT;
    let document = runtime.block_on(yolo_hub_local_startup::ensure_running(launch, deadline))?;
    Ok(Endpoint {
        socket: document.socket_path,
        hub: Some(document.entry_hub),
    })
}

fn private_dir(path: &Path) -> std::io::Result<()> {
    yolo_paths::directory::PrivateDirectory::ensure(path)
        .map(|_| ())
        .map_err(std::io::Error::other)
}

pub(crate) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_millis() as u64)
        .unwrap_or_default()
}
