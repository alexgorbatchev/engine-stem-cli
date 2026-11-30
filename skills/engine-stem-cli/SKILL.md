---
name: engine-stem-cli
description: Use when inspecting, decrypting, encrypting, or extracting Engine DJ stem containers with the engine-stem-cli tool.
author: alexgorbatchev
metadata:
  created_on: 2026-11-30 00:00
  last_modified: 2026-11-30 00:00
  status: current
---

Use `AGENT=1 engine-stem-cli` for compact status and metadata output. Encryption and decryption read the AES key at run time from a local Engine DJ Mach-O binary; no key is bundled.

```sh
AGENT=1 engine-stem-cli info track.stems
AGENT=1 engine-stem-cli decrypt track.stems track.m4a
AGENT=1 engine-stem-cli encrypt track.m4a track.stems
AGENT=1 engine-stem-cli extract track.stems -o ./stems-output
```

## Runtime key extraction

- Encryption and decryption extract the key from a local Engine DJ application binary with an ARM64 Mach-O slice. Unsupported binaries return an error; no key bytes are stored in this tool.
- Default binary locations are inside `/Applications/Engine DJ.app/Contents/MacOS/`. Set `ENGINE_DJ_APP_PATH` to select a binary elsewhere, including on Linux or Intel macOS.

## Skill installation and shell completion

- `engine-stem-cli skill` prints the Skills CLI install command and the skill URL. `engine-stem-cli skill install <dir>` installs the skill into a target directory with Git, creating missing parents and refusing an existing `<dir>/engine-stem-cli`.
- `engine-stem-cli completion <shell>` writes a completion script to stdout for `bash`, `elvish`, `fish`, `powershell`, or `zsh`.
- `engine-stem-cli help [COMMAND]...` shows help for any command, including `engine-stem-cli help skill install`.

## Commands

| Command | Arguments and behavior |
| :--- | :--- |
| `engine-stem-cli` | Prints help when called without arguments. |
| `engine-stem-cli info <file>` | Prints file size, `mdat`/`moov` offsets, sample and chunk counts, encryption status, and channel layout. `--json` prints the same data as a JSON object. |
| `engine-stem-cli decrypt <input.stems> [output.m4a]` | Decrypts every first-track sample to standard audio. Defaults the output to the input name with `.m4a`. |
| `engine-stem-cli encrypt <input.m4a> [output.stems]` | Encrypts every first-track sample into an Engine DJ container. Defaults the output to the input name with `.stems`. |
| `engine-stem-cli extract <file> [output-dir]` | Decrypts when needed and splits the 8 channels into four stereo files (vocals, drums, bass, other) with FFmpeg. |
| `engine-stem-cli generate <input-track> [output.stems]` | Packages prepared multichannel audio into a stems container. Source separation is unfinished. |
| `engine-stem-cli skill` | Prints skill installation instructions and the skill URL. |
| `engine-stem-cli help [COMMAND]...` | Shows help for the selected command, including `engine-stem-cli help info`, `engine-stem-cli help decrypt`, `engine-stem-cli help encrypt`, `engine-stem-cli help extract`, `engine-stem-cli help generate`, `engine-stem-cli help skill`, `engine-stem-cli help completion`, and `engine-stem-cli help help`. |

| Flag | Type | Scope | Default | Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `--version`, `-v` | bool | root, exclusive | `false` | Prints the version (for example `v1.1.0`) and a newline. |
| `--verbose` | bool | global | `false` | Prints diagnostic logging during conversion. |
| `--quiet`, `-q` | bool | global | `false` | Suppresses status output. |
| `--help`, `-h` | bool | every command | `false` | Shows help without acting. |
| `--json` | bool | `info` | `false` | Prints metadata as JSON. |
| `--output`, `-o` | path | `decrypt`, `encrypt`, `generate` | `""` | Overrides the positional output path. |
| `--force`, `-f` | bool | `decrypt`, `encrypt`, `generate` | `false` | Overwrites an existing output file. |
| `--output-dir`, `-o` | path | `extract` | `""` | Overrides the positional output directory; otherwise `<input-basename>-stems`. |
| `--format` | string | `extract` | `wav` | Writes `wav` or `m4a` stems. |
| `--dry-run` | bool | `extract`, `generate` | `false` | Prints the planned work without running FFmpeg or writing output. |
| `--model`, `-m` | path | `generate` | `""` | Opens an ONNX model; inference is unfinished. |
| `--bitrate`, `-b` | string | `generate` | `640k` | Accepted but not applied. |

## Output and outcomes

In agent mode, `info` prints `key:value` lines and `info --json` prints a JSON object with `FileSize`, `MdatOffset`, `MdatSize`, `MoovOffset`, `MoovSize`, `SampleCount`, `ChunkCount`, `IsEncrypted`, `ChannelCount`, and `SampleRate`. Conversions print `INFO:`/`OK:` status lines in agent mode and `[INFO]`/`[OK]` in human mode. Errors print once on stderr as `ERR:` (agent) or `[ERROR]` (human); runtime errors omit usage, parse errors include it. Human output folds the home directory to `~`.

Exit `0` means success; exit `1` means invalid usage, a conversion failure, or a missing Engine DJ installation; exit `130` means cancellation. Conversions replace the output atomically, preserve the source and any existing output on error or cancellation, and reject an input that aliases the output. `extract` overwrites existing stem files, decrypts encrypted input through a temporary file (including under `--dry-run`), and assigns channels 0–1 to vocals, 2–3 to drums, 4–5 to bass, and 6–7 to other.

Source separation is unfinished: `generate` encrypts its input without separating audio or applying `--bitrate`; use `encrypt` with prepared multichannel audio. Ctrl+C requests cancellation; conversion checks it between samples and before publishing the output, and `extract` forwards it to FFmpeg.

`AGENT` accepts `1`, `true`, or `yes` for agent mode; unset or other values select human output. Every agent-mode help screen begins with an alert directing agents to read `AGENT=1 engine-stem-cli skill` first.
