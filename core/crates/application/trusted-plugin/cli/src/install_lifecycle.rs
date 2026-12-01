use crate::{activation::Activation, execution};
use anyhow::{Context, Result, bail, ensure};
use yolo_trusted_plugin_manifest::TrustedPluginManifest;
use yolo_trusted_plugin_registry::{Registry, RegistryPaths, RegistryRecord, data_digest};

fn can_stop(manifest: &TrustedPluginManifest) -> bool {
    manifest.actions.iter().any(|action| action.id == "stop")
}

pub(crate) fn activate(
    paths: &RegistryPaths,
    registry: &mut Registry,
    previous: &RegistryRecord,
    mut candidate: RegistryRecord,
    connect: impl FnOnce() -> Result<execution::Endpoint>,
) -> Result<()> {
    let id = previous.id.as_str();
    let (next_root, next) = candidate.payload(paths)?;
    if !previous.enabled {
        registry.select(candidate, paths)?;
        return Ok(());
    }
    let (old_root, old) = registry
        .verified(id, paths)
        .context("verify previous plugin before activation")?;
    if !can_stop(&old) {
        if old.startup.is_some() {
            eprintln!(
                "{id}: {} is installed for the next startup. Stop the {} process manually before running yolo plugin startup.",
                next.version, old.version
            );
        }
        registry.select(candidate, paths)?;
        return Ok(());
    }
    let endpoint = connect()?;
    let mut marker = Activation::start(
        registry.get(id).unwrap(),
        old.version.clone(),
        &candidate,
        next.version.clone(),
    );
    marker.save(paths, id)?;
    execution::run_payload(paths, &old_root, &old, &endpoint, Some("stop"))
        .with_context(|| marker.diagnostic(paths, id))?;
    let baseline = data_digest(&paths.data_dir(id)).ok();
    marker.phase = "starting candidate".into();
    marker.save(paths, id)?;
    let activation = (|| -> Result<()> {
        if next.startup.is_some() {
            execution::run_payload(paths, &next_root, &next, &endpoint, None)?;
            candidate.last_startup = Some(execution::status(true));
        }
        marker.phase = "publishing candidate selection".into();
        marker.save(paths, id)?;
        registry.select(candidate.clone(), paths)?;
        Ok(())
    })();
    if let Err(error) = activation {
        let failed_phase = marker.phase.clone();
        let rollback = (|| -> Result<()> {
            if next.startup.is_some() {
                ensure!(can_stop(&next), "candidate has no stop action");
                let (root, manifest) = candidate
                    .payload(paths)
                    .context("verify candidate payload before rollback stop")?;
                execution::run_payload(paths, &root, &manifest, &endpoint, Some("stop"))
                    .context("stop candidate during rollback")?;
            }
            ensure!(
                baseline.is_some() && data_digest(&paths.data_dir(id)).ok() == baseline,
                "shared data compatibility could not be confirmed"
            );
            marker.phase = "restoring previous version".into();
            marker.save(paths, id)?;
            if old.startup.is_some() {
                execution::execute(registry, paths, id, &endpoint, None)
                    .context("verify and restart previous plugin")?;
            }
            Ok(())
        })();
        if let Err(rollback_error) = rollback {
            registry.set_startup(id, execution::status(false), paths)?;
            bail!(
                "{}: {error:#}. Rollback failed: {rollback_error:#}",
                marker.diagnostic(paths, id)
            );
        }
        if old.startup.is_some() {
            registry.set_startup(id, execution::status(true), paths)?;
        }
        Activation::clear(paths, id)?;
        bail!(
            "activation of {id} {} failed during {failed_phase}; restored version {}: {error:#}",
            next.version,
            old.version
        );
    }
    Activation::clear(paths, id)?;
    Ok(())
}
