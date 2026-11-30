`engine-stems` encrypts and decrypts Engine DJ sample data in local MP4 containers and extracts the AES key at run time from a local Engine DJ application binary.

# What It Does

- **Runtime key extraction**: Reads the AES key from a local Engine DJ ARM64 Mach-O binary; no key is bundled.
- **Per-sample conversion**: Encrypts or decrypts each sample in the first track.
- **Payload preservation**: Retains other tracks, gaps, and opaque metadata.
- **Inspection**: Summarizes container structure and encryption status.

# How It Works

- `Cipher::from_installation` decodes a local Engine DJ binary, honoring `ENGINE_DJ_APP_PATH`, and extracts the key from the supported `av_aes_init` initializer. Unsupported binaries fail closed.
- `transform` and `transform_file` rewrite the first track's samples with native MP4 editing, publish the result atomically, and report progress through an ordered `Event` stream.
- `inspect` summarizes a container without requiring a key.

Encrypted samples use AES-128-ECB with per-sample PKCS#7 padding. Malformed ciphertext or padding is an error, never silently passed through. Tests use a synthetic Mach-O fixture and synthetic keys; no application key bytes appear in this package.

# License

[MIT License](LICENSE), copyright 2026 Alex Gorbatchev.
