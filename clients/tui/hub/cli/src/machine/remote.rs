use crate::constants::*;
use anyhow::{Context, Result, ensure};
use std::{path::PathBuf, process::Output};
use tokio::process::Command;
use yolo_hub_identity::HubId;

pub(crate) struct RemoteIdentity {
    pub(crate) hub: HubId,
    pub(crate) public_key: String,
    pub(crate) peer_socket: PathBuf,
    pub(crate) additive_control_grant: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GrantReceipt {
    Applied,
    Pending,
    Unknown,
    Legacy,
    LocalProbeUnsupported,
}

pub(crate) async fn identity(target: &str, remote_yolo: &str) -> Result<RemoteIdentity> {
    let output = ssh(
        target,
        remote_command(remote_yolo, "machine identity --json"),
    )
    .await
    .context(MACHINE_SSH_FAILED)?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let hint = if stderr.contains("unrecognized subcommand") {
        format!("; {MACHINE_OLDER_PROVIDER_HINT}")
    } else {
        String::new()
    };
    ensure!(
        output.status.success(),
        "{}: {}{hint}",
        MACHINE_SSH_FAILED,
        stderr.trim()
    );
    parse_identity(&String::from_utf8_lossy(&output.stdout))
}

pub(crate) async fn grant_remote(
    target: &str,
    remote_yolo: &str,
    provider: HubId,
    identity: yolo_hub_delegation::PeerIdentity,
) -> Result<GrantReceipt> {
    let command = grant_command(
        remote_yolo,
        provider,
        identity.hub(),
        crate::output::key_text(identity),
    );
    let Ok(output) = ssh(target, command).await else {
        return Ok(GrantReceipt::Unknown);
    };
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        for message in [DELEGATED_CONTROL_CONFLICT, GRANT_PROVIDER_CHANGED] {
            if error.contains(message) {
                anyhow::bail!(message);
            }
        }
        return Ok(GrantReceipt::Unknown);
    }
    Ok(
        if parse_applied(&String::from_utf8_lossy(&output.stdout))? {
            GrantReceipt::Applied
        } else {
            GrantReceipt::Pending
        },
    )
}

pub(super) async fn ssh(target: &str, command: String) -> Result<Output> {
    let mut ssh = Command::new(SSH_PROGRAM);
    ssh.args([
        "-T",
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=10",
        target,
    ])
    .arg(command)
    .kill_on_drop(true);
    tokio::time::timeout(SSH_OPERATION_TIMEOUT, ssh.output())
        .await
        .context("Remote command timed out over SSH")?
        .context("Could not run the remote command over SSH")
}

fn grant_command(
    remote_yolo: &str,
    provider: HubId,
    consumer: HubId,
    public_key: String,
) -> String {
    let command = format!(
        "machine grant --provider {} --consumer {} --public-key {} --json",
        shell_quote(&provider.to_string()),
        shell_quote(&consumer.to_string()),
        shell_quote(&public_key),
    );
    remote_command(remote_yolo, &command)
}

pub(super) fn remote_command(remote_yolo: &str, command: &str) -> String {
    if remote_yolo == REMOTE_YOLO_DEFAULT {
        format!(
            "if command -v yolo >/dev/null 2>&1; then exec yolo {command}; else exec \"$HOME/.local/bin/yolo\" {command}; fi"
        )
    } else {
        format!("exec {} {command}", shell_quote(remote_yolo))
    }
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn parse_identity(stdout: &str) -> Result<RemoteIdentity> {
    for line in stdout.lines().rev() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
            continue;
        };
        let Some(hub) = value.get(HUB_ID_FIELD).and_then(|value| value.as_str()) else {
            continue;
        };
        let Some(public_key) = value.get(PUBLIC_KEY_FIELD).and_then(|value| value.as_str()) else {
            continue;
        };
        let Some(peer_socket) = value.get("peer_socket").and_then(|value| value.as_str()) else {
            continue;
        };
        return Ok(RemoteIdentity {
            hub: hub.parse().context(MACHINE_INVALID_RESPONSE)?,
            public_key: public_key.to_owned(),
            peer_socket: peer_socket.into(),
            additive_control_grant: value
                .get("additive_control_grant")
                .and_then(|value| value.as_bool())
                == Some(true),
        });
    }
    anyhow::bail!(MACHINE_INVALID_RESPONSE)
}

fn parse_applied(stdout: &str) -> Result<bool> {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(stdout.trim())
        && let Some(applied) = value.get("applied").and_then(|value| value.as_bool())
    {
        return Ok(applied);
    }
    for line in stdout.lines().rev() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
            continue;
        };
        if let Some(applied) = value.get("applied").and_then(|value| value.as_bool()) {
            return Ok(applied);
        }
    }
    anyhow::bail!(MACHINE_REMOTE_GRANT_FAILED)
}

#[cfg(test)]
mod tests {
    use super::parse_applied;

    #[test]
    fn parses_pretty_remote_receipts() {
        assert!(parse_applied("{\n  \"applied\": true\n}").unwrap());
        assert!(!parse_applied("{\n  \"applied\": false\n}").unwrap());
    }
}
