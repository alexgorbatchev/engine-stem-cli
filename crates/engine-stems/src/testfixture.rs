//! Builds a synthetic ARM64 Mach-O that carries a caller-chosen key, for tests
//! and cross-implementation checks. No installed application bytes appear here;
//! the key is whatever the caller passes.

use crate::key::KEY_LEN;

/// Writes a minimal 64-bit Mach-O whose `__text` initializer reconstructs `key`
/// on the stack with the XOR layout of early Engine DJ builds, guarded by an
/// `_av_aes_init` import stub. Returns its bytes.
pub fn engine_binary(key: &[u8; KEY_LEN]) -> Vec<u8> {
    let mut words: Vec<u32> = vec![0x9000_0008, 0x9100_0108, 0x9400_0000 | ((0x800 - 8) / 4)];
    words.extend([0x5280_02a8, 0xb900_03e8]); // MOV W8,#21; STR W8,[SP].
    for (index, byte) in key.iter().enumerate() {
        let i = index as u32;
        words.extend([
            0xb940_03e8,                         // LDR W8,[SP]
            0x1100_0108 | i << 10,               // ADD W8,W8,#i
            0x5280_0009 | u32::from(*byte) << 5, // MOV W9,#byte
            0x4a09_0108,                         // EOR W8,W8,W9
            0x3900_03e8 | (i + 4) << 10,         // STRB W8,[SP,#i+4]
        ]);
    }
    for index in 0..key.len() as u32 {
        words.extend([
            0x3940_03e8 | (index + 4) << 10, // LDRB W8,[SP,#i+4]
            0xb940_03e9,                     // LDR W9,[SP]
            0x1100_0129 | index << 10,       // ADD W9,W9,#i
            0x4a08_0128,                     // EOR W8,W9,W8
            0x3900_03e8 | (index + 4) << 10, // STRB W8,[SP,#i+4]
        ]);
    }
    words.extend([
        0x3900_03ff | (20 << 10), // STRB WZR,[SP,#20]
        0x9400_0000,
        0x9000_0008,
        0x9100_0108,
        0xd65f_03c0, // RET
    ]);
    mach_o(&words_to_text(&words))
}

/// Writes the same skeleton with the later Engine DJ layout: a static
/// constructor fills a stack buffer with obfuscated immediates, then decodes
/// each byte with `byte - const` (verified against Engine DJ Desktop 5.1.0).
/// The decoded buffer feeds the key object the `av_aes_init` caller reads.
pub fn engine_binary_subtract(key: &[u8; KEY_LEN]) -> Vec<u8> {
    let mut words: Vec<u32> = vec![0x9000_0008, 0x9100_0108, 0x9400_0000 | ((0x800 - 8) / 4)];
    for (index, byte) in key.iter().enumerate() {
        let i = index as u32;
        let constant = (index as u8).wrapping_mul(7).wrapping_add(3);
        let obfuscated = u32::from(byte.wrapping_add(constant)); // fits a MOVZ byte.
        words.extend([
            0x5280_0008 | obfuscated << 5, // MOVZ W8,#obfuscated
            0x3900_03e8 | (i + 4) << 10,   // STRB W8,[SP,#i+4]
        ]);
    }
    for index in 0..key.len() as u32 {
        let constant = (index as u8).wrapping_mul(7).wrapping_add(3);
        words.extend([
            0x3940_03e8 | (index + 4) << 10,         // LDRB W8,[SP,#i+4]
            0x5100_0108 | u32::from(constant) << 10, // SUB W8,W8,#constant
            0x3900_03e8 | (index + 4) << 10,         // STRB W8,[SP,#i+4]
        ]);
    }
    words.extend([
        0x3900_03ff | (20 << 10), // STRB WZR,[SP,#20]
        0x9400_0000,
        0x9000_0008,
        0x9100_0108,
        0xd65f_03c0, // RET
    ]);
    mach_o(&words_to_text(&words))
}

fn words_to_text(words: &[u32]) -> Vec<u8> {
    let mut text = Vec::new();
    for word in words {
        text.extend_from_slice(&word.to_le_bytes());
    }
    text
}

