use engine_stems::{
    APP_PATH_VARIABLE, Cancelled, Cipher, Encryption, Event, Operation, inspect, testfixture,
    transform, transform_file,
};
use mp4_atom::{Co64, Decode, Encode, Header, Stco, Stsc, StscEntry, Stsz, StszSamples};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const KEY: &[u8; 16] = b"synthetic-key123";

fn cipher() -> Cipher {
    Cipher::from_binary_data(&testfixture::engine_binary(KEY)).unwrap()
}

fn no_cipher() -> impl FnMut() -> anyhow::Result<Cipher> {
    || panic!("the cipher must not be built until the container is accepted")
}

fn silent() -> impl FnMut(Event) -> anyhow::Result<()> {
    |_| Ok(())
}

fn atom(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    Header {
        kind: (*kind).into(),
        size: Some(payload.len()),
    }
    .encode(&mut bytes)
    .unwrap();
    bytes.extend_from_slice(payload);
    bytes
}

fn encoded(value: &impl Encode) -> Vec<u8> {
    let mut bytes = Vec::new();
    value.encode(&mut bytes).unwrap();
    bytes
}

fn first_track_samples(data: &[u8]) -> Vec<Vec<u8>> {
    let nodes =
        mp4box::get_boxes(&mut std::io::Cursor::new(data), data.len() as u64, false).unwrap();
    let mut node = nodes.iter().find(|b| b.typ == "moov").unwrap();
    for kind in ["trak", "mdia", "minf", "stbl"] {
        node = node
            .children
            .as_ref()
            .unwrap()
            .iter()
            .find(|b| b.typ == kind)
            .unwrap();
    }
    let items = node.children.as_ref().unwrap();
    let bytes = |kind: &str| {
        let item = items.iter().find(|b| b.typ == kind).unwrap();
        &data[item.offset as usize..(item.offset + item.size) as usize]
    };
    let sizes = match Stsz::decode(&mut bytes("stsz")).unwrap().samples {
        StszSamples::Identical { count, size } => vec![size; count as usize],
        StszSamples::Different { sizes } => sizes,
    };
    let offsets = if items.iter().any(|b| b.typ == "co64") {
        Co64::decode(&mut bytes("co64")).unwrap().entries
    } else {
        Stco::decode(&mut bytes("stco"))
            .unwrap()
            .entries
            .into_iter()
            .map(u64::from)
            .collect()
    };
    let mappings = Stsc::decode(&mut bytes("stsc")).unwrap().entries;
    let mut result = Vec::new();
    for (index, offset) in offsets.iter().enumerate() {
        let mapping = mappings
            .iter()
            .rev()
            .find(|m| m.first_chunk as usize <= index + 1)
            .unwrap();
        let mut cursor = *offset as usize;
        for _ in 0..mapping.samples_per_chunk {
            let size = sizes[result.len()] as usize;
            result.push(data[cursor..cursor + size].to_vec());
            cursor += size;
        }
    }
    result
}

fn track(samples: &[&[u8]], offsets: Vec<u64>, constant: bool, wide: bool) -> Vec<u8> {
    let size = if constant {
        StszSamples::Identical {
            count: samples.len() as u32,
            size: samples[0].len() as u32,
        }
    } else {
        StszSamples::Different {
            sizes: samples.iter().map(|s| s.len() as u32).collect(),
        }
    };
    let chunks = if wide {
        encoded(&Co64 { entries: offsets })
    } else {
        encoded(&Stco {
            entries: offsets.into_iter().map(|n| n as u32).collect(),
        })
    };
    let mut table = encoded(&Stsz { samples: size });
    table.extend(chunks);
    table.extend(encoded(&Stsc {
        entries: vec![StscEntry {
            first_chunk: 1,
            samples_per_chunk: 1,
            sample_description_index: 1,
        }],
    }));
    table.extend(atom(b"zzzz", b"untouched track extension"));
    atom(
        b"trak",
        &atom(b"mdia", &atom(b"minf", &atom(b"stbl", &table))),
    )
}

