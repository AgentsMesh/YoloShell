use super::*;
use crate::is_missing;
/// Bind only the opaque snapshot supplied by the launch of this admitted provider.
pub fn bind_launch(
    namespace: &NamespaceLease,
    binding_pathname: &Path,
    epoch: Uuid,
    kind: &str,
    session: &str,
    process: &yolo_agent_contract::ObservedProcess,
    verify: impl FnMut() -> Result<()>,
) -> Result<()> {
    let dir = binding_pathname.parent().context(INVALID)?.join(DIRECTORY);
    let id = process
        .environment
        .as_ref()
        .and_then(|vars| vars.get(LAUNCH_ID))
        .and_then(|marker| Uuid::parse_str(marker).ok());
    let id = match id {
        Some(id) => match namespace.file_is_missing(&dir.join(blob_name(kind, id))) {
            Ok(false) => Some(id),
            Ok(true) => None,
            Err(e) if is_missing(&e) => None,
            Err(e) => return Err(e),
        },
        None => None,
    };
    let path = binding_path(&dir, epoch, kind, session)?;
    let previous = match namespace.read_json_with_identity::<Option<Uuid>>(&path) {
        Ok((current, _)) if current == id => return Ok(()),
        Ok((_, identity)) => Some(identity),
        Err(error) if is_missing(&error) && id.is_none() => return Ok(()),
        Err(error) if is_missing(&error) => None,
        Err(error) => return Err(error),
    };
    namespace.write_json_expected_with_commit_fence(&path, previous, &id, verify)?;
    Ok(())
}

fn binding_path(directory: &Path, epoch: Uuid, kind: &str, session: &str) -> Result<PathBuf> {
    let identity = serde_json::to_vec(&(epoch, kind, session))?;
    Ok(directory.join(format!("binding-{}", yolo_crypto::sha256_hex(&identity))))
}

pub fn bound_id(
    namespace: &NamespaceLease,
    paths: &Paths,
    binding: &yolo_agent_contract::AgentBinding,
    epoch: Uuid,
) -> Result<Option<Uuid>> {
    let directory = paths.session_dir(binding.terminal_id).join(DIRECTORY);
    let path = binding_path(
        &directory,
        epoch,
        binding.kind.as_str(),
        &binding.provider_session_id,
    )?;
    match namespace.read_json(&path) {
        Ok(id) => Ok(id),
        Err(e) if is_missing(&e) => Ok(None),
        Err(e) => Err(e),
    }
}