/// Wraps `__text` instruction bytes in a minimal ARM64 Mach-O with the
/// `_av_aes_init` import stub and tables the extractor expects.
fn mach_o(text: &[u8]) -> Vec<u8> {
    let mut data = vec![0u8; 0x900];
    let length = data.len() as u64;
    let put = |data: &mut [u8], offset: usize, values: &[u32]| {
        for (index, value) in values.iter().enumerate() {
            data[offset + 4 * index..offset + 4 * index + 4].copy_from_slice(&value.to_le_bytes());
        }
    };
    put(
        &mut data,
        0,
        &[0xfeed_facf, 0x0100_000c, 0, 2, 3, 72 + 160 + 24 + 80, 0, 0],
    );
    put(&mut data, 32, &[0x19, 232]);
    data[40..46].copy_from_slice(b"__TEXT");
    data[56..64].copy_from_slice(&0x1_0000_0000u64.to_le_bytes());
    data[64..72].copy_from_slice(&0x1000u64.to_le_bytes());
    data[80..88].copy_from_slice(&length.to_le_bytes());
    put(&mut data, 88, &[7, 5, 2, 0]);
    let section = |data: &mut [u8],
                   offset: usize,
                   name: &[u8],
                   addr: u64,
                   size: u64,
                   fileoff: u32,
                   flags: u32,
                   stride: u32| {
        data[offset..offset + name.len()].copy_from_slice(name);
        data[offset + 16..offset + 22].copy_from_slice(b"__TEXT");
        data[offset + 32..offset + 40].copy_from_slice(&addr.to_le_bytes());
        data[offset + 40..offset + 48].copy_from_slice(&size.to_le_bytes());
        put(data, offset + 48, &[fileoff, 2, 0, 0, flags, 0, stride, 0]);
    };
    section(
        &mut data,
        104,
        b"__text",
        0x1_0000_0400,
        text.len() as u64,
        0x400,
        0x8000_0400,
        0,
    );
    section(&mut data, 184, b"__stubs", 0x1_0000_0c00, 12, 0x800, 8, 12);
    put(&mut data, 264, &[2, 24, 0x820, 1, 0x840, 32]);
    put(&mut data, 288, &[0xb, 80]);
    put(&mut data, 288 + 56, &[0x830, 1]);
    put(&mut data, 0x820, &[1]);
    data[0x824] = 1; // external undefined symbol
    data[0x841..0x841 + 13].copy_from_slice(b"_av_aes_init\0");
    data[0x400..0x400 + text.len()].copy_from_slice(text);
    data
}

/// A minimal stems container with `samples` payloads; samples are 16-aligned so
/// the layout matches the encrypted case when they carry ciphertext.
pub fn stems_container(samples: &[&[u8]]) -> Vec<u8> {
    fn atom(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut bytes = ((payload.len() + 8) as u32).to_be_bytes().to_vec();
        bytes.extend_from_slice(kind);
        bytes.extend_from_slice(payload);
        bytes
    }
    fn full(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut payload = vec![0u8; 4];
        payload.extend_from_slice(body);
        atom(kind, &payload)
    }

    let mut data = atom(b"ftyp", b"isom");
    let mut media = Vec::new();
    let mut sizes = vec![(samples.len() as u32).to_be_bytes().to_vec()];
    for sample in samples {
        sizes.push((sample.len() as u32).to_be_bytes().to_vec());
        media.extend_from_slice(sample);
    }
    let chunk = (data.len() + 8) as u32;
    data.extend(atom(b"mdat", &media));

    let mut stsz_body = vec![0u8; 4];
    for size in &sizes {
        stsz_body.extend_from_slice(size);
    }
    let stco_body = [1u32.to_be_bytes(), chunk.to_be_bytes()].concat();
    let stsc_body = [1u32, 1, samples.len() as u32, 1]
        .iter()
        .flat_map(|value| value.to_be_bytes())
        .collect::<Vec<_>>();
    let mut stbl = full(b"stsz", &stsz_body);
    stbl.extend(full(b"stco", &stco_body));
    stbl.extend(full(b"stsc", &stsc_body));
    let stbl = atom(b"stbl", &stbl);
    let minf = atom(b"minf", &stbl);
    let mdia = atom(b"mdia", &minf);
    let trak = atom(b"trak", &mdia);
    data.extend(atom(b"moov", &trak));
    data
}
