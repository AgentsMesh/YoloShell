use anyhow::{Context, Result, bail};
use std::path::PathBuf;
use yolo_trusted_plugin_manifest::load;
use yolo_trusted_plugin_registry::{
    Registry, RegistryPaths, RegistryRecord, publish_payload, source_digest,
};

use crate::install_git;
use crate::install_lifecycle;
use crate::install_registry::{DEFAULT_REGISTRY, RegistrySpec, load_spec};

pub(crate) fn install(
    paths: &RegistryPaths,
    id: &str,
    version: Option<&str>,
    registry: Option<&str>,
    dry_run: bool,
    json: bool,
) -> Result<()> {
    let registry_url = registry.unwrap_or(DEFAULT_REGISTRY);
    let temporary = tempfile::tempdir().context("create plugin install directory")?;
    let registry_dir = temporary.path().join("registry");
    install_git::clone_registry(registry_url, &registry_dir)?;
    let spec = load_spec(&registry_dir, id, version)?;

    let source_dir = temporary.path().join("source");
    install_git::clone_source(&spec.source.repository, &spec.source.tag, &source_dir)?;
    let head = install_git::head(&source_dir)?;
    if head != spec.source.commit {
        bail!(
            "registry source commit mismatch: expected {}, got {}",
            spec.source.commit,
            head
        );
    }

    let prepared = temporary.path().join("prepared");
    yolo_trusted_plugin_registry::copy_payload(&source_dir.join(&spec.source.path), &prepared)?;
    let manifest = load(&prepared).context("load plugin manifest from registry source")?;
    if manifest != spec.manifest {
        bail!("registry manifest does not match the plugin source manifest");
    }
    let digest = source_digest(&prepared)?;
    if dry_run {
        return print_verified_source(&spec, &digest, json);
    }

    let mut registry = Registry::for_plugin(paths, &spec.id)?;
    let target = installed_path(paths, &spec.id, &spec.version);
    let previous = registry.get(&spec.id).cloned();
    if previous.is_some() {
        crate::activation::ready(paths, &registry, &spec.id)?;
    }
    publish_payload(&prepared, &target, &digest).context("stage verified plugin source")?;
    let candidate = RegistryRecord::prepare(&target, &digest)?;
    if let Some(old) = &previous {
        if old.source == candidate.source {
            registry.verified(&spec.id, paths)?;
            if !old.enabled {
                registry.set_enabled(&spec.id, true, paths)?;
            }
        } else {
            install_lifecycle::activate(
                paths,
                &mut registry,
                old,
                candidate,
                crate::execution::endpoint,
            )?;
        }
    } else {
        registry.select(candidate, paths)?;
    }
    if json {
        return print_verified_source(&spec, &digest, true);
    }
    if previous.is_some() {
        println!(
            "updated {} to {} at {}",
            spec.id,
            spec.version,
            target.display()
        );
    } else {
        println!(
            "installed {} {} at {}",
            spec.id,
            spec.version,
            target.display()
        );
    }
    Ok(())
}

fn print_verified_source(spec: &RegistrySpec, digest: &str, json: bool) -> Result<()> {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "id": spec.id,
                "version": spec.version,
                "source": spec.source,
                "digest": digest,
                "manifest": spec.manifest,
            }))?
        );
    } else {
        println!(
            "id: {}\nversion: {}\nsource: {} @ {} ({})\ndigest: {}\nstartup: {:?}\nactions: {:?}",
            spec.id,
            spec.version,
            spec.source.repository,
            spec.source.commit,
            spec.source.tag,
            digest,
            spec.manifest.startup,
            spec.manifest.actions
        );
    }
    Ok(())
}

fn installed_path(paths: &RegistryPaths, id: &str, version: &str) -> PathBuf {
    paths.config.join("sources").join(id).join(version)
}
