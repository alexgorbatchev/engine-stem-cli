use anyhow::{Context, Result};
use std::path::Path;

/// Found through the platform's shared library search path.
const RUNTIME_LIBRARY: &str = if cfg!(windows) {
    "onnxruntime.dll"
} else {
    "onnxruntime.so"
};

/// Opens and closes a model with ONNX Runtime. Inference is not implemented.
pub fn check(model: &Path) -> Result<()> {
    let environment = ort::init_from(RUNTIME_LIBRARY)
        .map_err(|error| anyhow::anyhow!("{error}"))
        .and_then(|environment| Ok(environment.build()?))
        .context("initializing ONNX runtime environment")?;
    ort::session::Session::builder(&environment)
        .map_err(|error| anyhow::anyhow!("{error}"))
        .and_then(|mut builder| Ok(builder.commit_from_file(model)?))
        .with_context(|| format!("creating ONNX session for {model:?}"))?;
    Ok(())
}
