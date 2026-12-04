use anyhow::{bail, Context, Result};
use std::path::Path;
use std::process::Command;

use crate::constants::{
    GIT, GIT_BRANCH, GIT_CLONE, GIT_DEPTH, GIT_DEPTH_VALUE, GIT_DIRECTORY, GIT_HEAD, GIT_NO_TAGS,
    GIT_OPTIONS_END, GIT_PROMPT_DISABLED, GIT_REV_PARSE, GIT_TERMINAL_PROMPT,
};

pub(crate) fn clone_registry(repository: &str, destination: &Path) -> Result<()> {
    clone(repository, None, destination)
}

pub(crate) fn clone_source(repository: &str, tag: &str, destination: &Path) -> Result<()> {
    clone(repository, Some(tag), destination)
}

fn clone(repository: &str, tag: Option<&str>, destination: &Path) -> Result<()> {
    let mut command = Command::new(GIT);
    command
        .args([GIT_CLONE, GIT_DEPTH, GIT_DEPTH_VALUE, GIT_NO_TAGS])
        .env(GIT_TERMINAL_PROMPT, GIT_PROMPT_DISABLED);
    if let Some(tag) = tag {
        command.args([GIT_BRANCH, tag]);
    }
    command.args([GIT_OPTIONS_END, repository]).arg(destination);
    run(&mut command).with_context(|| format!("clone {repository}"))
}

pub(crate) fn head(repository: &Path) -> Result<String> {
    let mut command = Command::new(GIT);
    command
        .args([GIT_DIRECTORY])
        .arg(repository)
        .args([GIT_REV_PARSE, GIT_HEAD]);
    let output = command
        .output()
        .context("git is required to install plugins")?;
    if !output.status.success() {
        bail!(
            "cannot read cloned plugin commit: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let head = String::from_utf8(output.stdout)?.trim().to_owned();
    if head.len() != 40 || !head.chars().all(|character| character.is_ascii_hexdigit()) {
        bail!("git returned an invalid plugin commit");
    }
    Ok(head)
}

fn run(command: &mut Command) -> Result<()> {
    let output = command
        .output()
        .context("git is required to read plugin repositories")?;
    if !output.status.success() {
        bail!(
            "git failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}
