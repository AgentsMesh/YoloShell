//! Durable record between stopping the previous plugin and publishing a working selection.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, io::ErrorKind, path::PathBuf};
use yolo_trusted_plugin_registry::{Registry, RegistryPaths, RegistryRecord};

#[derive(Debug, Deserialize, Serialize)]
pub(crate) struct Activation {
    pub previous: String,
    pub previous_source: PathBuf,
    pub previous_digest: String,
    pub candidate: String,
    pub candidate_source: PathBuf,
    pub candidate_digest: String,
    pub phase: String,
}

impl Activation {
    pub(crate) fn start(
        old: &RegistryRecord,
        previous: String,
        new: &RegistryRecord,
        candidate: String,
    ) -> Self {
        Self {
            previous,
            previous_source: old.source.clone(),
            previous_digest: old.digest.clone(),
            candidate,
            candidate_source: new.source.clone(),
            candidate_digest: new.digest.clone(),
            phase: "stopping previous version".into(),
        }
    }

    fn path(paths: &RegistryPaths, id: &str) -> PathBuf {
        paths.state_root.join(id).join("activation.json")
    }

    pub(crate) fn save(&self, paths: &RegistryPaths, id: &str) -> Result<()> {
        let path = Self::path(paths, id);
        yolo_paths::directory::PrivateDirectory::ensure(path.parent().unwrap())?;
        yolo_paths::atomic_write_json(&path, self)?;
        Ok(())
    }

    pub(crate) fn clear(paths: &RegistryPaths, id: &str) -> Result<()> {
        let path = Self::path(paths, id);
        match fs::remove_file(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            result => result?,
        }
        fs::File::open(path.parent().unwrap())?.sync_all()?;
        Ok(())
    }

    pub(crate) fn diagnostic(&self, paths: &RegistryPaths, id: &str) -> String {
        format!(
            "activation of {id} {} stopped during {}; previous version {} is selected at {}. Check {} and ensure the candidate has stopped. After verifying or restoring compatible data, run yolo plugin recover {id} {}",
            self.candidate,
            self.phase,
            self.previous,
            self.previous_source.display(),
            paths.data_dir(id).display(),
            crate::constants::RECOVER_DATA_FLAG
        )
    }
}

pub(crate) fn pending(
    paths: &RegistryPaths,
    registry: &Registry,
    id: &str,
) -> Result<Option<Activation>> {
    let record = registry.get(id).context("plugin is not linked")?;
    let path = Activation::path(paths, id);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        other => {
            other?;
        }
    }
    let marker: Activation = yolo_paths::read_json(&path)?;
    if record.source == marker.candidate_source && record.digest == marker.candidate_digest {
        return Ok(None);
    }
    Ok(Some(marker))
}

pub(crate) fn ready(paths: &RegistryPaths, registry: &Registry, id: &str) -> Result<()> {
    if let Some(marker) = pending(paths, registry, id)? {
        anyhow::bail!("{}", marker.diagnostic(paths, id));
    }
    Activation::clear(paths, id)
}

pub(crate) fn recover(paths: &RegistryPaths, id: &str, compatible: bool) -> Result<()> {
    let mut registry = Registry::for_plugin(paths, id)?;
    let Some(marker) = pending(paths, &registry, id)? else {
        println!("{id} has no pending activation");
        return Ok(());
    };
    ensure!(compatible, "{}", marker.diagnostic(paths, id));
    let record = registry.get(id).context("previous plugin is missing")?;
    ensure!(
        record.source == marker.previous_source && record.digest == marker.previous_digest,
        "previous selection changed; inspect before recovery"
    );
    let enabled = record.enabled;
    let (root, manifest) = registry.verified(id, paths)?;
    if enabled && manifest.startup.is_some() {
        crate::execution::run_payload(
            paths,
            &root,
            &manifest,
            &crate::execution::endpoint()?,
            None,
        )
        .with_context(|| format!("recover {id} {}", marker.previous))?;
        registry.set_startup(id, crate::execution::status(true), paths)?;
    }
    Activation::clear(paths, id)?;
    println!("restored {id} {}", marker.previous);
    Ok(())
}
