use super::{constants, metadata};
use anyhow::{Context, Result, ensure};
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn session_files(root: &Path, cwd: &Path, session_id: &str) -> Result<Vec<PathBuf>> {
    let Some(id) = super::argv::canonical_session_id(session_id) else {
        return Ok(Vec::new());
    };
    let name = format!("{id}.{}", crate::agent::constants::JSONL_EXTENSION);
    let canonical = cwd.canonicalize().ok();
    let mut files = Vec::new();
    for directory in std::iter::once(cwd).chain(canonical.as_deref().filter(|path| *path != cwd)) {
        for ancestor in directory.ancestors() {
            let candidate = project_directory(root, ancestor).join(&name);
            match fs::symlink_metadata(&candidate) {
                Ok(stat) if stat.is_file() => files.push(candidate),
                Ok(_) => {}
                Err(error)
                    if matches!(
                        error.raw_os_error(),
                        Some(libc::ENOENT | libc::ENOTDIR | libc::ENAMETOOLONG)
                    ) => {}
                Err(error) => return Err(error).context(constants::EVIDENCE_ENTRY_INSPECT_ERROR),
            }
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

pub(super) fn evidence_files(root: &Path, cwd: &Path) -> Result<Vec<PathBuf>> {
    let mut directories = project_directories(root, cwd)?;
    directories.sort();
    directories.dedup();
    let mut files = Vec::new();
    for directory in directories {
        collect_directory(&directory, &mut files)?;
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn project_directories(root: &Path, cwd: &Path) -> Result<Vec<PathBuf>> {
    let canonical = cwd.canonicalize().ok();
    let mut directories = Vec::new();
    for working in std::iter::once(cwd).chain(canonical.as_deref().filter(|path| *path != cwd)) {
        ensure!(
            working.ancestors().count() <= constants::MAX_PROJECT_ANCESTOR_SCOPES,
            constants::PROJECT_ANCESTOR_LIMIT_ERROR
        );
        directories.extend(
            working
                .ancestors()
                .map(|path| project_directory(root, path)),
        );
    }
    Ok(directories)
}

pub(super) fn project_directory(root: &Path, cwd: &Path) -> PathBuf {
    let key: String = cwd
        .to_string_lossy()
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character
            } else {
                constants::PROJECT_PATH_REPLACEMENT
            }
        })
        .collect();
    root.join(key)
}

fn collect_directory(directory: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error).context(constants::EVIDENCE_DIRECTORY_READ_ERROR),
    };
    for (index, entry) in entries.enumerate() {
        ensure!(
            index < constants::MAX_PROJECT_DIRECTORY_ENTRIES,
            constants::DISCOVERY_ENTRY_LIMIT_ERROR
        );
        let entry = entry.context(constants::EVIDENCE_ENTRY_READ_ERROR)?;
        let file_type = entry
            .file_type()
            .context(constants::EVIDENCE_ENTRY_INSPECT_ERROR)?;
        if file_type.is_file() && metadata::main_transcript_path(&entry.path()) {
            ensure!(
                files.len() < constants::MAX_PROJECT_TRANSCRIPTS,
                constants::DISCOVERY_FILE_LIMIT_ERROR
            );
            files.push(entry.path());
        }
    }
    Ok(())
}
