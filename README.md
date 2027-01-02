> [!WARNING]
> This repository does not include Engine DJ encryption keys, proprietary Engine DJ source code, or Engine DJ application binaries. The encryption key is extracted at run time from your own local Engine DJ installation. Test fixtures use synthetic key values.

`engine-stem-cli` helps DJs inspect Engine DJ stem containers, decrypt them to multichannel M4A, extract individual stereo parts, and repackage prepared audio. It is written in [Blood](https://github.com/anomalyco/blood) 0.0.30 and uses the [standalone Engine stem library](https://github.com/alexgorbatchev/engine-stems-blood) for containers, key recovery, decryption, and encryption, plus FFmpeg for strict local decoding.

# What It Does

- **Inspect:** Show metadata and encryption status, including JSON output.
- **Decrypt:** Convert encrypted stem containers to multichannel M4A.
- **Encrypt:** Package prepared multichannel M4A audio as Engine DJ stems.
- **Extract:** Write vocals, drums, bass, and other stereo tracks with FFmpeg.
- **Generate:** Encrypt prepared multichannel audio as Engine DJ stems (source separation is unfinished).

# How It Works

- Provide a `.stems` or prepared multichannel `.m4a` file.
- Inspect its metadata, encrypt or decrypt its audio, extract four stereo pairs, or generate a prepared container.
- Choose an output path explicitly or use the command's default filename.

# How it Really Works

- Encryption and decryption recover the key at run time from a local Engine DJ Mach-O application binary with an ARM64 slice, by evaluating its key initializer (verified against Engine DJ Desktop 5.1.0). Unknown or ambiguous layouts return an error that names the supported versions. Set `ENGINE_DJ_APP_PATH` to select a binary outside the default macOS installation paths, including when running on Linux. The key is decoded, never executed, and never printed.
- The encryption status comes from the sample sizes: an encrypted track lists only multiples of 16 bytes. A track with any other size is `Decrypted / Standard M4A` (`IsEncrypted: false` in JSON). Too few samples to tell, or one constant size that uncompressed audio can also have, is `Undetermined` (`null`), which `extract` passes to FFmpeg without decrypting.
- Extraction assigns channels 0–1 to vocals, 2–3 to drums, 4–5 to bass, and 6–7 to other. Input with fewer than eight channels is refused. It overwrites existing extracted files, but only after FFmpeg has written all four; a failed or cancelled extraction leaves them unchanged.
- Encrypted extraction creates and removes a temporary decrypted file, including with `--dry-run`; that option only skips FFmpeg execution.
- `AGENT=1` selects compact status and metadata output. Progress and results share stdout; verbose subprocess diagnostics can also appear on stderr. Failures exit with status 1, and cancellation exits with status 130.
- Conversions replace the output atomically, preserve the source and any existing output on error or cancellation, and reject an input that aliases the output. If replacing stems fails partway, the original stems are restored. Text output folds the home directory to `~`.
- `extract` runs FFmpeg strictly: audio that FFmpeg can only conceal fails instead of producing damaged stems.
- Source separation is unfinished. `generate` currently encrypts its input without separating audio or applying `--bitrate`; use `encrypt` with prepared multichannel M4A audio.

# Installation

Install Blood 0.0.30 and build the executable, or download a release archive for your platform.

```bash
# Install Blood 0.0.30 (macOS arm64 or Linux x86_64), then:
just setup
just build
```

Releases provide `engine-stem-cli` binaries for macOS arm64 and Linux x86_64 with SHA-256 checksums. Download the archive for your platform from the [latest release](https://github.com/alexgorbatchev/engine-stem-cli/releases/latest) and put the `engine-stem-cli` executable on `PATH`.

Additional commands:

```bash
engine-stem-cli skill              # print the agent skill install command
engine-stem-cli skill install DIR  # install the agent skill into DIR
engine-stem-cli completion SHELL   # print a completion script (bash, zsh, fish, elvish, powershell)
```

# Setup

- [Engine DJ Desktop](https://enginedj.com/): Required for encryption and decryption, including encrypted extraction. Default binary locations are inside `/Applications/Engine DJ.app/Contents/MacOS/`.
- [FFmpeg](https://ffmpeg.org/download.html): Required for `extract`; make `ffmpeg` available on `PATH`.

Contributor build instructions are in [AGENTS.md](AGENTS.md).

# Quick Start

```bash
engine-stem-cli info track.stems
AGENT=1 engine-stem-cli info track.stems
engine-stem-cli info track.stems --json
engine-stem-cli decrypt track.stems
engine-stem-cli encrypt track.m4a
engine-stem-cli extract track.stems -o ./stems-output
engine-stem-cli --version
```

Sample output (`--version`):

```text
v1.2.0
```

# Options & Flags

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--verbose` | — | `false` | Enable diagnostic logging |
| `--quiet` | `-q` | `false` | Suppress command status output |
| `--version` | `-v` | `false` | Print version (root command) |
| `--help` | `-h` | `false` | Show command help |

`engine-stem-cli info <file>`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--json` | — | `false` | Print metadata as JSON |

`engine-stem-cli decrypt <input.stems> [output.m4a]` and `engine-stem-cli encrypt <input.m4a> [output.stems]`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--output <path>` | `-o` | `""` | Override positional output; otherwise replace the recognized input extension or append the output extension |
| `--force` | `-f` | `false` | Overwrite output |

`engine-stem-cli extract <file> [output-dir]`

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--output-dir <path>` | `-o` | `""` | Override positional directory; otherwise `<input-basename>-stems` in the working directory |
| `--format <format>` | — | `wav` | Write `wav` or `m4a` tracks |
| `--dry-run` | — | `false` | Print FFmpeg invocation after input inspection and any decryption |

`engine-stem-cli generate <input-track> [output.stems]` (unfinished separation)

| Flag | Short | Default | Description |
| :--- | :--- | :--- | :--- |
| `--output <path>` | `-o` | `""` | Override positional output; otherwise replace input extension with `.stems` |
| `--model <path>` | `-m` | `""` | Open ONNX model; inference is unfinished |
| `--bitrate <rate>` | `-b` | `640k` | Accepted but not applied |
| `--force` | `-f` | `false` | Overwrite output |
| `--dry-run` | — | `false` | Print intended pipeline without execution |

# License

[MIT License](LICENSE), copyright 2026 Alex Gorbatchev.
