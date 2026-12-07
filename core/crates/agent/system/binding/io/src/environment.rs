//! Execution-host environment supplied by the process launching the managed provider.
use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsStr,
    io::Read,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;
use yolo_paths::{Paths, namespace_lease::NamespaceLease};

mod cipher;
mod registration;
pub use registration::{bind_launch, bound_id};
pub use yolo_agent_contract::AGENT_ENVIRONMENT_DIRECTORY as DIRECTORY;
pub use yolo_agent_contract::AGENT_ENVIRONMENT_ID as LAUNCH_ID;
pub const RESUME_COMMAND: &str = "resume-agent";
pub const LAUNCH_COMMAND: &str = "launch-agent";
const FORMAT: &str = "yolo.agent.environment.v1";
const INVALID: &str = "invalid session environment";
const RESERVED: &[u8] = b"YOLO_";

pub struct SessionEnvironment {
    paths: Paths,
    namespace: NamespaceLease,
    terminal: Uuid,
    epoch: Uuid,
}

impl SessionEnvironment {
    pub fn current() -> Result<Self> {
        use yolo_agent_adapter_contract::constants::{
            YOLO_RUNTIME_EPOCH_ENV, YOLO_TERMINAL_ID_ENV,
        };
        let paths = Paths::new(PathBuf::from(
            std::env::var_os(yolo_agent_runtime::NATIVE_HOOK_HOME_ENV).context(INVALID)?,
        ));
        let terminal = Uuid::parse_str(&std::env::var(YOLO_TERMINAL_ID_ENV)?)?;
        let epoch = Uuid::parse_str(&std::env::var(YOLO_RUNTIME_EPOCH_ENV)?)?;
        let session = paths.session_dir(terminal);
        let namespace = NamespaceLease::capture(&[("home", paths.home()), ("session", &session)])?;
        Ok(Self {
            paths,
            namespace,
            terminal,
            epoch,
        })
    }

    fn verify(&self) -> Result<()> {
        // Only the live runtime may publish. Archive and reuse of the terminal are
        // serialized with the caller's session lifecycle guard.
        let runtime: yolo_terminal_model::RuntimeRecord = self
            .namespace
            .read_json(&self.paths.runtime_record(self.terminal))?;
        let manifest: yolo_terminal_model::TerminalManifest = self
            .namespace
            .read_json(&self.paths.manifest(self.terminal))?;
        ensure!(
            runtime.terminal_id == self.terminal
                && runtime.runtime_epoch == self.epoch
                && manifest.terminal_id == self.terminal
                && !manifest.archived,
            INVALID
        );
        Ok(())
    }

    fn directory(&self) -> PathBuf {
        self.paths.session_dir(self.terminal).join(DIRECTORY)
    }

    fn associated_data(&self, kind: &str, id: Uuid) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec(&(FORMAT, self.terminal, kind, id))?)
    }

    /// Called at exec in the launching process. The kernel representation preserves
    /// Unix bytes, empty values, and newlines without passing them through a shell.
    pub fn save_launch(&self, kind: &str) -> Result<Uuid> {
        let guard = yolo_paths::durable_mutation::SessionDurableMutationGuard::acquire_participant(
            &self.paths,
            &self.namespace,
            self.terminal,
        )?;
        self.verify()?;
        let directory = self.directory();
        self.namespace.ensure_directory(&directory)?;
        let id = Uuid::new_v4();
        let mut bytes = zeroize::Zeroizing::new(Vec::new());
        for (name, value) in std::env::vars_os() {
            if name.as_bytes().starts_with(RESERVED) {
                continue;
            }
            bytes.extend_from_slice(name.as_bytes());
            bytes.push(b'=');
            bytes.extend_from_slice(value.as_bytes());
            bytes.push(0);
        }
        let sealed = cipher::seal(
            &self.namespace,
            self.paths.home(),
            &self.associated_data(kind, id)?,
            &bytes,
        )?;
        let file = self.namespace.file(&directory.join(blob_name(kind, id)))?;
        yolo_paths::write_private_bytes_guarded(file, &sealed, sealed.len() as u64, || {
            guard.verify_session_directory()
        })?;
        Ok(id)
    }

    pub fn apply(&self, command: &mut Command, kind: &str, id: Uuid) -> Result<()> {
        self.verify()?;
        let entry = self
            .namespace
            .file(&self.directory().join(blob_name(kind, id)))?;
        let mut file = entry.open_read(MAX_ENV_FILE_BYTES)?;
        let mut sealed = Vec::new();
        file.file_mut()
            .take(MAX_ENV_FILE_BYTES + 1)
            .read_to_end(&mut sealed)?;
        ensure!(sealed.len() as u64 <= MAX_ENV_FILE_BYTES, INVALID);
        let bytes = cipher::open(
            &self.namespace,
            self.paths.home(),
            &self.associated_data(kind, id)?,
            sealed,
        )?;
        command.env_clear();
        command.envs(std::env::vars_os().filter(|(name, _)| name.as_bytes().starts_with(RESERVED)));
        for field in bytes.split(|b| *b == 0).filter(|field| !field.is_empty()) {
            let separator = field
                .iter()
                .position(|byte| *byte == b'=')
                .context(INVALID)?;
            let key = &field[..separator];
            ensure!(!key.is_empty() && !key.starts_with(RESERVED), INVALID);
            command.env(
                OsStr::from_bytes(key),
                OsStr::from_bytes(&field[separator + 1..]),
            );
        }
        command.env(LAUNCH_ID, id.to_string());
        Ok(())
    }
}

// Linux's maximum argument/environment block is 6 MiB, below this envelope bound.
const MAX_ENV_FILE_BYTES: u64 = 8 * 1024 * 1024;

fn blob_name(kind: &str, id: Uuid) -> String {
    format!("{}-{id}", yolo_crypto::sha256_hex(kind.as_bytes()))
}

#[cfg(test)]
#[path = "../unit_tests/environment.rs"]
mod tests;