fn fixture(fast: bool, constant: bool, wide: bool, extended: bool, other_track: bool) -> Vec<u8> {
    let ftyp = atom(b"ftyp", b"isom");
    let samples: [&[u8]; 2] = [b"0123456789abcdef", b"fedcba9876543210"];
    let other: &[u8] = b"other-track-bytes";
    let make_moov = |base: u64| {
        let mut tracks = track(
            &samples,
            vec![
                base + 3,
                base + 3
                    + samples[0].len() as u64
                    + if other_track { other.len() as u64 } else { 0 },
            ],
            constant,
            wide,
        );
        if other_track {
            tracks.extend(track(
                &[other],
                vec![base + 3 + samples[0].len() as u64],
                false,
                !wide,
            ));
        }
        tracks.extend(atom(b"udta", &atom(b"zzzz", b"metadata marker")));
        atom(b"moov", &tracks)
    };
    let moov_len = make_moov(0).len();
    let base =
        (ftyp.len() + if fast { moov_len } else { 0 } + if extended { 16 } else { 8 }) as u64;
    let moov = make_moov(base);
    let mut payload = b"gap".to_vec();
    payload.extend(samples[0]);
    if other_track {
        payload.extend(other);
    }
    payload.extend(samples[1]);
    payload.extend(b"tail");
    let mdat = if extended {
        let mut bytes = 1u32.to_be_bytes().to_vec();
        bytes.extend(b"mdat");
        bytes.extend(((payload.len() + 16) as u64).to_be_bytes());
        bytes.extend(payload);
        bytes
    } else {
        atom(b"mdat", &payload)
    };
    let mut bytes = ftyp;
    if fast {
        bytes.extend_from_slice(&moov);
    }
    bytes.extend(mdat);
    if !fast {
        bytes.extend(moov);
    }
    bytes.extend(atom(b"free", b""));
    bytes.extend(b"pad");
    bytes
}

#[test]
fn key_extraction_round_trips_through_the_synthetic_binary() {
    let cipher = cipher();
    for size in 0..=65 {
        let plain = vec![size as u8; size];
        let encrypted = cipher.encrypt_sample(&plain);
        assert!(encrypted.len().is_multiple_of(16) && !encrypted.is_empty());
        assert_eq!(cipher.decrypt_sample(&encrypted).unwrap(), plain);
    }
    for bad in [vec![], vec![1], vec![0; 16], vec![1; 17]] {
        assert!(cipher.decrypt_sample(&bad).is_err());
    }
    // A second synthetic key extracts to its own distinct value.
    let other = Cipher::from_binary_data(&testfixture::engine_binary(b"different-key456")).unwrap();
    assert!(
        other
            .decrypt_sample(&cipher.encrypt_sample(b"mismatch"))
            .is_err()
    );
}

#[test]
fn later_layout_subtract_initializer_extracts_the_same_key() {
    // The newer Engine DJ layout (byte - const) must recover the same key as the
    // older XOR layout for the same synthetic key, and stay distinct per key.
    let xor = Cipher::from_binary_data(&testfixture::engine_binary(KEY)).unwrap();
    let sub = Cipher::from_binary_data(&testfixture::engine_binary_subtract(KEY)).unwrap();
    let probe = b"round-trip probe";
    assert_eq!(
        sub.decrypt_sample(&xor.encrypt_sample(probe)).unwrap(),
        probe,
        "both layouts must extract the same key bytes"
    );
    let other = Cipher::from_binary_data(&testfixture::engine_binary_subtract(b"different-key456"))
        .unwrap();
    assert!(other.decrypt_sample(&sub.encrypt_sample(probe)).is_err());
}

