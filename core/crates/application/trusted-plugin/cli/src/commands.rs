use std::path::PathBuf;

use anyhow::Result;
use yolo_trusted_plugin_manifest::load;
use yolo_trusted_plugin_registry::{Registry, RegistryPaths, source_digest};

use crate::arguments::{Arguments, Command as RootCommand, PluginCommand};

pub(crate) fn run(arguments: Arguments) -> Result<()> {
    let RootCommand::Plugin(options) = arguments.command;
    run_command(options.into_command())
}

pub(crate) fn run_command(command: PluginCommand) -> Result<()> {
    let paths = crate::paths::registry_paths()?;
    match command {
        PluginCommand::List {
            installed,
            registry,
            json,
        } => crate::catalogue::list(&paths, installed, registry.as_deref(), json),
        PluginCommand::Describe { id, json } => describe(&paths, &id, json),
        PluginCommand::Link { dir, trust, json } => link(&paths, &dir, trust, json),
        PluginCommand::Install {
            id,
            version,
            registry,
            dry_run,
            trust: _,
            json,
        } => crate::install::install(
            &paths,
            &id,
            version.as_deref(),
            registry.as_deref(),
            dry_run,
            json,
        ),
        PluginCommand::Unlink { id } => mutate(&paths, &id, None),
        PluginCommand::Enable { id } => mutate(&paths, &id, Some(true)),
        PluginCommand::Disable { id } => mutate(&paths, &id, Some(false)),
        PluginCommand::Recover {
            id,
            previous_data_compatible,
        } => crate::activation::recover(&paths, &id, previous_data_compatible),
        PluginCommand::Startup { json } => crate::execution::startup(&paths, json),
        PluginCommand::Action { id, action, json } => {
            crate::execution::invoke_action(&paths, &id, &action, json)
        }
        PluginCommand::Status { id, json } => status(&paths, &id, json),
        PluginCommand::Log { id } => log(&paths, &id),
        PluginCommand::DataDir { id } => print_path(&paths, &id),
    }
}

pub(super) fn print_json(value: &impl serde::Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn describe(paths: &RegistryPaths, id: &str, json: bool) -> Result<()> {
    let mut registry = Registry::for_plugin(paths, id)?;
    let (_, manifest) = registry.verified(id, paths)?;
    let record = registry.get(id).unwrap();
    if json {
        print_json(&serde_json::json!({"record": record, "manifest": manifest}))?;
    } else {
        println!(
            "id: {}\nname: {}\nversion: {}\nsource: {}\ndigest: {}\nplatforms: {:?}\nweb: {:?}\napi: {:?}",
            manifest.id,
            manifest.name,
            manifest.version,
            record.source.display(),
            record.digest,
            record.platforms,
            manifest.web,
            manifest.api
        );
    }
    Ok(())
}

fn link(paths: &RegistryPaths, dir: &PathBuf, trust: bool, json: bool) -> Result<()> {
    let manifest = load(dir)?;
    let digest = source_digest(dir)?;
    if json {
        print_json(&serde_json::json!({"manifest": manifest, "digest": digest}))?;
    } else {
        println!(
            "id: {}\nstartup: {:?}\nactions: {:?}\ndigest: {}",
            manifest.id, manifest.startup, manifest.actions, digest
        );
    }
    if !trust {
        anyhow::bail!("review the commands and digest above, then rerun with --trust");
    }
    let mut registry = Registry::for_plugin(paths, &manifest.id)?;
    if registry.get(&manifest.id).is_some() {
        crate::activation::ready(paths, &registry, &manifest.id)?;
    }
    registry.link_approved(dir, &digest, paths)?;
    Ok(())
}

fn mutate(paths: &RegistryPaths, id: &str, enabled: Option<bool>) -> Result<()> {
    let mut registry = Registry::for_plugin(paths, id)?;
    if enabled == Some(true) && registry.get(id).is_some() {
        crate::activation::ready(paths, &registry, id)?;
    }
    if let Some(enabled) = enabled {
        registry.set_enabled(id, enabled, paths)?;
    } else {
        registry.unlink(id, paths)?;
        crate::activation::Activation::clear(paths, id)?;
    }
    Ok(())
}

fn status(paths: &RegistryPaths, id: &str, json: bool) -> Result<()> {
    let registry = Registry::load(paths)?;
    let record = registry
        .get(id)
        .ok_or_else(|| anyhow::anyhow!("plugin is not linked"))?;
    let pending = crate::activation::pending(paths, &registry, id)?;
    if json {
        let mut value = serde_json::to_value(record)?;
        if let Some(marker) = pending {
            value["pending_activation"] = serde_json::to_value(marker)?;
        }
        print_json(&value)?;
    } else if let Some(marker) = pending {
        println!("{}", marker.diagnostic(paths, id));
    } else {
        println!("{}: {:?}", id, record.last_startup);
    }
    Ok(())
}

fn log(paths: &RegistryPaths, id: &str) -> Result<()> {
    let registry = Registry::load(paths)?;
    registry
        .get(id)
        .ok_or_else(|| anyhow::anyhow!("plugin is not linked"))?;
    let Ok(entries) = std::fs::read_dir(paths.log_dir(id)) else {
        println!("no captured log");
        return Ok(());
    };
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let Ok(modified) = metadata.modified() else {
            continue;
        };
        if newest.as_ref().map_or(true, |(time, _)| modified > *time) {
            newest = Some((modified, entry.path()));
        }
    }
    let Some((_, path)) = newest else {
        println!("no captured log");
        return Ok(());
    };
    let bytes = std::fs::read(path)?;
    let start = bytes.len().saturating_sub(64 * 1024);
    print!("{}", String::from_utf8_lossy(&bytes[start..]));
    Ok(())
}

fn print_path(paths: &RegistryPaths, id: &str) -> Result<()> {
    let registry = Registry::load(paths)?;
    registry
        .get(id)
        .ok_or_else(|| anyhow::anyhow!("plugin is not linked"))?;
    println!("{}", paths.data_dir(id).display());
    Ok(())
}
