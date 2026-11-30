## Summary

- Inspect, decrypt, encrypt, and extract Engine DJ stem containers with `engine-stem-cli`.
- Prebuilt archives cover Linux, macOS, and Windows on amd64 and arm64, with SHA-256 checksums.
- Encryption and decryption extract the key at run time from a local Engine DJ Mach-O binary with a supported ARM64 initializer; no application key bytes are bundled. Extraction also requires FFmpeg.
- Source separation is unfinished: `generate` currently encrypts its input without separating or encoding audio. Use `encrypt` with prepared multichannel M4A input.
