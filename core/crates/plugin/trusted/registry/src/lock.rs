use crate::{RegistryError, RegistryPaths};
use sha2::{Digest, Sha256};
use std::path::Path;
use yolo_paths::coordination::CoordinationLock;

const LOCK_BYTES: u64 = 4096;
const ATTEMPTS: usize = 600;
const DELAY_MS: u64 = 10;

pub(crate) fn acquire(paths: &RegistryPaths) -> Result<CoordinationLock, RegistryError> {
    acquire_path(paths, &paths.lock_file())
}

pub(crate) fn plugin(paths: &RegistryPaths, id: &str) -> Result<CoordinationLock, RegistryError> {
    let name = format!("plugin-{:x}.lock", Sha256::digest(id.as_bytes()));
    acquire_path(paths, &paths.config.join(name))
}

fn acquire_path(paths: &RegistryPaths, path: &Path) -> Result<CoordinationLock, RegistryError> {
    paths.ensure().map_err(|_| RegistryError::Paths)?;
    for _ in 0..ATTEMPTS {
        if let Some(lock) =
            CoordinationLock::try_acquire(path, LOCK_BYTES).map_err(|_| RegistryError::Paths)?
        {
            return Ok(lock);
        }
        std::thread::sleep(std::time::Duration::from_millis(DELAY_MS));
    }
    Err(RegistryError::Busy)
}
