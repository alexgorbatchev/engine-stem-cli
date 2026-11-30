---
created_on: 2026-10-14 16:19
last_modified: 2026-11-30 00:00
status: current
---

# Dependency and format provenance

Format evidence is the Engine DJ `.stems` AES confirmation and the recorded priming block. The AES key is not stored here; it is extracted at run time from a local Engine DJ ARM64 Mach-O binary.

| Rust dependency | Native responsibility | License |
| :--- | :--- | :--- |
| `aes` 0.9, `ecb` 0.2 | AES-128 ECB with per-sample PKCS#7 padding | MIT OR Apache-2.0 |
| `object` 0.41 | Mach-O parsing: fat slices, segments, sections, symbol and indirect tables | Apache-2.0 OR MIT |
| `yaxpeax-arm` 0.5, `yaxpeax-arch` 0.3 | ARM64 instruction decoding for the key initializer | 0BSD / MIT |
| `mp4box` 0.14, edit feature | Container tree parsing and edits that preserve opaque data and resize ancestors | MIT |
| `mp4-atom` 0.17, strict feature | Native `stsz`, `stsc`, `stco`, `co64`, and media atom codecs | MIT OR Apache-2.0 |
| `serde` 1 | Serializes the inspection metadata with the published field names | MIT OR Apache-2.0 |
| `same-file` 1 | Source/destination identity checks | MIT OR Unlicense |
| `tempfile` 3 | Atomic same-directory temporary-file publication | MIT OR Apache-2.0 |
| `anyhow` 1 | Contextual errors with downcastable cancellation | MIT OR Apache-2.0 |

Use the exact resolved versions in `Cargo.lock`. The key is recovered by evaluating the stack-constructed initializer that Engine DJ reaches through its `av_aes_init` import in the ARM64 `__text` section: `object` finds the import stub and the global the caller passes, and `yaxpeax-arm` decodes the initializer that rebuilds the key byte-by-byte (XOR or subtract deobfuscation). Verified against Engine DJ Desktop 5.1.0, where the key is a `std::string` global filled by a static constructor and selected through the libc++ small-string optimization. The binary is decoded, never executed; work is bounded on arbitrary input; unknown or ambiguous layouts fail closed. Consult [mp4box editing](https://docs.rs/mp4box/0.14.0/mp4box/edit/index.html), [mp4-atom](https://docs.rs/mp4-atom/0.17.1/mp4_atom/), [object](https://docs.rs/object/0.41.0/object/), and [yaxpeax-arm](https://docs.rs/yaxpeax-arm/0.5.0/yaxpeax_arm/) for the APIs.

The implementation validates malformed tables and padding, preserves nonselected payloads, and rejects unsupported offset structures and 32-bit overflow rather than attempting an unverified conversion.
