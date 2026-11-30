use crate::key::{self, KEY_LEN};
use aes::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyInit, block_padding::Pkcs7};
use anyhow::{Context, Result, anyhow};
use std::path::{Path, PathBuf};

/// Selects an Engine DJ binary outside the default installation paths.
pub const APP_PATH_VARIABLE: &str = "ENGINE_DJ_APP_PATH";

const INSTALLED_BINARIES: [&str; 2] = [
    "/Applications/Engine DJ.app/Contents/MacOS/OfflineAnalyzer",
    "/Applications/Engine DJ.app/Contents/MacOS/Engine DJ",
];

/// AES-128-ECB with PKCS#7 padding for each sample. Holds the key without
/// exposing or formatting it.
pub struct Cipher {
    key: [u8; KEY_LEN],
}

impl Cipher {
    /// Reads the key from the local Engine DJ installation.
    pub fn from_installation() -> Result<Self> {
        let selected = std::env::var_os(APP_PATH_VARIABLE).filter(|path| !path.is_empty());
        Self::from_candidates(
            selected.map(PathBuf::from).as_deref(),
            &INSTALLED_BINARIES.map(Path::new),
        )
    }

    /// Uses the first binary that supplies a key, starting with `selected`.
    pub fn from_candidates(selected: Option<&Path>, installed: &[&Path]) -> Result<Self> {
        let failure = match selected.map(Self::from_binary) {
            Some(Ok(cipher)) => return Ok(cipher),
            Some(Err(error)) => format!(" ({APP_PATH_VARIABLE}: {error:#})"),
            None => String::new(),
        };
        installed
            .iter()
            .find_map(|path| Self::from_binary(path).ok())
            .ok_or_else(|| {
                anyhow!(
                    "Engine DJ Desktop installation not found: please install Engine DJ Desktop or set {APP_PATH_VARIABLE}{failure}"
                )
            })
    }

    fn from_binary(path: &Path) -> Result<Self> {
        let data = std::fs::read(path).with_context(|| format!("reading binary {path:?}"))?;
        Self::from_binary_data(&data).with_context(|| format!("extracting key from {path:?}"))
    }

    /// Extracts the key from the contents of an Engine DJ Mach-O binary.
    pub fn from_binary_data(data: &[u8]) -> Result<Self> {
        Ok(Self {
            key: key::extract(data)?,
        })
    }

    pub fn encrypt_sample(&self, sample: &[u8]) -> Vec<u8> {
        ecb::Encryptor::<aes::Aes128>::new(&self.key.into()).encrypt_padded_vec::<Pkcs7>(sample)
    }

    /// Malformed ciphertext or padding is an error, never silently passed through.
    pub fn decrypt_sample(&self, sample: &[u8]) -> Result<Vec<u8>> {
        ecb::Decryptor::<aes::Aes128>::new(&self.key.into())
            .decrypt_padded_vec::<Pkcs7>(sample)
            .map_err(|_| anyhow!("sample has invalid AES block length or PKCS#7 padding"))
    }
}
