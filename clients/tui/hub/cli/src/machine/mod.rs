mod consumers;
mod control;
mod grant;
mod import;
mod legacy;
mod list;
mod pin;
mod remote;
mod remove;

use crate::constants::*;
use anyhow::{Context, Result};
use std::path::Path;
use tokio::time::Instant;
use yolo_hub_identity::HubId;
use yolo_hub_management_client::execute;
use yolo_hub_management_protocol::ConfigurationSnapshot;
use yolo_hub_rpc_protocol::Command as HubRpcCommand;

pub(crate) use consumers::consumers;
pub(crate) use grant::grant;
pub(crate) use import::{connect, observe as import};
pub(crate) use list::list;
pub(crate) use pin::pin;
pub(crate) use remove::run as remove;

pub(super) async fn read(
    socket: &Path,
    entry: HubId,
    deadline: Instant,
) -> Result<ConfigurationSnapshot> {
    execute(socket, entry, HubRpcCommand::GetConfiguration {}, deadline)
        .await
        .context(HUB_CONFIGURATION_READ_FAILED)
}