#[test]
fn near_miss_later_layouts_are_refused() {
    use engine_stems::APP_PATH_VARIABLE;
    let valid = testfixture::engine_binary_subtract(KEY);
    // Baseline extracts.
    assert!(Cipher::from_binary_data(&valid).is_ok());

    type Mutation = fn(&mut Vec<u8>);
    // Each mutation breaks a required property of the initializer; all must fail closed.
    let near_misses: &[(&str, Mutation)] = &[
        // Drop the final STRB WZR terminator (overwrite with a non-storing ORR).
        ("no null terminator", |b| {
            // The terminator is the STRB WZR word just before the trailing BL/ADRP/ADD/RET.
            let text_end = 0x400 + text_len(b);
            let term = text_end - 5 * 4;
            b[term..term + 4].copy_from_slice(&0xaa00_03e8u32.to_le_bytes()); // ORR W8,WZR,W0 (no store)
        }),
        // Corrupt the import name so no av_aes_init stub is found.
        ("no av_aes_init import", |b| b[0x842] = b'X'),
        // Remove the key-object reference after the initializer's call.
        ("initializer loses key reference", |b| {
            let text_end = 0x400 + text_len(b);
            let adrp = text_end - 3 * 4; // the trailing ADRP that re-references the key object
            b[adrp..adrp + 4].copy_from_slice(&0xd503_201fu32.to_le_bytes()); // NOP
            let add = text_end - 2 * 4;
            b[add..add + 4].copy_from_slice(&0xd503_201fu32.to_le_bytes()); // NOP
        }),
    ];
    for (name, apply) in near_misses {
        let mut bytes = valid.clone();
        apply(&mut bytes);
        assert!(
            Cipher::from_binary_data(&bytes).is_err(),
            "near-miss accepted: {name}"
        );
    }

    // The missing-installation error names the override variable.
    let error = Cipher::from_candidates(None, &[Path::new("/no/such/analyzer")])
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains(APP_PATH_VARIABLE));
}

// The synthetic __text starts at file offset 0x400 and runs to the end of the
// instruction stream; the skeleton leaves the rest of the 0x900 image zeroed.
fn text_len(binary: &[u8]) -> usize {
    let start = 0x400;
    let mut end = binary.len().min(0x820);
    while end > start + 4 && binary[end - 4..end] == [0, 0, 0, 0] {
        end -= 4;
    }
    end - start
}

#[test]
fn extraction_rejects_unsupported_binaries_and_reports_missing_installations() {
    let valid = testfixture::engine_binary(KEY);
    type Mutation = fn(&mut Vec<u8>);
    let mutate: &[(&str, Mutation)] = &[
        ("not Mach-O", |b| *b = b"not an executable".to_vec()),
        ("truncated", |b| b.truncate(12)),
        ("Intel only", |b| {
            b[4..8].copy_from_slice(&0x0100_0007u32.to_le_bytes())
        }),
        ("missing imports", |b| {
            b[16..20].copy_from_slice(&1u32.to_le_bytes())
        }),
        ("unrelated import", |b| b[0x842] = b'x'),
        ("missing text", |b| b[104] = b'x'),
        ("invalid symbol index", |b| {
            b[184 + 68..184 + 72].copy_from_slice(&100u32.to_le_bytes())
        }),
        ("unsupported branch", |b| {
            b[0x414..0x418].copy_from_slice(&0x1400_0002u32.to_le_bytes())
        }),
        ("missing key reference", |b| {
            b[0x404..0x408].copy_from_slice(&0x9100_0508u32.to_le_bytes())
        }),
        ("truncated text payload", |b| b.truncate(0x500)),
    ];
    for (name, apply) in mutate {
        let mut bytes = valid.clone();
        apply(&mut bytes);
        assert!(
            Cipher::from_binary_data(&bytes).is_err(),
            "unsupported binary accepted: {name}"
        );
    }

    let present = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(present.path(), &valid).unwrap();
    assert!(Cipher::from_candidates(Some(present.path()), &[]).is_ok());

    // `from_installation` reads the override variable; tests set it serially.
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = ENV
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // SAFETY: the mutex serializes this crate's environment access.
    unsafe { std::env::set_var("ENGINE_DJ_APP_PATH", present.path()) };
    assert!(Cipher::from_installation().is_ok());
    assert!(Cipher::from_candidates(None, &[]).is_err());
    let missing = present.path().with_extension("absent");
    let error = Cipher::from_candidates(Some(&missing), &[Path::new("/no/such/analyzer")])
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains(APP_PATH_VARIABLE));
    assert!(
        Cipher::from_candidates(None, &[present.path()]).is_ok(),
        "an installed candidate should be used when no override is set"
    );
}

