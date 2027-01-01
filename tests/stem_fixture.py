"""Synthetic Engine DJ inputs: a Mach-O that carries a made-up key, and stems encrypted with it."""
from pathlib import Path
import struct
import subprocess
import sys

KEY = b"synthetic-key123"
OTHER_KEY = b"another-key-1234"


def initializer(key):
    """The instructions that store each byte obfuscated, then decode it with `byte - constant`."""
    words = []
    for index, byte in enumerate(key):
        encoded = (byte + index * 7 + 3) & 0xFF
        words += [0x52800008 | encoded << 5, 0x390003E8 | (index + 4) << 10]
    for index in range(16):
        words += [0x394003E8 | (index + 4) << 10, 0x51000108 | (index * 7 + 3) << 10,
                  0x390003E8 | (index + 4) << 10]
    return words + [0x390003FF | 20 << 10, 0x94000000, 0x90000008, 0x91000108, 0xD65F03C0]


def engine_binary(*keys):
    """A minimal ARM64 Mach-O with one key initializer per key and an AES import stub."""
    stub = 0x800
    words = [0x90000008, 0x91000108, 0x94000000 | (stub - 8) // 4]
    for key in keys:
        words += initializer(key)
    text = struct.pack(f"<{len(words)}I", *words)
    assert len(text) <= 0x1000
    data = bytearray(0x900 + len(text))

    def section(at, name, address, size, *fields):
        struct.pack_into("<16s16sQQ8I", data, at, name, b"__TEXT", address, size, *fields)

    struct.pack_into("<8I", data, 0, 0xFEEDFACF, 0x0100000C, 0, 2, 3, 72 + 160 + 24 + 80, 0, 0)
    struct.pack_into("<2I16s4Q4I", data, 32, 0x19, 232, b"__TEXT", 1 << 32, 0x2000, 0, len(data), 7, 5, 2, 0)
    section(104, b"__text", 0x100000400, len(text), 0x900, 2, 0, 0, 0x80000400, 0, 0, 0)
    section(184, b"__stubs", 0x100000400 + stub, 12, 0x800, 2, 0, 0, 8, 0, 12, 0)
    struct.pack_into("<6I", data, 264, 2, 24, 0x820, 1, 0x840, 32)
    struct.pack_into("<2I", data, 288, 0xB, 80)
    struct.pack_into("<2I", data, 344, 0x830, 1)
    struct.pack_into("<2I", data, 0x820, 1, 1)
    data[0x841:0x84D] = b"_av_aes_init"
    data[0x900:] = text
    return bytes(data)


def find(data, path, start=0, end=None):
    """The payload range of the first box at a slash-separated path."""
    end = len(data) if end is None else end
    kind, _, rest = path.partition("/")
    while start + 8 <= end:
        size = int.from_bytes(data[start:start + 4], "big")
        if data[start + 4:start + 8] == kind.encode():
            return find(data, rest, start + 8, start + size) if rest else (start + 8, start + size)
        start += size
    raise LookupError(path)


def encrypt(data, key=KEY):
    """Encrypts an M4A whose samples fill one chunk ahead of its movie box."""
    table = "moov/trak/mdia/minf/stbl/"
    sizes_at, _ = find(data, table + "stsz")
    constant, count = struct.unpack_from(">II", data, sizes_at + 4)
    sizes = struct.unpack_from(f">{count}I", data, sizes_at + 12)
    offsets_at, _ = find(data, table + "stco")
    chunks, offset = struct.unpack_from(">II", data, offsets_at + 4)
    media, media_end = find(data, "mdat")
    assert constant == 0 and chunks == 1 and media_end < sizes_at
    assert offset >= media and offset + sum(sizes) <= media_end

    padded, lengths, at = bytearray(), [], offset
    for size in sizes:
        padding = 16 - size % 16
        padded += data[at:at + size] + bytes([padding]) * padding
        lengths.append(size + padding)
        at += size
    ciphertext = subprocess.run(
        ["openssl", "enc", "-aes-128-ecb", "-nopad", "-K", key.hex()],
        input=padded, capture_output=True, check=True).stdout
    payload = data[media:offset] + ciphertext + data[at:media_end]
    result = bytearray(data)
    struct.pack_into(f">{count}I", result, sizes_at + 12, *lengths)
    return bytes(result[:media - 8] + struct.pack(">I4s", len(payload) + 8, b"mdat") + payload
                 + result[media_end:])


if __name__ == "__main__":
    source, directory = map(Path, sys.argv[1:])
    clear = source.read_bytes()
    (directory / "engine").write_bytes(engine_binary(KEY))
    (directory / "wrong engine").write_bytes(engine_binary(OTHER_KEY))
    (directory / "ambiguous engine").write_bytes(engine_binary(KEY, OTHER_KEY))
    (directory / "track.stems").write_bytes(encrypt(clear))
