use crate::constants::*;
use crate::process::StopReport;
use anyhow::{Context, Result, ensure};
use std::path::Path;
use tokio::time::Instant;
use yolo_hub_local_startup::Launch;
use yolo_hub_state::{HubState, validate_runtime_contract};
use yolo_local_profile::LocalProfile;

pub async fn stop(profile: &LocalProfile) -> Result<StopReport> {
    require_detached_services(profile).await?;
    stop_detached(profile).await
}

async fn require_detached_services(profile: &LocalProfile) -> Result<()> {
    let units = crate::service_units(profile).await?;
    ensure!(
        units.is_empty(),
        "the selected profile is managed by systemd ({}); use those units to stop or activate it",
        units
            .iter()
            .map(|unit| unit.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(())
}

async fn stop_detached(profile: &LocalProfile) -> Result<StopReport> {
    let hub = crate::process::stop_socket(
        &HubState::socket_path_for(&profile.state)?,
        HUB_SERVICE,
        Instant::now() + STOP_TIMEOUT,
    )
    .await?;
    let host = crate::process::stop_socket(
        &yolo_paths::Paths::new(&profile.host_home).host_socket()?,
        HOST_SERVICE,
        Instant::now() + STOP_TIMEOUT,
    )
    .await?;
    Ok(StopReport {
        services: vec![hub, host],
    })
}

pub async fn start(profile: &LocalProfile, executable: &Path) -> Result<()> {
    let launch = Launch {
        state: profile.state.clone(),
        host_home: profile.host_home.clone(),
        host_executable: executable.to_path_buf(),
        hub_executable: executable.to_path_buf(),
    };
    yolo_hub_local_startup::ensure_running(launch, Instant::now() + START_TIMEOUT).await?;
    Ok(())
}

/// Checks the local state contract with the constants compiled into this
/// process. Callers that activate a different image must run this check with
/// that image instead; see `yolo_local_lifecycle::restart`.
pub fn validate_state(profile: &LocalProfile) -> Result<()> {
    if profile.state.exists() {
        validate_runtime_contract(&profile.state).context(STATE_INCOMPATIBLE)?;
    }
    Ok(())
}

/// Stops and starts the local services. The caller owns the state-contract
/// preflight because only the image that will run may decide compatibility: an
/// older updater must validate with its installed candidate, not itself.
pub async fn restart(profile: &LocalProfile, executable: &Path) -> Result<StopReport> {
    let units = crate::service_units(profile).await?;
    if !units.is_empty() {
        let socket = HubState::socket_path_for(&profile.state)?;
        let hub = HubState::hub_id_for(&profile.state, &profile.host_home)?;
        let report = restart_managed(units, executable).await?;
        yolo_hub_local_startup::wait_for_managed_hub(&socket, hub, Instant::now() + START_TIMEOUT)
            .await.context("waiting for the restarted Hub")?;
        return Ok(report);
    }
    yolo_hub_local_startup::require_host_custody()?;
    let report = stop_detached(profile).await?;
    start(profile, executable)
        .await
        .context(STOPPED_NOT_STARTED)?;
    Ok(report)
}

async fn restart_managed(units: Vec<crate::ServiceUnit>, executable: &Path) -> Result<StopReport> {
    let hubs = units
        .iter()
        .filter(|unit| unit.role() == crate::ServiceRole::Hub)
        .collect::<Vec<_>>();
    let hosts = units
        .iter()
        .filter(|unit| unit.role() == crate::ServiceRole::Host)
        .collect::<Vec<_>>();
    ensure!(
        hubs.len() == 1,
        "managed profile must resolve exactly one Hub service"
    );
    ensure!(
        hosts.len() == 1,
        "managed profile must resolve exactly one Host service"
    );
    let hub = hubs[0];
    let host = hosts[0];
    let mut changes = Vec::new();
    for unit in &units {
        changes.extend(unit.image_plan(executable).await?);
    }
    let mut applied = 0;
    for change in &changes {
        if let Err(error) = crate::supervision::apply_image(change) {
            let recovery = crate::supervision::rollback_images(&changes[..applied], &units, false).await;
            return Err(recovered(error, recovery));
        }
        applied += 1;
    }
    if let Err(error) = crate::supervision::reload_managers(&units).await {
        let recovery = crate::supervision::rollback_images(&changes, &units, false).await;
        return Err(recovered(error, recovery));
    }
    if let Err(error) = hub.stop().await {
        let recovery = crate::supervision::rollback_images(&changes, &units, true).await;
        return Err(recovered(error, recovery));
    }
    if let Err(error) = host.stop().await {
        let recovery = crate::supervision::rollback_images(&changes, &units, true).await;
        return Err(recovered(error, recovery));
    }
    if let Err(error) = host.start().await.context(STOPPED_NOT_STARTED) {
        let recovery = crate::supervision::rollback_images(&changes, &units, true).await;
        return Err(recovered(error, recovery));
    }
    if let Err(error) = hub.start().await.context(STOPPED_NOT_STARTED) {
        let recovery = crate::supervision::rollback_images(&changes, &units, true).await;
        return Err(recovered(error, recovery));
    }
    Ok(StopReport {
        services: vec![
            crate::process::ServiceStop {
                service: "managed hub",
                stopped: true,
                pid: Some(hub.pid()),
            },
            crate::process::ServiceStop {
                service: "managed host",
                stopped: true,
                pid: Some(host.pid()),
            },
        ],
    })
}

fn recovered(error: anyhow::Error, recovery: Result<()>) -> anyhow::Error {
    match recovery {
        Ok(()) => error,
        Err(recovery) => error.context(format!("service recovery also failed: {recovery:#}")),
    }
}