#[test]
fn universal_binaries_select_the_arm64_slice() {
    let thin = testfixture::engine_binary(KEY);
    let mut data = vec![0u8; 4096 + thin.len()];
    for (index, value) in [
        0xcafe_babeu32,
        1,
        0x0100_000c,
        0,
        4096,
        thin.len() as u32,
        12,
    ]
    .into_iter()
    .enumerate()
    {
        data[index * 4..index * 4 + 4].copy_from_slice(&value.to_be_bytes());
    }
    data[4096..].copy_from_slice(&thin);
    assert!(Cipher::from_binary_data(&data).is_ok());
    data[8..12].copy_from_slice(&0x0100_0007u32.to_be_bytes());
    assert!(Cipher::from_binary_data(&data).is_err());
}

#[test]
fn inspect_reports_metadata_and_encryption_state() {
    let plain = testfixture::stems_container(&[
        b"0123456789abcdef".as_slice(),
        b"\x20 plain frame".as_slice(),
    ]);
    let decrypted = inspect(&plain).unwrap();
    assert_eq!(decrypted.channel_count, 8);
    assert_eq!(decrypted.sample_rate, 44_100);
    assert_eq!(decrypted.sample_count, 2);
    assert_eq!(decrypted.chunk_count, 1);
    assert_eq!(decrypted.encryption, Encryption::Clear);

    let cipher = cipher();
    let encrypted = testfixture::stems_container(&[
        cipher.encrypt_sample(b"first").as_slice(),
        cipher.encrypt_sample(b"second-frame").as_slice(),
    ]);
    assert_eq!(
        inspect(&encrypted).unwrap().encryption,
        Encryption::Encrypted
    );
    assert!(inspect(b"not an mp4").is_err());
}

