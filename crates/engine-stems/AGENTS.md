---
created_on: 2026-10-14 16:19
last_modified: 2026-12-30 00:00
status: current
---

# engine-stems

Synchronous first-track MP4 sample conversion and runtime key extraction for Engine DJ utilities. This internal workspace package belongs to `engine-stem-cli`; inherit `../../AGENTS.md` and run local recipes from this package directory.

## Commands

- Check: `just check`.
- Build the library: `just build`.
- Explicit local reference round trip: `ENGINE_STEMS_REFERENCE=/absolute/input.mp4 ENGINE_STEMS_EVIDENCE=.tmp/native-reference cargo test --test stems native_reference -- --ignored --nocapture`.

## Key extraction

- Read the AES key at run time from a local Engine DJ ARM64 Mach-O binary; decode the binary, never execute it. The extractor evaluates the stack-constructed key initializer (XOR or subtract byte deobfuscation) that Engine DJ reaches through its `av_aes_init` import, verified against Engine DJ Desktop 5.1.0, where the key is a `std::string` global filled by a static constructor and read through the libc++ small-string check. Evaluate the initializer rather than hardcoding offsets, keep work bounded on arbitrary input, and fail closed on unknown or ambiguous layouts. Error messages name the supported versions and layouts.
- Honor `ENGINE_DJ_APP_PATH`, then the default macOS installation paths. Never hardcode the key or embed bytes from which it can be recovered; `testfixture.rs` builds synthetic Mach-O binaries for both layouts carrying a caller-chosen synthetic key. Never return or format the key bytes for display.

## Format contracts

- Use native AES/ECB padding, the MP4 parser, atom codecs, and the editor APIs. Reject invalid padding rather than returning garbage or silently passing ciphertext through.
- Preserve gaps and unselected tracks. Replacing a media box requires relocating every track's chunk offsets, including offsets inside that replacement; keep the two-stage layout and equal-width offset replacement.
- Revalidate the final sample tables. Reject unsupported independently indexed byte-offset structures rather than silently corrupting them.
- Preserve atomic same-directory publication, source-alias rejection, and typed cancellation before publication. Report progress through the ordered `Event` stream.
- `inspect` reads only the boxes it reports, so containers that conversion rejects can still be inspected. It classifies encryption by sample sizes and the clear-frame marker as `engine-stems-blood` does, reporting an undetermined state rather than guessing; keep the two in agreement.

## Boundaries

- Any runtime behavior change requires a corresponding test-file change and at least 90% line coverage. Temporarily disable the change to establish that the regression test detects it, then restore it exactly.
- Keep only standing instructions here, updating rules in place; keep progress and dated task history outside this file.
- Never publish releases, tags, packages, or deployments without explicit user authorization.
