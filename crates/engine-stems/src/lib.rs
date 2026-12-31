//! Per-sample Engine DJ encryption with native MP4 editing and atomic files.
mod container;
mod crypto;
mod inspect;
mod key;
#[doc(hidden)]
pub mod testfixture;

use anyhow::{Context, Result, ensure};
pub use container::{Converted, Event, Operation, Stats, transform};
pub use crypto::{APP_PATH_VARIABLE, Cipher};
pub use inspect::{Encryption, Metadata, inspect};
use std::{
    io::Write,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Conversion stopped before publishing the destination.
#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("conversion cancelled")
    }
}

impl std::error::Error for Cancelled {}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(Cancelled.into());
    }
    Ok(())
}

/// Converts `input` and replaces `output` on success. The cipher is requested
/// only after the container is accepted. Cancellation before publication leaves
/// the destination unchanged.
pub fn transform_file(
    input: &Path,
    output: &Path,
    operation: Operation,
    cipher: &mut dyn FnMut() -> Result<Cipher>,
    observe: &mut dyn FnMut(Event) -> Result<()>,
    cancel: &AtomicBool,
) -> Result<Stats> {
    check_cancel(cancel)?;
    let replaced = output.metadata().ok();
    if replaced.is_some() {
        ensure!(
            !same_file::is_same_file(input, output)?,
            "input and output refer to the same file"
        );
    }
    let data = std::fs::read(input).with_context(|| format!("reading input {input:?}"))?;
    observe(Event::Read { bytes: data.len() })?;
    let result = transform(&data, operation, cipher, observe, cancel)?;

    // Replace what a symbolic link names, not the link.
    let destination = match &replaced {
        Some(_) => std::fs::canonicalize(output).context("resolving output file")?,
        None => output.to_owned(),
    };
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    let new_file = std::os::unix::fs::PermissionsExt::from_mode(0o644);
    #[cfg(unix)]
    builder.permissions(new_file);
    let mut temporary = builder
        .tempfile_in(parent)
        .context("creating output file")?;
    #[cfg(unix)]
    if let Some(replaced) = &replaced {
        temporary
            .as_file()
            .set_permissions(replaced.permissions())
            .context("setting output file permissions")?;
    }
    temporary
        .write_all(&result.bytes)
        .context("writing output file")?;
    temporary
        .as_file()
        .sync_all()
        .context("syncing output file")?;
    check_cancel(cancel)?;
    temporary
        .persist(&destination)
        .map_err(|error| error.error)
        .context("publishing output file")?;
    observe(Event::Wrote {
        bytes: result.bytes.len(),
    })?;
    Ok(result.stats)
}
