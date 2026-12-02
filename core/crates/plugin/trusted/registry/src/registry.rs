use std::collections::BTreeMap;

use yolo_paths::coordination::CoordinationLock;
use yolo_paths::{atomic_write_json, read_json};
use yolo_trusted_plugin_manifest::TrustedPluginManifest;

use crate::{RegistryPaths, RegistryRecord};

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("plugin registry I/O failed")]
    Io(#[from] std::io::Error),
    #[error("plugin registry document is invalid")]
    Invalid,
    #[error("plugin manifest is invalid: {0}")]
    Manifest(#[from] yolo_trusted_plugin_manifest::ManifestError),
    #[error("plugin id is already linked")]
    Duplicate,
    #[error("plugin is not linked")]
    NotFound,
    #[error(
        "plugin source changed since link; review the source and rerun yolo plugin link <source> --trust"
    )]
    DigestMismatch,
    #[error("plugin registry path is invalid")]
    Paths,
    #[error("plugin registry is busy")]
    Busy,
}

pub struct Registry {
    paths: RegistryPaths,
    plugin_scope: Option<String>,
    records: BTreeMap<String, RegistryRecord>,
    _lock: Option<CoordinationLock>,
}

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u16,
    plugins: Vec<RegistryRecord>,
}

const DOCUMENT_SCHEMA: u16 = 1;

impl Registry {
    pub fn load(paths: &RegistryPaths) -> Result<Self, RegistryError> {
        Self::open(paths, false)
    }

    /// Serializes mutations across processes; hold it for the whole command.
    pub fn load_locked(paths: &RegistryPaths) -> Result<Self, RegistryError> {
        Self::open(paths, true)
    }

    /// A slow hook serializes only its own plugin. Saving briefly locks the shared document.
    pub fn for_plugin(paths: &RegistryPaths, id: &str) -> Result<Self, RegistryError> {
        let lock = crate::lock::plugin(paths, id)?;
        let mut registry = Self::load(paths)?;
        registry.plugin_scope = Some(id.to_owned());
        registry._lock = Some(lock);
        Ok(registry)
    }

    fn require_scope(&self, id: &str) -> Result<(), RegistryError> {
        if self
            .plugin_scope
            .as_deref()
            .is_some_and(|locked| locked != id)
        {
            return Err(RegistryError::Invalid);
        }
        Ok(())
    }

    fn open(paths: &RegistryPaths, locked: bool) -> Result<Self, RegistryError> {
        let lock = if locked {
            Some(crate::lock::acquire(paths)?)
        } else {
            paths.ensure().map_err(|_| RegistryError::Paths)?;
            None
        };
        let path = paths.registry_file();
        let exists = match std::fs::symlink_metadata(&path) {
            Ok(_) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => return Err(RegistryError::Paths),
        };
        if !exists {
            return Ok(Self {
                paths: paths.clone(),
                plugin_scope: None,
                records: BTreeMap::new(),
                _lock: lock,
            });
        }
        let document: Document = read_json(&path).map_err(|_| RegistryError::Invalid)?;
        if document.schema_version != DOCUMENT_SCHEMA {
            return Err(RegistryError::Invalid);
        }
        let mut records = BTreeMap::new();
        for record in document.plugins {
            if records.insert(record.id.clone(), record).is_some() {
                return Err(RegistryError::Invalid);
            }
        }
        Ok(Self {
            paths: paths.clone(),
            plugin_scope: None,
            records,
            _lock: lock,
        })
    }

    pub fn save(&self, paths: &RegistryPaths) -> Result<(), RegistryError> {
        if let Some(id) = &self.plugin_scope {
            let mut current = Self::load_locked(paths)?;
            if let Some(record) = self.get(id) {
                current.records.insert(id.clone(), record.clone());
            } else {
                current.records.remove(id);
            }
            return current.save(paths);
        }
        paths.ensure().map_err(|_| RegistryError::Paths)?;
        let document = Document {
            schema_version: DOCUMENT_SCHEMA,
            plugins: self.records.values().cloned().collect(),
        };
        atomic_write_json(&paths.registry_file(), &document).map_err(|_| RegistryError::Invalid)
    }

    pub fn records(&self) -> impl Iterator<Item = &RegistryRecord> {
        self.records.values()
    }

    pub fn get(&self, id: &str) -> Option<&RegistryRecord> {
        self.records.get(id)
    }

    pub(crate) fn commit(
        &mut self,
        record: RegistryRecord,
        paths: &RegistryPaths,
    ) -> Result<(), RegistryError> {
        self.require_scope(&record.id)?;
        let id = record.id.clone();
        let previous = self.records.insert(id.clone(), record);
        if let Err(error) = self.save(paths) {
            if let Some(previous) = previous {
                self.records.insert(id, previous);
            } else {
                self.records.remove(&id);
            }
            return Err(error);
        }
        Ok(())
    }

    pub fn unlink(&mut self, id: &str, paths: &RegistryPaths) -> Result<(), RegistryError> {
        self.require_scope(id)?;
        self.records.remove(id).ok_or(RegistryError::NotFound)?;
        self.save(paths)
    }

    pub fn set_enabled(
        &mut self,
        id: &str,
        enabled: bool,
        paths: &RegistryPaths,
    ) -> Result<(), RegistryError> {
        self.require_scope(id)?;
        let record = self.records.get_mut(id).ok_or(RegistryError::NotFound)?;
        record.enabled = enabled;
        self.save(paths)
    }

    pub fn revalidate(
        &self,
        id: &str,
    ) -> Result<(&RegistryRecord, TrustedPluginManifest), RegistryError> {
        let record = self.records.get(id).ok_or(RegistryError::NotFound)?;
        let (_, manifest) = record.payload(&self.paths)?;
        Ok((record, manifest))
    }

    pub fn set_startup(
        &mut self,
        id: &str,
        status: crate::StartupStatus,
        paths: &RegistryPaths,
    ) -> Result<(), RegistryError> {
        self.require_scope(id)?;
        let record = self.records.get_mut(id).ok_or(RegistryError::NotFound)?;
        record.last_startup = Some(status);
        self.save(paths)
    }
}
