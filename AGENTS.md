---
created_on: 2026-10-14 16:19
last_modified: 2026-12-31 00:00
status: current
---

# engine-stem-cli (Blood)

This Git repository contains the `engine-stem-cli` command-line tool, written in Blood 0.0.28. Container parsing, key recovery, decryption, and encryption live in the standalone [engine-stems-blood](https://github.com/alexgorbatchev/engine-stems-blood) package; argument parsing, command-tree help, and agent mode come from [cli-command-kit-blood](https://github.com/alexgorbatchev/cli-command-kit-blood). The last Go revision is preserved on the `go-legacy` branch.

## Development

- Prepare development dependencies: `just setup`; the extraction tests also need FFmpeg on `PATH`.
- Build the distributable executable: `just build` (outputs `bin/engine-stem-cli`).
- Run locally: `just run <args>`.
- Run unit and integration tests: `just test`.
- Run typing, lint, and the full test suite: `just check`.
- CI (`.github/workflows/ci.yml`) runs `just check` on Linux x86_64 and macOS arm64 with FFmpeg for pull requests and pushes to `main`; it is exposed through `workflow_call` for the release workflow.
- The integration tests also use ffprobe, jq, OpenSSL, ripgrep, Python 3, and Clang.
- Keep scratch under `.tmp/`; use FFmpeg-generated audio, synthetic key binaries, and isolated subprocess fixtures.
- Read CLI, documentation (`README.md`), and skill (`skills/engine-stem-cli/SKILL.md`) guidance before changing their corresponding interfaces.

## Architecture

- `main.blood`: argument parsing through the command kit, dispatch, and typed exit classification.
- `interface.blood`: the command tree, help, and completions declaration.
- `convert.blood`: shared `decrypt` and `encrypt` handling, including the FFmpeg-free atomic rewrite.
- `extract.blood`: stem extraction through FFmpeg with cancellation and rollback.
- `generate.blood`: the unfinished `generate` command (encrypts prepared audio without separation).
- `model.blood`: ONNX Runtime session opened through a dynamically loaded `onnxruntime` shared library.
- `completions.blood`: shell completion scripts for bash, elvish, fish, PowerShell, and zsh.
- `cli_tests.blood`: the standalone unit tests.
- `package.blood` / `package.lock`: the Blood package manifest and its locked dependency commits; `engine_stems_blood` owns containers, key recovery, and crypto, `cli_command_kit` owns the command tree and agent formatting.

## Contracts

- Extract the Engine DJ key at run time from a local Mach-O binary, honoring `ENGINE_DJ_APP_PATH`. Never hardcode the key or store bytes from which it can be recovered; tests use synthetic keys and a synthetic fixture. Never print the key; the binary is decoded, never executed.
- Keep `skills/engine-stem-cli/SKILL.md` synchronized in the same change as commands, arguments, flags, defaults, environment, output, or side effects.
- Print returned runtime errors exactly once from the entry boundary; use typed exit classification (0 success, 1 failure, 130 cancellation). Parse errors include usage; runtime errors omit it. Fold home paths in displayed text and diagnostics.
- Preserve typed cancellation, atomic same-directory publication, source-alias rejection, and strict AES/PKCS#7 validation rather than silently passing malformed ciphertext through.
- Use the output directory exactly as specified. Preserve the source and any existing output when optional work fails; `extract` overwrites existing stem files by design.
- Match the released v1.2.0 CLI's observable behavior unless a deviation is a documented fix. Signal cancellation, timeouts, and dropped runs must end the FFmpeg process group.
- Keep Blood artifacts in ignored `.blood/` and built binaries in ignored `bin/`; never commit them.

## Boundaries

- For executable behavior changes, add or update meaningful behavioral tests under `cli_tests.blood` or the CLI integration suites. Temporarily disable the behavior to prove the test fails, then restore it.
- Persist standing instructions only, updating rules in place; keep progress and task history outside this file.
- Publish releases, tags, packages, and deployments only with explicit user authorization.
