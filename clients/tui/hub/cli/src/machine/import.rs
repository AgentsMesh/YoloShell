use crate::AddMachine;
use crate::configuration::{identity, import_change};
use crate::constants::*;
use crate::machine::remote::{GrantReceipt, identity as remote_identity};
use anyhow::{Context, Result, ensure};
use std::{path::Path, time::Duration};
use tokio::time::Instant;
use yolo_hub_federation_settings::validate_ssh_target;
use yolo_hub_identity::HubId;
use yolo_hub_management_client::execute;
use yolo_hub_rpc_protocol::Command as HubRpcCommand;

pub(crate) async fn observe(
    socket: &Path,
    entry: HubId,
    args: &AddMachine,
    timeout: Duration,
) -> Result<()> {
    run(socket, entry, args, timeout, false).await
}

pub(crate) async fn connect(
    socket: &Path,
    entry: HubId,
    args: &AddMachine,
    timeout: Duration,
) -> Result<()> {
    ensure!(!args.pin_only, "machine connect cannot use --pin-only");
    run(socket, entry, args, timeout, true).await
}

async fn run(
    socket: &Path,
    entry: HubId,
    args: &AddMachine,
    timeout: Duration,
    control: bool,
) -> Result<()> {
    validate_ssh_target(&args.target)?;
    let remote = remote_identity(&args.target, &args.remote_yolo).await?;
    let peer = identity(remote.hub, &remote.public_key)?;
    let snapshot = super::read(socket, entry, Instant::now() + timeout).await?;
    let change = import_change(
        &snapshot,
        args.target.clone(),
        remote.peer_socket.clone(),
        peer,
        args.pin_only,
    )?;
    let applied = match change {
        Some(change) => {
            let desired = change.configuration.clone();
            match execute(
                socket,
                entry,
                HubRpcCommand::Configure { change },
                Instant::now() + timeout,
            )
            .await
            {
                Ok(snapshot) => snapshot.applied,
                Err(yolo_hub_management_client::ManagementError::OutcomeUnknown) => {
                    let snapshot = super::read(socket, entry, Instant::now() + timeout).await?;
                    ensure!(
                        snapshot.state.configuration == desired,
                        HUB_CONFIGURATION_WRITE_FAILED
                    );
                    snapshot.applied
                }
                Err(error) => return Err(error).context(HUB_CONFIGURATION_WRITE_FAILED),
            }
        }
        None => snapshot.applied,
    };
    let (remote_receipt, route_ready) = if control && applied {
        let (receipt, ready) =
            super::control::connect(socket, args, snapshot.state.identity, &remote, timeout)
                .await?;
        (Some(receipt), ready)
    } else {
        (None, false)
    };
    let control_detail = (control && !route_ready).then(|| match remote_receipt {
        Some(GrantReceipt::Applied) => {
            "the grant was applied; the live control route is not ready yet"
        }
        Some(GrantReceipt::Unknown) => "the remote grant outcome could not be confirmed",
        Some(GrantReceipt::Pending) => "the remote grant is persisted and awaiting activation",
        Some(GrantReceipt::Legacy) => LEGACY_CONTROL_PENDING,
        Some(GrantReceipt::LocalProbeUnsupported) => LOCAL_CONTROL_PROBE_UNSUPPORTED,
        None => "the local import is awaiting activation",
    });
    if args.json {
        println!(
            "{}",
            serde_json::json!({
                "machine": peer.hub().to_string(),
                "ssh": args.target,
                "imports": !args.pin_only,
                "control": route_ready,
                "control_pending": control && !route_ready,
                "control_detail": control_detail,
                "applied": applied,
                "route_ready": route_ready,
            })
        );
    } else if route_ready {
        println!(
            "connected {} via {} with control access",
            peer.hub(),
            args.target
        );
    } else if let Some(detail) = control_detail {
        println!(
            "connected {} via {} with control access pending",
            peer.hub(),
            args.target
        );
        println!("{detail}");
        if !applied {
            println!("local configuration is persisted but not active");
        }
    } else if args.pin_only {
        println!("pinned machine {} via {}", peer.hub(), args.target);
        if !applied {
            println!("configuration is persisted but not active");
        }
    } else {
        println!(
            "observing {} via {} ({IMPORT_ONE_WAY})",
            peer.hub(),
            args.target
        );
        if !applied {
            println!("configuration is persisted but not active");
        }
    }
    Ok(())
}
