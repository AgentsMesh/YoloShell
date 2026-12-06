use super::{
    legacy,
    remote::{GrantReceipt, RemoteIdentity, grant_remote},
};
use crate::{AddMachine, constants::*};
use anyhow::{Context, Result};
use std::{path::Path, time::Duration};
use tokio::time::Instant;
use yolo_hub_delegation::PeerIdentity;
use yolo_hub_management_client::{ManagementError, direct_control_route};

pub(super) async fn connect(
    socket: &Path,
    args: &AddMachine,
    consumer: PeerIdentity,
    provider: &RemoteIdentity,
    timeout: Duration,
) -> Result<(GrantReceipt, bool)> {
    let route = |deadline| direct_control_route(socket, consumer.hub(), provider.hub, deadline);
    let observed = route(Instant::now() + timeout).await;
    if observed == Ok(true) {
        return Ok((GrantReceipt::Applied, true));
    }
    let receipt = if provider.additive_control_grant {
        grant_remote(&args.target, &args.remote_yolo, provider.hub, consumer)
            .await
            .context(MACHINE_REMOTE_GRANT_FAILED)?
    } else {
        legacy::grant_status(args, provider.hub, consumer).await?
    };
    if matches!(receipt, GrantReceipt::Pending | GrantReceipt::Unknown) {
        return Ok((receipt, false));
    }
    if observed == Err(ManagementError::Unsupported) {
        return Ok((GrantReceipt::LocalProbeUnsupported, false));
    }
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if route(deadline).await == Ok(true) {
            return Ok((receipt, true));
        }
        tokio::time::sleep_until((Instant::now() + ROUTE_POLL_INTERVAL).min(deadline)).await;
    }
    Ok((receipt, false))
}