#[test]
fn round_trip_preserves_gaps_metadata_other_tracks_and_each_layout() {
    for fast in [false, true] {
        for constant in [false, true] {
            for wide in [false, true] {
                for extended in [false, true] {
                    for other in [false, true] {
                        let input = fixture(fast, constant, wide, extended, other);
                        let cancel = AtomicBool::new(false);
                        let encrypted = transform(
                            &input,
                            Operation::Encrypt,
                            &mut || Ok(cipher()),
                            &mut silent(),
                            &cancel,
                        )
                        .unwrap();
                        assert_eq!(encrypted.stats.samples, 2);
                        assert_eq!(encrypted.stats.chunks, 2);
                        assert_eq!(encrypted.stats.padding_bytes, 32);
                        assert_eq!(
                            inspect(&encrypted.bytes).unwrap().encryption,
                            Encryption::Encrypted
                        );
                        assert_eq!(
                            first_track_samples(&encrypted.bytes),
                            first_track_samples(&input)
                                .iter()
                                .map(|s| cipher().encrypt_sample(s))
                                .collect::<Vec<_>>()
                        );
                        let decrypted = transform(
                            &encrypted.bytes,
                            Operation::Decrypt,
                            &mut || Ok(cipher()),
                            &mut silent(),
                            &cancel,
                        )
                        .unwrap();
                        assert_eq!(
                            first_track_samples(&decrypted.bytes),
                            first_track_samples(&input)
                        );
                        let boxes = mp4box::get_boxes(
                            &mut std::io::Cursor::new(&decrypted.bytes),
                            decrypted.bytes.len() as u64,
                            false,
                        )
                        .unwrap();
                        let mdat = boxes.iter().find(|b| b.typ == "mdat").unwrap();
                        let start = (mdat.offset + mdat.header_size) as usize;
                        let end = (mdat.offset + mdat.size) as usize;
                        let original_boxes = mp4box::get_boxes(
                            &mut std::io::Cursor::new(&input),
                            input.len() as u64,
                            false,
                        )
                        .unwrap();
                        let original_mdat =
                            original_boxes.iter().find(|b| b.typ == "mdat").unwrap();
                        assert_eq!(
                            &decrypted.bytes[start..end],
                            &input[(original_mdat.offset + original_mdat.header_size) as usize
                                ..(original_mdat.offset + original_mdat.size) as usize]
                        );
                        for marker in [
                            b"metadata marker".as_slice(),
                            b"untouched track extension",
                            b"pad",
                        ] {
                            assert!(decrypted.bytes.windows(marker.len()).any(|v| v == marker));
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn malformed_tables_ranges_and_unsupported_offsets_fail_without_panics() {
    let cancel = AtomicBool::new(false);
    let valid = fixture(true, false, false, false, true);
    for length in 0..valid.len() {
        let short = &valid[..length];
        let result = std::panic::catch_unwind(|| {
            transform(
                short,
                Operation::Encrypt,
                &mut || Ok(cipher()),
                &mut silent(),
                &cancel,
            )
        });
        assert!(result.is_ok(), "panic at length {length}");
    }
    for kind in [b"stsz", b"stco", b"stsc"] {
        let mut bad = valid.clone();
        let at = bad.windows(4).position(|v| v == kind).unwrap();
        bad[at + 8..at + 12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(
            transform(
                &bad,
                Operation::Encrypt,
                &mut no_cipher(),
                &mut silent(),
                &cancel
            )
            .is_err()
        );
    }
    let mut oversized = valid.clone();
    oversized[..4].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(
        transform(
            &oversized,
            Operation::Encrypt,
            &mut no_cipher(),
            &mut silent(),
            &cancel
        )
        .is_err()
    );
    for kind in [b"moof", b"sidx", b"saio", b"iloc"] {
        let mut bad = valid.clone();
        bad.extend(atom(kind, b"\0\0\0\0"));
        assert!(
            transform(
                &bad,
                Operation::Encrypt,
                &mut no_cipher(),
                &mut silent(),
                &cancel
            )
            .is_err()
        );
    }
}

#[test]
fn multiple_media_boxes_and_changing_chunk_counts_retain_exact_samples() {
    let samples: [&[u8]; 3] = [b"a", b"bb", b"ccc"];
    let mut input = atom(b"ftyp", b"isom");
    let first = input.len() as u64 + 8;
    input.extend(atom(b"mdat", b"abb"));
    input.extend(atom(b"free", b"gap"));
    let second = input.len() as u64 + 8;
    input.extend(atom(b"mdat", b"ccc"));
    input.extend(atom(
        b"moov",
        &track(&samples, vec![first, second], false, true),
    ));
    let mut editor = mp4box::edit::Editor::new();
    editor.add_command(mp4box::edit::Command::Replace {
        path: "moov/trak/mdia/minf/stbl/stsc".into(),
        bytes: encoded(&Stsc {
            entries: vec![
                StscEntry {
                    first_chunk: 1,
                    samples_per_chunk: 2,
                    sample_description_index: 1,
                },
                StscEntry {
                    first_chunk: 2,
                    samples_per_chunk: 1,
                    sample_description_index: 1,
                },
            ],
        }),
    });
    let mut container = Vec::new();
    editor
        .process(&mut std::io::Cursor::new(input), &mut container)
        .unwrap();
    let cancel = AtomicBool::new(false);
    let encrypted = transform(
        &container,
        Operation::Encrypt,
        &mut || Ok(cipher()),
        &mut silent(),
        &cancel,
    )
    .unwrap();
    assert_eq!(encrypted.stats.samples, 3);
    assert_eq!(encrypted.stats.chunks, 2);
    assert_eq!(
        first_track_samples(&encrypted.bytes),
        samples
            .iter()
            .map(|s| cipher().encrypt_sample(s))
            .collect::<Vec<_>>()
    );
    let decrypted = transform(
        &encrypted.bytes,
        Operation::Decrypt,
        &mut || Ok(cipher()),
        &mut silent(),
        &cancel,
    )
    .unwrap();
    assert_eq!(first_track_samples(&decrypted.bytes), samples);
}

#[test]
fn to_eof_media_and_invalid_sample_mappings_are_handled_explicitly() {
    let cancel = AtomicBool::new(false);
    let mut input = fixture(true, false, false, false, false);
    let nodes =
        mp4box::get_boxes(&mut std::io::Cursor::new(&input), input.len() as u64, false).unwrap();
    let mdat = nodes.iter().find(|b| b.typ == "mdat").unwrap();
    input.truncate((mdat.offset + mdat.size) as usize);
    input[mdat.offset as usize..mdat.offset as usize + 4].fill(0);
    let encrypted = transform(
        &input,
        Operation::Encrypt,
        &mut || Ok(cipher()),
        &mut silent(),
        &cancel,
    )
    .unwrap();
    assert_eq!(
        first_track_samples(&encrypted.bytes),
        first_track_samples(&input)
            .iter()
            .map(|s| cipher().encrypt_sample(s))
            .collect::<Vec<_>>()
    );
    for (delta, value) in [(12, 0u32), (16, 0), (16, 3), (20, 0)] {
        let mut bad = input.clone();
        let at = bad.windows(4).position(|v| v == b"stsc").unwrap() - 4;
        bad[at + delta..at + delta + 4].copy_from_slice(&value.to_be_bytes());
        assert!(
            transform(
                &bad,
                Operation::Encrypt,
                &mut no_cipher(),
                &mut silent(),
                &cancel
            )
            .is_err()
        );
    }
    let mut overlap = fixture(true, false, false, false, true);
    let at = overlap.windows(4).position(|v| v == b"stco").unwrap() - 4;
    let first = overlap[at + 16..at + 20].to_vec();
    overlap[at + 20..at + 24].copy_from_slice(&first);
    assert!(
        transform(
            &overlap,
            Operation::Encrypt,
            &mut no_cipher(),
            &mut silent(),
            &cancel
        )
        .is_err()
    );
}

#[test]
fn progress_events_report_the_conversion_in_order() {
    let input = fixture(true, false, false, false, false);
    let cancel = AtomicBool::new(false);
    let mut events = Vec::new();
    transform(
        &input,
        Operation::Encrypt,
        &mut || Ok(cipher()),
        &mut |event| {
            events.push(event);
            Ok(())
        },
        &cancel,
    )
    .unwrap();
    assert!(matches!(
        events[0],
        Event::Table {
            samples: 2,
            chunks: 2
        }
    ));
    assert!(matches!(events[1], Event::Padding { bytes: 32 }));
}

#[test]
fn atomic_file_conversion_preserves_source_and_old_target_on_errors_or_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("input.m4a");
    let output = dir.path().join("output.stems");
    let plain = fixture(false, false, false, false, false);
    std::fs::write(&input, &plain).unwrap();
    std::fs::write(&output, b"old target").unwrap();
    let cancel = AtomicBool::new(true);
    let failure = transform_file(
        &input,
        &output,
        Operation::Encrypt,
        &mut no_cipher(),
        &mut silent(),
        &cancel,
    )
    .unwrap_err();
    assert!(failure.is::<Cancelled>());
    assert_eq!(std::fs::read(&output).unwrap(), b"old target");
    cancel.store(false, Ordering::Relaxed);
    assert!(
        transform_file(
            &input,
            &input,
            Operation::Encrypt,
            &mut no_cipher(),
            &mut silent(),
            &cancel
        )
        .is_err()
    );
    let link = dir.path().join("hardlink");
    std::fs::hard_link(&input, &link).unwrap();
    assert!(
        transform_file(
            &input,
            &link,
            Operation::Encrypt,
            &mut no_cipher(),
            &mut silent(),
            &cancel
        )
        .is_err()
    );
    transform_file(
        &input,
        &output,
        Operation::Encrypt,
        &mut || Ok(cipher()),
        &mut silent(),
        &cancel,
    )
    .unwrap();
    assert_eq!(std::fs::read(&input).unwrap(), plain);
    assert!(
        transform_file(
            &output,
            &dir.path().join("missing/target"),
            Operation::Decrypt,
            &mut || Ok(cipher()),
            &mut silent(),
            &cancel
        )
        .is_err()
    );
    std::fs::write(&input, b"invalid").unwrap();
    let saved = std::fs::read(&output).unwrap();
    assert!(
        transform_file(
            &input,
            &output,
            Operation::Decrypt,
            &mut || Ok(cipher()),
            &mut silent(),
            &cancel
        )
        .is_err()
    );
    assert_eq!(std::fs::read(&output).unwrap(), saved);
}

#[test]
#[ignore = "explicit local MP4 input required through ENGINE_STEMS_REFERENCE"]
fn native_reference_preserves_every_sample_after_file_round_trip() {
    let input = std::path::PathBuf::from(std::env::var_os("ENGINE_STEMS_REFERENCE").unwrap());
    let output = std::path::PathBuf::from(std::env::var_os("ENGINE_STEMS_EVIDENCE").unwrap());
    std::fs::create_dir_all(&output).unwrap();
    let encrypted = output.join("encrypted.stems");
    let decrypted = output.join("decrypted.mp4");
    let cancel = AtomicBool::new(false);
    let before = std::fs::read(&input).unwrap();
    let encoded = transform_file(
        &input,
        &encrypted,
        Operation::Encrypt,
        &mut Cipher::from_installation,
        &mut silent(),
        &cancel,
    )
    .unwrap();
    let decoded = transform_file(
        &encrypted,
        &decrypted,
        Operation::Decrypt,
        &mut Cipher::from_installation,
        &mut silent(),
        &cancel,
    )
    .unwrap();
    assert_eq!(encoded.samples, decoded.samples);
    assert_eq!(std::fs::read(&input).unwrap(), before);
    assert_eq!(
        first_track_samples(&std::fs::read(&decrypted).unwrap()),
        first_track_samples(&before)
    );
}

/// The encryption state of a container with samples of these sizes, each
/// starting with `first_byte`.
fn state(sizes: &[usize], first_byte: u8) -> Encryption {
    let samples: Vec<Vec<u8>> = sizes.iter().map(|size| vec![first_byte; *size]).collect();
    let samples: Vec<&[u8]> = samples.iter().map(Vec::as_slice).collect();
    inspect(&testfixture::stems_container(&samples))
        .unwrap()
        .encryption
}

#[test]
fn encryption_is_decided_by_sample_sizes_then_the_clear_marker() {
    for first_byte in [0x00, 0x20, 0x21, 0xde] {
        assert_eq!(state(&[16, 32, 47], first_byte), Encryption::Clear);
        assert_eq!(state(&[16, 0], first_byte), Encryption::Clear);
    }
    assert_eq!(state(&[16, 32, 48], 0xde), Encryption::Encrypted);
    assert_eq!(state(&[16, 32, 48], 0x20), Encryption::Undetermined);
    assert_eq!(state(&[16; 7], 0x21), Encryption::Undetermined);
    assert_eq!(state(&[16; 8], 0x21), Encryption::Encrypted);
    assert_eq!(state(&[16], 0xde), Encryption::Undetermined);
    assert_eq!(state(&[], 0xde), Encryption::Undetermined);
}

#[test]
fn a_constant_sample_size_is_clear_or_undetermined() {
    for (size, expected) in [(16u32, Encryption::Undetermined), (24, Encryption::Clear)] {
        let mut data = testfixture::stems_container(&[[0xde; 48].as_slice()]);
        let stsz = data.windows(4).position(|kind| kind == b"stsz").unwrap();
        data[stsz + 8..stsz + 12].copy_from_slice(&size.to_be_bytes());
        assert_eq!(inspect(&data).unwrap().encryption, expected);
    }
}
