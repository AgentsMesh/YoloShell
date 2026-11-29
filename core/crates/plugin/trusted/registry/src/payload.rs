//! Copies and verifies the files exposed to a trusted plugin process.
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use yolo_paths::directory::PrivateDirectory;

#[derive(Clone, Copy, PartialEq)]
enum Scope {
    Payload,
    Snapshot,
    All,
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct Entry {
    relative: PathBuf,
    directory: bool,
}

fn entries(root: &Path, scope: Scope) -> io::Result<Vec<Entry>> {
    let mut stack = vec![PathBuf::new()];
    let mut entries = Vec::new();
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(root.join(&dir))? {
            let entry = entry?;
            let name = entry.file_name();
            if name == ".git" {
                match scope {
                    Scope::Payload => continue,
                    Scope::Snapshot => {
                        return Err(io::Error::other("executable payload contains Git metadata"));
                    }
                    Scope::All => {}
                }
            }
            let kind = entry.file_type()?;
            let relative = dir.join(name);
            if kind.is_dir() {
                stack.push(relative.clone());
            } else if !kind.is_file() {
                return Err(io::Error::other(format!(
                    "unsupported plugin entry: {}",
                    entry.path().display()
                )));
            }
            entries.push(Entry {
                relative,
                directory: kind.is_dir(),
            });
        }
    }
    entries.sort();
    Ok(entries)
}

fn encode(hash: Sha256) -> String {
    format!("{:x}", hash.finalize())
}

fn add(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

fn open_file(path: &Path) -> io::Result<fs::File> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("payload entry is not a file"));
    }
    Ok(file)
}

fn hash_tree(root: &Path, scope: Scope) -> io::Result<String> {
    let mut hash = Sha256::new();
    let root_meta = root.symlink_metadata()?;
    if !root_meta.is_dir() {
        return Err(io::Error::other("expected a plugin directory"));
    }
    if scope == Scope::All {
        hash.update(root_meta.permissions().mode().to_le_bytes());
    }
    for entry in entries(root, scope)? {
        let path = root.join(&entry.relative);
        add(&mut hash, entry.relative.as_os_str().as_encoded_bytes());
        hash.update([u8::from(entry.directory)]);
        let meta = path.symlink_metadata()?;
        let mode = meta.permissions().mode();
        if scope == Scope::All {
            hash.update(mode.to_le_bytes());
        } else if !entry.directory {
            hash.update([u8::from(mode & 0o111 != 0)]);
        }
        if !entry.directory {
            let mut file = open_file(&path)?;
            let metadata = file.metadata()?;
            hash.update(metadata.len().to_le_bytes());
            if io::copy(&mut file, &mut hash)? != metadata.len() {
                return Err(io::Error::other("plugin file changed while hashing"));
            }
        }
    }
    Ok(encode(hash))
}

pub fn source_digest(root: &Path) -> io::Result<String> {
    hash_tree(root, Scope::Payload)
}

/// A failed candidate may have migrated the shared data directory. Only an
/// unchanged tree of regular files and directories establishes automatic rollback.
pub fn data_digest(root: &Path) -> io::Result<String> {
    hash_tree(root, Scope::All)
}

fn copy_tree(source: &Path, target: &Path, scope: Scope) -> io::Result<()> {
    let entries = entries(source, scope)?;
    fs::create_dir(target)?;
    for entry in &entries {
        let dest = target.join(&entry.relative);
        if entry.directory {
            fs::create_dir(&dest)?;
        } else {
            let mut input = open_file(&source.join(&entry.relative))?;
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dest)?;
            io::copy(&mut input, &mut output)?;
            output.set_permissions(input.metadata()?.permissions())?;
            output.sync_all()?;
        }
    }
    for entry in entries.iter().rev().filter(|entry| entry.directory) {
        fs::File::open(target.join(&entry.relative))?.sync_all()?;
        fs::set_permissions(
            target.join(&entry.relative),
            fs::metadata(source.join(&entry.relative))?.permissions(),
        )?;
    }
    fs::File::open(target)?.sync_all()
}

pub fn copy_payload(source: &Path, target: &Path) -> io::Result<()> {
    copy_tree(source, target, Scope::Payload)
}

/// Publish a verified directory with a rename on the target filesystem. Daemons
/// can continue lazy-loading the content-addressed payload after their hook exits.
pub fn publish_payload(source: &Path, target: &Path, digest: &str) -> io::Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("missing payload directory"))?;
    PrivateDirectory::ensure(parent).map_err(io::Error::other)?;
    if target.starts_with(source) {
        return Err(io::Error::other(
            "plugin source contains the installation directory",
        ));
    }
    if !target.try_exists()? {
        let temporary = tempfile::tempdir_in(parent)?;
        let staged = temporary.path().join("payload");
        copy_payload(source, &staged)?;
        if hash_tree(&staged, Scope::Snapshot)? != digest {
            return Err(io::Error::other("staged payload digest changed"));
        }
        fs::rename(staged, target)?;
        fs::File::open(parent)?.sync_all()?;
    }
    if hash_tree(target, Scope::Snapshot)? != digest {
        return Err(io::Error::other("installed payload digest changed"));
    }
    Ok(())
}

/// Derive the scoped digest from a private copy of the exact tree the old
/// registry approved. This avoids approving a second read of mutable source.
pub(crate) fn migrate_digest(source: &Path, approved: &str) -> io::Result<Option<String>> {
    let temporary = tempfile::tempdir()?;
    let snapshot = temporary.path().join("old");
    copy_tree(source, &snapshot, Scope::All)?;
    if crate::digest::legacy_digest(&snapshot)? != approved {
        return Ok(None);
    }
    source_digest(&snapshot).map(Some)
}
