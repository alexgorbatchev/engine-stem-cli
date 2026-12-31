---
name: engine-stem-cli
description: Use when inspecting, decrypting, encrypting, or extracting Engine DJ stem containers with the engine-stem-cli tool.
author: alexgorbatchev
metadata:
  created_on: 2026-11-30 00:00
  last_modified: 2026-12-30 00:00
  status: current
---

Use `AGENT=1 engine-stem-cli` (`AGENT` = `1`, `true`, or `yes`) for compact output.

```sh
AGENT=1 engine-stem-cli info track.stems --json
AGENT=1 engine-stem-cli decrypt track.stems track.m4a
AGENT=1 engine-stem-cli encrypt track.m4a track.stems
AGENT=1 engine-stem-cli extract track.stems -o ./stems-output
```

## Encryption key

`encrypt`, `decrypt`, and `extract` of encrypted input read the AES key at run time from a local Engine DJ binary with an ARM64 Mach-O slice; no key is bundled, and a missing or unsupported binary exits 1. The default location is inside `/Applications/Engine DJ.app/Contents/MacOS/`; set `ENGINE_DJ_APP_PATH` to a binary elsewhere, including on Linux or Intel macOS.

## Commands and flags

- `engine-stem-cli info <file>` prints size, `mdat`/`moov` offsets, sample and chunk counts, encryption status, and channel layout. `--json` (bool, default false) prints an object with `FileSize`, `MdatOffset`, `MdatSize`, `MoovOffset`, `MoovSize`, `SampleCount`, `ChunkCount`, `IsEncrypted`, `ChannelCount`, `SampleRate`. Sample sizes decide the status: `Decrypted / Standard M4A` (`IsEncrypted: false`) has a sample that is not whole 16-byte blocks, `Encrypted (Engine DJ Stems)` (`true`) does not, and `Undetermined` (`null`) has too few samples or a constant size that cannot tell.
- `engine-stem-cli decrypt <input.stems> [output.m4a]` and `engine-stem-cli encrypt <input.m4a> [output.stems]` convert every first-track sample; the output defaults to the input name with the new extension.
- `engine-stem-cli extract <file> [output-dir]` splits the 8 channels with FFmpeg into stereo stems: channels 0–1 vocals, 2–3 drums, 4–5 bass, 6–7 other. Input with fewer than 8 channels is refused with exit 1. The directory defaults to `<input-basename>-stems`; existing stem files are overwritten only when extraction succeeds. Input with an `Encrypted` status is decrypted through a temporary file, even under `--dry-run`; other input goes to FFmpeg as it is.
- `engine-stem-cli generate <input-track> [output.stems]` does not separate sources: it only encrypts prepared multichannel audio, the same as `encrypt`, and ignores `--bitrate`.
- `--output` / `-o` (path, default "") overrides the positional output of decrypt, encrypt, and generate; `--output-dir` / `-o` (path, default "") does so for extract. `--force` / `-f` (bool, default false) lets decrypt, encrypt, and generate overwrite an existing output.
- `--format` (string, default `wav`) selects `wav` or `m4a` stems for extract. `--dry-run` (bool, default false) makes extract and generate print the plan without running FFmpeg or writing output.
- `--model` / `-m` (path, default "") opens an ONNX model for generate; inference is unfinished. `--bitrate` / `-b` (string, default `640k`) is accepted but not applied.
- Global: `--verbose` (bool, default false) logs diagnostics; `--quiet` / `-q` (bool, default false) suppresses status output; `--version` / `-v` (bool, default false) prints the version, such as `v1.1.0`.

## Output and outcomes

Conversions print `INFO:`/`OK:` lines in agent mode and `[INFO]`/`[OK]` in human mode. Errors print once on stderr as `ERR:` (agent) or `[ERROR]` (human); parse errors include usage, runtime errors do not. Exit 0 success, 1 invalid usage or failure, 130 cancelled (Ctrl+C, which `extract` forwards to FFmpeg). Conversions write the output atomically, keep the source and any existing output on failure or cancellation, and reject an output path that aliases the input.

## Generated commands

`engine-stem-cli help [COMMAND]...` prints root help or a command path's help; `--help` / `-h` is a bool, default false, on every command. `engine-stem-cli completion <shell>` prints a completion script. `engine-stem-cli skill` prints the install command and skill URL; `engine-stem-cli skill install <dir>` installs the skill with Git, creating missing parents and refusing an existing `<dir>/engine-stem-cli`.

## Contributing fixes

When you verify a bug in this tool or a mismatch between this skill and the tool, fix it in
<https://github.com/alexgorbatchev/engine-stem-cli> with a regression test that fails without the fix, and open a
pull request. Use a minimal sanitized reproduction; keep raw logs, transcripts, credentials, private
endpoints and caller data out of the pull request.
