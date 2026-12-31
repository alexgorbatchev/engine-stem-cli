---
created_on: 2026-10-14 16:19
last_modified: 2026-11-30 00:00
status: current
---

# Native CLI dependencies

The internal `crates/engine-stems` package owns format conversion and runtime key extraction; consult its [dependency provenance](crates/engine-stems/DEPENDENCIES.md). `cli-command-kit` supplies native Clap argument parsing, command-tree help, agent alerts, path folding, shell completion, and local skill installation. `comfy-table` renders the human metadata table. `serde_json` writes machine results. `ort` opens an ONNX Runtime session through a dynamically loaded `onnxruntime` shared library (`load-dynamic`), so builds do not link the runtime; source separation remains unfinished. `which` locates FFmpeg, `same-file` keeps `extract` from replacing its input, `signal-hook` registers SIGINT and SIGTERM into the shared cancellation flag, `tempfile` backs temporary decrypted files, and `anyhow` preserves typed causes.

Runtime dependencies carry MIT, Apache-2.0, or compatible licensing as recorded in their manifests; resolved versions are locked in `Cargo.lock`. Behavioral tests use real FFmpeg, the synthetic Mach-O fixture from `engine-stems`, `mp4-atom`, and Linux `rustix` FIFO and signal APIs.

Release archives are published from GitHub Releases as `engine-stem-cli_vX.Y.Z_<os>_<arch>.tar.gz` (and `.zip` on Windows) with `checksums.txt`.
