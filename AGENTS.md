---
created_on: 2026-10-14 16:19
last_modified: 2026-11-30 00:00
status: current
---

# engine-stem-cli (Rust)

This Git repository contains a Cargo workspace with the `engine-stem-cli` binary and the internal `crates/engine-stems` library. The last Go revision is preserved on the `go-legacy` branch.

## Development

- Prepare development dependencies: `just setup`; the extraction tests also need FFmpeg on `PATH`.
- Build the distributable executable: `just build` (outputs `bin/engine-stem-cli`).
- Run locally: `just run <args>` or `just run-ai <args>`.
- Format: `just fmt`.
- Run behavioral tests: `just test`.
- Run formatting, strict Clippy, and at least 90% line coverage: `just check`.
- CI (`.github/workflows/ci.yml`) runs `just check` on Linux with FFmpeg for pull requests and pushes to `main`; it is exposed through `workflow_call` for the release workflow.
- Keep evidence under `.tmp/`; use FFmpeg-generated audio, the synthetic Mach-O fixture, and isolated subprocess fixtures.
- Read CLI, documentation, and skill guidance before changing their corresponding interfaces.

## Architecture

- `src/lib.rs`: the native Clap command tree, dispatch, and typed exit classification.
- `src/commands.rs`: per-command handlers for `info`, `decrypt`, `encrypt`, `extract`, and `generate`, including the FFmpeg subprocess and its cancellation.
- `src/output.rs`: dual human/agent status lines and the metadata table.
- `src/model.rs`: ONNX Runtime session open through the dynamically loaded library; inference is unfinished.
- `crates/engine-stems`: the internal library. `key.rs` extracts the AES key from an Engine DJ ARM64 Mach-O binary; `crypto.rs` holds the AES-128-ECB cipher; `inspect.rs` summarizes a container; `container.rs` rewrites the first track's samples with native MP4 editing; `lib.rs` adds atomic file publication and progress events; `testfixture.rs` builds the synthetic Mach-O and container used by tests.

## Contracts

- Extract the Engine DJ key at run time from a local Mach-O binary, honoring `ENGINE_DJ_APP_PATH`. Never hardcode the key or store bytes from which it can be recovered; tests use synthetic keys and a synthetic Mach-O fixture. Never print the key.
- Keep `skills/engine-stem-cli/SKILL.md` synchronized in the same change as commands, arguments, flags, defaults, environment, output, or side effects. The documentation test compares it against the live Clap tree.
- Print returned runtime errors exactly once from the entry boundary; use typed exit classification (0 success, 1 failure, 130 cancellation). Parse errors include usage; runtime errors omit it. Fold home paths in displayed text and diagnostics.
- Keep conversion in `crates/engine-stems`. Preserve its typed cancellation, atomic same-directory publication, source-alias rejection, and strict AES/PKCS#7 validation rather than silently passing malformed ciphertext through.
- Use the output directory exactly as specified. Preserve the source and any existing output when optional work fails; `extract` overwrites existing stem files by design.
- Match the Go implementation's observable behavior unless a deviation is a documented fix. Signal cancellation, timeouts, and dropped runs must end the FFmpeg process group.
- Keep Rust artifacts in ignored `bin/`; never commit them.

## Boundaries

- For executable behavior changes, add or update meaningful behavioral tests and apply the coverage scope and metrics in the `programming` skill. Temporarily disable the behavior to prove the test fails, then restore it.
- Persist standing instructions only, updating rules in place; keep progress and task history outside this file.
- Publish releases, tags, packages, and deployments only with explicit user authorization.
