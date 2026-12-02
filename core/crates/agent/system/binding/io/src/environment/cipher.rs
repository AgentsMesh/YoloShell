use anyhow::{Context, Result, ensure};
use ring::{
    aead::{self, Aad, LessSafeKey, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use std::path::Path;
use yolo_paths::namespace_lease::NamespaceLease;
use zeroize::Zeroizing;

const KEY_FILE: &str = "agent-environment-key.json";
const KEY_BYTES: usize = 32;
const INVALID: &str = "session environment authentication failed";

fn key(ns: &NamespaceLease, home: &Path, create: bool) -> Result<LessSafeKey> {
    let path = home.join(KEY_FILE);
    if create && ns.file_is_missing(&path)? {
        let mut generated = Zeroizing::new([0u8; KEY_BYTES]);
        SystemRandom::new()
            .fill(&mut *generated)
            .map_err(|_| anyhow::anyhow!(INVALID))?;
        if let Err(error) =
            ns.write_json_expected_with_commit_fence(&path, None, &*generated, || ns.verify())
        {
            if ns.file_is_missing(&path)? {
                return Err(error);
            }
        }
    }
    let raw = Zeroizing::new(ns.read_json::<[u8; KEY_BYTES]>(&path)?);
    Ok(LessSafeKey::new(
        UnboundKey::new(&aead::CHACHA20_POLY1305, &*raw).map_err(|_| anyhow::anyhow!(INVALID))?,
    ))
}

pub(super) fn seal(
    ns: &NamespaceLease,
    home: &Path,
    scope: &[u8],
    clear: &[u8],
) -> Result<Vec<u8>> {
    let key = key(ns, home, true)?;
    let mut nonce = [0; aead::NONCE_LEN];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| anyhow::anyhow!(INVALID))?;
    let mut output = clear.to_vec();
    key.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(scope),
        &mut output,
    )
    .map_err(|_| anyhow::anyhow!(INVALID))?;
    output.extend_from_slice(&nonce);
    Ok(output)
}

pub(super) fn open(
    ns: &NamespaceLease,
    home: &Path,
    scope: &[u8],
    sealed: Vec<u8>,
) -> Result<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(sealed);
    let end = bytes.len().checked_sub(aead::NONCE_LEN).context(INVALID)?;
    let nonce =
        Nonce::try_assume_unique_for_key(&bytes[end..]).map_err(|_| anyhow::anyhow!(INVALID))?;
    let length = key(ns, home, false)?
        .open_in_place(nonce, Aad::from(scope), &mut bytes[..end])
        .map_err(|_| anyhow::anyhow!(INVALID))?
        .len();
    bytes.truncate(length);
    ensure!(bytes.is_empty() || bytes.last() == Some(&0), INVALID);
    Ok(bytes)
}
