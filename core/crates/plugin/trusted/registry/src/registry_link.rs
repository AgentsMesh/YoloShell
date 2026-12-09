use std::path::{Path, PathBuf};

use yolo_trusted_plugin_manifest::{TrustedPluginManifest, load};

use crate::{
    Registry, RegistryError, RegistryPaths, RegistryRecord, publish_payload, source_digest,
};

impl Registry {
    pub fn link(
        &mut self,
        source: &Path,
        paths: &RegistryPaths,
    ) -> Result<RegistryRecord, RegistryError> {
        let record = RegistryRecord::prepare(source, &source_digest(source)?)?;
        if self.get(&record.id).is_some() {
            return Err(RegistryError::Duplicate);
        }
        self.select(record, paths)
    }

    pub fn link_approved(
        &mut self,
        source: &Path,
        digest: &str,
        paths: &RegistryPaths,
    ) -> Result<RegistryRecord, RegistryError> {
        let mut record = RegistryRecord::prepare(source, digest)?;
        if let Some(previous) = self.get(&record.id) {
            if record.source != previous.source {
                return Err(RegistryError::Duplicate);
            }
            record.enabled = previous.enabled;
            if record.digest == previous.digest {
                return Ok(previous.clone());
            }
        }
        self.select(record, paths)
    }

    pub fn replace_approved(
        &mut self,
        source: &Path,
        digest: &str,
        paths: &RegistryPaths,
    ) -> Result<RegistryRecord, RegistryError> {
        self.select(RegistryRecord::prepare(source, digest)?, paths)
    }

    pub fn select(
        &mut self,
        record: RegistryRecord,
        paths: &RegistryPaths,
    ) -> Result<RegistryRecord, RegistryError> {
        record.payload(paths)?;
        self.commit(record.clone(), paths)?;
        Ok(record)
    }

    pub fn verified(
        &mut self,
        id: &str,
        paths: &RegistryPaths,
    ) -> Result<(PathBuf, TrustedPluginManifest), RegistryError> {
        let mut record = self.get(id).ok_or(RegistryError::NotFound)?.clone();
        let digest = record.approved_digest(paths)?;
        let payload = record.open_payload(paths, &digest)?;
        if record.digest != digest {
            record.digest = digest;
            self.commit(record, paths)?;
        }
        Ok(payload)
    }
}

impl RegistryRecord {
    pub fn prepare(source: &Path, digest: &str) -> Result<Self, RegistryError> {
        let source = source.canonicalize()?;
        let manifest = load(&source)?;
        if source_digest(&source)? != digest {
            return Err(RegistryError::DigestMismatch);
        }
        Ok(Self {
            id: manifest.id,
            source,
            digest: digest.into(),
            enabled: true,
            platforms: manifest.platforms,
            installed_at_unix_ms: std::time::UNIX_EPOCH
                .elapsed()
                .unwrap_or_default()
                .as_millis() as u64,
            last_startup: None,
        })
    }

    fn approved_digest(&self, paths: &RegistryPaths) -> Result<String, RegistryError> {
        let digest = source_digest(&self.source)?;
        if self.digest == digest {
            return Ok(digest);
        }
        // An existing snapshot already uses the payload digest. Old registry records
        // had no snapshot and approved the full tree, including Git metadata.
        if self.digest.len() != 64
            || !self.digest.bytes().all(|c| c.is_ascii_hexdigit())
            || paths
                .config
                .join("payloads")
                .join(&self.digest)
                .try_exists()?
        {
            return Err(RegistryError::DigestMismatch);
        }
        crate::payload::migrate_digest(&self.source, &self.digest)?
            .ok_or(RegistryError::DigestMismatch)
    }

    pub fn payload(
        &self,
        paths: &RegistryPaths,
    ) -> Result<(PathBuf, TrustedPluginManifest), RegistryError> {
        let digest = self.approved_digest(paths)?;
        self.open_payload(paths, &digest)
    }

    fn open_payload(
        &self,
        paths: &RegistryPaths,
        digest: &str,
    ) -> Result<(PathBuf, TrustedPluginManifest), RegistryError> {
        let target = paths.config.join("payloads").join(digest);
        publish_payload(&self.source, &target, digest)?;
        let manifest = load(&target)?;
        if manifest.id != self.id {
            return Err(RegistryError::DigestMismatch);
        }
        Ok((target, manifest))
    }
}
