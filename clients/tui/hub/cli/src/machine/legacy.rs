use super::remote::{GrantReceipt, remote_command, ssh};
use crate::{AddMachine, constants::*, output::key_text};
use anyhow::{Context, Result, ensure};
use yolo_hub_delegation::PeerIdentity;
use yolo_hub_federation_settings::ExportPolicy;
use yolo_hub_identity::HubId;
use yolo_hub_routing::Rights;

/// Released providers expose explicit policies through a read-only listing.
pub(super) async fn grant_status(
    args: &AddMachine,
    provider: HubId,
    consumer: PeerIdentity,
) -> Result<GrantReceipt> {
    let command = remote_command(&args.remote_yolo, "machine list --json");
    match ssh(&args.target, command).await {
        Ok(output) if output.status.success() => inspect(&output.stdout, provider, consumer),
        _ => Ok(GrantReceipt::Legacy),
    }
}

fn inspect(document: &[u8], provider: HubId, consumer: PeerIdentity) -> Result<GrantReceipt> {
    let listing: serde_json::Value =
        serde_json::from_slice(document).context(MACHINE_REMOTE_GRANT_FAILED)?;
    let machines = listing["machines"]
        .as_array()
        .context(MACHINE_REMOTE_GRANT_FAILED)?;
    let Some(peer) = machines
        .iter()
        .find(|peer| peer["hub"] == consumer.hub().to_string())
    else {
        return Ok(GrantReceipt::Legacy);
    };
    ensure!(
        peer[PUBLIC_KEY_FIELD] == key_text(consumer),
        MACHINE_IDENTITY_CHANGED
    );
    let exports = peer["exports"]
        .as_array()
        .context(MACHINE_REMOTE_GRANT_FAILED)?;
    let Some(export) = exports
        .iter()
        .find(|export| export["origin"] == provider.to_string())
    else {
        return Ok(GrantReceipt::Legacy);
    };
    let policy: ExportPolicy =
        serde_json::from_value(export.clone()).context(MACHINE_REMOTE_GRANT_FAILED)?;
    if !policy.rights.allows(&Rights::machine_control()) {
        ensure!(policy.remaining_reexports == 0, DELEGATED_CONTROL_CONFLICT);
        return Ok(GrantReceipt::Legacy);
    }
    Ok(
        if listing["applied"]
            .as_bool()
            .context(MACHINE_REMOTE_GRANT_FAILED)?
        {
            GrantReceipt::Applied
        } else {
            GrantReceipt::Pending
        },
    )
}
