//! Local trusted-plugin registry. Yolo stores metadata only; the linked source stays in place.

mod digest;
mod lock;
mod paths;
mod payload;
mod record;
mod registry;
mod registry_link;

pub use paths::RegistryPaths;
pub use payload::{copy_payload, data_digest, publish_payload, source_digest};
pub use record::{RegistryRecord, StartupStatus};
pub use registry::{Registry, RegistryError};
