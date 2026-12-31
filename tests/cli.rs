use cli_command_kit::Mode;
use engine_stems::{Cipher, testfixture};
use std::{
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::AtomicBool,
};

const KEY: &[u8; 16] = b"synthetic-key123";

/// The CLI reads the key path from a process-global variable, so tests that set
/// it (or `PATH`) must not run concurrently.
static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn env_lock() -> std::sync::MutexGuard<'static, ()> {
    ENV.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A synthetic Engine DJ binary on disk, selected through the environment.
fn install(dir: &Path) -> PathBuf {
    let path = dir.join("synthetic-analyzer");
    std::fs::write(&path, testfixture::engine_binary(KEY)).unwrap();
    path
}

fn run_with(args: &[&str], mode: Mode, cancel: bool, app: Option<&Path>) -> (u8, String, String) {
    // SAFETY: tests run single-threaded within each process for env access.
    match app {
        Some(path) => unsafe { std::env::set_var("ENGINE_DJ_APP_PATH", path) },
        None => unsafe { std::env::set_var("ENGINE_DJ_APP_PATH", "/no/such/engine") },
    }
    let mut out = Vec::new();
    let mut err = Vec::new();
    let status = engine_stem_cli::entry(
        args.iter().map(OsString::from),
        &mut out,
        &mut err,
        mode,
        &AtomicBool::new(cancel),
    );
    (
        status,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn run(args: &[&str], mode: Mode) -> (u8, String, String) {
    run_with(args, mode, false, None)
}

/// Builds a multichannel AAC container with FFmpeg for end-to-end coverage.
fn multichannel_m4a(dir: &Path) -> PathBuf {
    aac_m4a(dir, "source.m4a", "7.1", 8)
}

/// Builds an AAC container with the given FFmpeg layout and channel count.
fn aac_m4a(dir: &Path, name: &str, layout: &str, channels: usize) -> PathBuf {
    let path = dir.join(name);
    let mapping: String = (0..channels)
        .map(|channel| format!("|c{channel}=c0"))
        .collect();
    let status = Command::new("ffmpeg")
        .args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
        ])
        .arg("sine=frequency=440:duration=1")
        .args(["-filter_complex", &format!("[0:a]pan={layout}{mapping}[a]")])
        .args(["-map", "[a]", "-c:a", "aac", "-b:a", "512k"])
        .arg(&path)
        .status()
        .expect("ffmpeg must be installed for the extraction tests");
    assert!(status.success(), "ffmpeg failed to build the fixture");
    path
}

#[test]
fn extract_refuses_input_without_eight_channels_and_keeps_existing_stems() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    let app = install(dir.path());
    let stems = ["vocals", "drums", "bass", "other"].map(|stem| format!("{stem}.wav"));

    for (layout, channels) in [("mono", 1), ("stereo", 2), ("5.1", 6), ("6.1", 7)] {
        let source = aac_m4a(dir.path(), &format!("c{channels}.m4a"), layout, channels);
        let encrypted = dir.path().join(format!("c{channels}.stems"));
        let (status, _, err) = run_with(
            &[
                "engine-stem-cli",
                "encrypt",
                source.to_str().unwrap(),
                encrypted.to_str().unwrap(),
            ],
            Mode::Agent,
            false,
            Some(&app),
        );
        assert_eq!(status, 0, "{err}");

        for input in [&source, &encrypted] {
            let file = input.to_str().unwrap();
            let existing = dir.path().join("existing");
            std::fs::create_dir_all(&existing).unwrap();
            for name in &stems {
                std::fs::write(existing.join(name), b"old stem").unwrap();
            }
            let fresh = dir.path().join("fresh");
            for output in [&existing, &fresh] {
                let (status, out, err) = run_with(
                    &[
                        "engine-stem-cli",
                        "extract",
                        file,
                        "-o",
                        output.to_str().unwrap(),
                    ],
                    Mode::Agent,
                    false,
                    Some(&app),
                );
                assert_eq!(status, 1, "{channels} channels: {out}");
                assert!(
                    err.starts_with("ERR: FFmpeg could not decode clear stem audio: "),
                    "{err}"
                );
                assert!(err.contains("not available from input layout"), "{err}");
                assert!(!out.contains("Successfully"), "{out}");
            }
            assert!(!fresh.exists(), "a refusal created the output directory");
            assert_eq!(std::fs::read_dir(&existing).unwrap().count(), stems.len());
            for name in &stems {
                assert_eq!(std::fs::read(existing.join(name)).unwrap(), b"old stem");
            }

            // As in the Blood port, a dry run prints the invocation unchecked.
            let (status, out, err) = run_with(
                &[
                    "engine-stem-cli",
                    "extract",
                    file,
                    "-o",
                    fresh.to_str().unwrap(),
                    "--dry-run",
                ],
                Mode::Agent,
                false,
                Some(&app),
            );
            assert_eq!(status, 0, "{err}");
            assert!(out.contains("channelmap=map=6|7"), "{out}");
            assert!(!fresh.exists());
        }
    }
}

#[test]
fn extract_refuses_to_replace_its_own_input() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    let source = aac_m4a(dir.path(), "vocals.m4a", "7.1", 8);
    let before = std::fs::read(&source).unwrap();
    let (status, _, err) = run(
        &[
            "engine-stem-cli",
            "extract",
            source.to_str().unwrap(),
            "-o",
            dir.path().to_str().unwrap(),
            "--format",
            "m4a",
        ],
        Mode::Agent,
    );
    assert_eq!(status, 1);
    assert!(
        err.contains("input and output refer to the same file"),
        "{err}"
    );
    assert_eq!(std::fs::read(&source).unwrap(), before);
}

#[test]
fn version_help_skill_and_completion_follow_the_shared_contract() {
    let _env = env_lock();
    for mode in [Mode::Human, Mode::Agent] {
        let (status, out, err) = run(&["engine-stem-cli", "--version"], mode);
        assert_eq!((status, out.as_str(), err.as_str()), (0, "v1.1.0\n", ""));

        for args in [
            vec!["engine-stem-cli", "--help"],
            vec!["engine-stem-cli", "info", "--help"],
            vec!["engine-stem-cli", "help", "extract"],
            vec!["engine-stem-cli", "skill", "--help"],
        ] {
            let (status, out, err) = run(&args, mode);
            assert_eq!(status, 0, "{err}");
            if mode == Mode::Agent {
                assert!(out.starts_with(
                    "ALERT: Agents must read `AGENT=1 engine-stem-cli skill` before using this tool.\n"
                ));
            } else {
                assert!(!out.contains("ALERT:"));
            }
        }

        let (status, out, _) = run(&["engine-stem-cli", "skill"], mode);
        assert_eq!(status, 0);
        assert!(
            out.contains("npx skills add alexgorbatchev/engine-stem-cli --skill engine-stem-cli\n")
        );
        assert!(out.contains(
            "https://github.com/alexgorbatchev/engine-stem-cli/tree/main/skills/engine-stem-cli\n"
        ));

        // No arguments prints help without error.
        let (status, out, _) = run(&["engine-stem-cli"], mode);
        assert_eq!(status, 0);
        assert!(!out.is_empty() && out.contains("engine-stem-cli"));
    }

    let (status, out, err) = run(&["engine-stem-cli", "completion", "bash"], Mode::Human);
    assert_eq!(status, 0, "{err}");
    assert!(out.contains("complete ") && out.contains("engine-stem-cli"));
}

#[test]
fn usage_errors_report_once_with_usage_and_runtime_errors_without() {
    let _env = env_lock();
    for mode in [Mode::Human, Mode::Agent] {
        // Parse errors carry usage.
        let (status, out, err) = run(&["engine-stem-cli", "bogus"], mode);
        assert_eq!(status, 1);
        assert!(out.is_empty());
        assert!(err.contains("error:") || err.contains("unrecognized"));

        let (status, _, err) = run(&["engine-stem-cli", "info"], mode);
        assert_eq!(status, 1);
        assert!(!err.is_empty());

        // Runtime errors are a single line without usage.
        let (status, out, err) = run(&["engine-stem-cli", "info", "missing.m4a"], mode);
        assert_eq!(status, 1);
        assert!(out.is_empty());
        assert_eq!(err.lines().count(), 1);
        assert!(!err.to_lowercase().contains("usage"));
        let label = if mode == Mode::Agent {
            "ERR:"
        } else {
            "[ERROR]"
        };
        assert!(err.starts_with(label));
    }
}

#[test]
fn info_reports_metadata_json_and_both_output_modes() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    let app = install(dir.path());
    let encrypted = testfixture::stems_container(&[
        Cipher::from_binary_data(&testfixture::engine_binary(KEY))
            .unwrap()
            .encrypt_sample(b"frame-one")
            .as_slice(),
        Cipher::from_binary_data(&testfixture::engine_binary(KEY))
            .unwrap()
            .encrypt_sample(b"second-frame")
            .as_slice(),
    ]);
    let path = dir.path().join("track.stems");
    std::fs::write(&path, &encrypted).unwrap();
    let file = path.to_str().unwrap();

    let (status, out, _) = run_with(
        &["engine-stem-cli", "info", "--json", file],
        Mode::Human,
        false,
        Some(&app),
    );
    assert_eq!(status, 0);
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["IsEncrypted"], true);
    assert_eq!(value["ChannelCount"], 8);
    assert_eq!(value["SampleRate"], 44100);

    let (_, agent, _) = run_with(
        &["engine-stem-cli", "info", file],
        Mode::Agent,
        false,
        Some(&app),
    );
    assert!(agent.contains("encryption:Encrypted (Engine DJ Stems)"));
    assert!(agent.contains("channels:8 (4 stereo stem pairs)"));

    let (_, human, _) = run_with(
        &["engine-stem-cli", "info", file],
        Mode::Human,
        false,
        Some(&app),
    );
    assert!(human.contains("Audio Stem Metadata"));
    assert!(human.contains("Encrypted (Engine DJ Stems)"));

    let plain = testfixture::stems_container(&[
        b"0123456789abcdef".as_slice(),
        b"\x20 plain frame".as_slice(),
    ]);
    let plain_path = dir.path().join("plain.m4a");
    std::fs::write(&plain_path, &plain).unwrap();
    let (_, out, _) = run_with(
        &[
            "engine-stem-cli",
            "info",
            "--json",
            plain_path.to_str().unwrap(),
        ],
        Mode::Human,
        false,
        Some(&app),
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&out).unwrap()["IsEncrypted"],
        false
    );
    let (_, human, _) = run_with(
        &["engine-stem-cli", "info", plain_path.to_str().unwrap()],
        Mode::Human,
        false,
        Some(&app),
    );
    assert!(human.contains("Decrypted / Standard M4A"));
}

#[test]
fn clear_multichannel_aac_is_reported_clear_and_extracts_without_engine_dj() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    // FFmpeg's 7.1 AAC frames do not start with the stereo element header.
    let source = multichannel_m4a(dir.path());
    let file = source.to_str().unwrap();

    let (status, out, err) = run_with(
        &["engine-stem-cli", "info", "--json", file],
        Mode::Agent,
        false,
        None,
    );
    assert_eq!(status, 0, "{err}");
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["IsEncrypted"], false);

    let stems = dir.path().join("out");
    let (status, _, err) = run_with(
        &[
            "engine-stem-cli",
            "extract",
            file,
            "-o",
            stems.to_str().unwrap(),
        ],
        Mode::Agent,
        false,
        None,
    );
    assert_eq!(status, 0, "{err}");
    for stem in ["vocals", "drums", "bass", "other"] {
        assert!(stems.join(format!("{stem}.wav")).is_file());
    }
}

#[test]
fn info_reports_an_undetermined_encryption_state() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one.m4a");
    std::fs::write(
        &path,
        testfixture::stems_container(&[b"0123456789abcdef".as_slice()]),
    )
    .unwrap();
    let file = path.to_str().unwrap();

    let (_, out, _) = run_with(
        &["engine-stem-cli", "info", "--json", file],
        Mode::Human,
        false,
        None,
    );
    let value: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(value["IsEncrypted"], serde_json::Value::Null);

    let (_, agent, _) = run_with(&["engine-stem-cli", "info", file], Mode::Agent, false, None);
    assert!(agent.contains("encryption:Undetermined\n"), "{agent}");
}

#[test]
fn convert_round_trips_names_outputs_and_honors_force_quiet_and_verbose() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    let app = install(dir.path());
    let cipher = Cipher::from_binary_data(&testfixture::engine_binary(KEY)).unwrap();
    let plain = testfixture::stems_container(&[
        b"0123456789abcdef".as_slice(),
        b"fedcba9876543210".as_slice(),
    ]);
    let input = dir.path().join("song.m4a");
    std::fs::write(&input, &plain).unwrap();

    // Default output replaces the recognized .m4a extension with .stems.
    let (status, _, err) = run_with(
        &["engine-stem-cli", "encrypt", input.to_str().unwrap()],
        Mode::Agent,
        false,
        Some(&app),
    );
    assert_eq!(status, 0, "{err}");
    let stems = dir.path().join("song.stems");
    assert!(stems.is_file());

    // Existing output is protected without --force.
    let (status, _, err) = run_with(
        &["engine-stem-cli", "encrypt", input.to_str().unwrap()],
        Mode::Agent,
        false,
        Some(&app),
    );
    assert_eq!(status, 1);
    assert!(err.contains("already exists"));

    // --force overwrites; --quiet suppresses status lines.
    let (status, out, _) = run_with(
        &[
            "engine-stem-cli",
            "--quiet",
            "encrypt",
            "-f",
            input.to_str().unwrap(),
        ],
        Mode::Human,
        false,
        Some(&app),
    );
    assert_eq!(status, 0);
    assert!(out.is_empty());

    // Verbose encrypt reports the added padding.
    let (status, out, _) = run_with(
        &[
            "engine-stem-cli",
            "--verbose",
            "encrypt",
            "-f",
            input.to_str().unwrap(),
        ],
        Mode::Human,
        false,
        Some(&app),
    );
    assert_eq!(status, 0);
    assert!(out.contains("Added") && out.contains("PKCS#7 padding"));

    // Decrypt restores the samples; verbose prints the pipeline.
    let recovered = dir.path().join("recovered.m4a");
    let (status, out, _) = run_with(
        &[
            "engine-stem-cli",
            "--verbose",
            "decrypt",
            stems.to_str().unwrap(),
            recovered.to_str().unwrap(),
        ],
        Mode::Human,
        false,
        Some(&app),
    );
    assert_eq!(status, 0);
    assert!(
        out.lines()
            .any(|line| line.starts_with("Sample table: ") && line.ends_with(" across 1 chunk"))
    );
    let decrypted = std::fs::read(&recovered).unwrap();
    assert_eq!(
        cipher
            .decrypt_sample(&cipher.encrypt_sample(b"0123456789abcdef"))
            .unwrap(),
        b"0123456789abcdef"
    );
    assert!(decrypted.windows(16).any(|w| w == b"0123456789abcdef"));

    // A failed conversion is reported once and writes nothing. The library tests
    // cover a missing installation: here it would depend on whether Engine DJ is
    // installed on the machine running the tests.
    let broken = dir.path().join("broken.m4a");
    std::fs::write(&broken, b"not a container").unwrap();
    let (status, _, err) = run_with(
        &["engine-stem-cli", "encrypt", broken.to_str().unwrap()],
        Mode::Agent,
        false,
        Some(&app),
    );
    assert_eq!(status, 1);
    assert_eq!(err.lines().count(), 1);
    assert!(!dir.path().join("broken.stems").exists());

    // A non-.m4a input keeps its name and appends the extension.
    let other = dir.path().join("clip.audio");
    std::fs::write(&other, &plain).unwrap();
    let (status, _, _) = run_with(
        &["engine-stem-cli", "encrypt", other.to_str().unwrap()],
        Mode::Agent,
        false,
        Some(&app),
    );
    assert_eq!(status, 0);
    assert!(dir.path().join("clip.audio.stems").is_file());
}

#[test]
fn extract_validates_format_prints_dry_runs_and_requires_ffmpeg_lookup() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    let app = install(dir.path());
    let plain = testfixture::stems_container(&[
        b"\x20 plain frame!!!".as_slice(),
        b"\x20 plain frame..".as_slice(),
    ]);
    let input = dir.path().join("plain.m4a");
    std::fs::write(&input, &plain).unwrap();
    let file = input.to_str().unwrap();

    let (status, _, err) = run_with(
        &["engine-stem-cli", "extract", file, "--format", "ogg"],
        Mode::Agent,
        false,
        Some(&app),
    );
    assert_eq!(status, 1);
    assert!(err.contains("invalid format \"ogg\": must be 'wav' or 'm4a'"));

    // Dry run prints the FFmpeg command with the default directory name.
    let (status, out, _) = run_with(
        &["engine-stem-cli", "extract", file, "--dry-run"],
        Mode::Agent,
        false,
        Some(&app),
    );
    assert_eq!(status, 0);
    assert!(out.starts_with("dry_run: ffmpeg "));
    assert!(out.contains("plain-stems/vocals.wav"));

    let (status, out, _) = run_with(
        &["engine-stem-cli", "extract", file, "out", "--dry-run"],
        Mode::Human,
        false,
        Some(&app),
    );
    assert_eq!(status, 0);
    assert!(out.contains("Dry run - FFmpeg command:"));
    assert!(out.contains("out/other.wav"));
}

#[test]
fn extract_splits_an_encrypted_container_into_four_stems() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    let app = install(dir.path());
    let source = multichannel_m4a(dir.path());
    let stems = dir.path().join("track.stems");

    let (status, _, err) = run_with(
        &[
            "engine-stem-cli",
            "encrypt",
            source.to_str().unwrap(),
            stems.to_str().unwrap(),
        ],
        Mode::Agent,
        false,
        Some(&app),
    );
    assert_eq!(status, 0, "{err}");

    let outdir = dir.path().join("stems-out");
    let (status, out, err) = run_with(
        &[
            "engine-stem-cli",
            "--verbose",
            "extract",
            stems.to_str().unwrap(),
            "-o",
            outdir.to_str().unwrap(),
            "--format",
            "wav",
        ],
        Mode::Human,
        false,
        Some(&app),
    );
    assert_eq!(status, 0, "{err}");
    assert!(out.contains("  - ") && out.contains("vocals.wav"));
    for stem in ["vocals", "drums", "bass", "other"] {
        let path = outdir.join(format!("{stem}.wav"));
        assert!(
            std::fs::metadata(&path).unwrap().len() > 0,
            "missing {stem}"
        );
    }

    // Cancellation requested before FFmpeg returns ends the extraction.
    let (status, _, _) = run_with(
        &[
            "engine-stem-cli",
            "extract",
            stems.to_str().unwrap(),
            "-o",
            dir.path().join("cancelled").to_str().unwrap(),
        ],
        Mode::Agent,
        true,
        Some(&app),
    );
    assert_eq!(status, 130);
}

#[test]
fn extract_missing_ffmpeg_reports_the_manual_command() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    let app = install(dir.path());
    let plain = testfixture::stems_container(&[
        b"\x20 plain frame!!!".as_slice(),
        b"\x20 plain frame..".as_slice(),
    ]);
    let input = dir.path().join("plain.m4a");
    std::fs::write(&input, &plain).unwrap();

    // Point PATH at an empty directory so FFmpeg cannot be found.
    let empty = dir.path().join("empty-path");
    std::fs::create_dir(&empty).unwrap();
    let previous = std::env::var_os("PATH");
    unsafe { std::env::set_var("PATH", &empty) };
    let (status, _, err) = run_with(
        &["engine-stem-cli", "extract", input.to_str().unwrap()],
        Mode::Human,
        false,
        Some(&app),
    );
    if let Some(previous) = previous {
        unsafe { std::env::set_var("PATH", previous) };
    }
    assert_eq!(status, 1);
    assert!(err.contains("To extract stems manually, run:"));
    assert!(err.contains("FFmpeg executable not found"));
}

#[test]
fn generate_prints_dry_runs_encrypts_and_reports_model_failures() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    let app = install(dir.path());
    let plain = testfixture::stems_container(&[
        b"0123456789abcdef".as_slice(),
        b"fedcba9876543210".as_slice(),
    ]);
    let input = dir.path().join("track.m4a");
    std::fs::write(&input, &plain).unwrap();
    let file = input.to_str().unwrap();

    let (status, out, _) = run_with(
        &["engine-stem-cli", "generate", file, "--dry-run"],
        Mode::Agent,
        false,
        Some(&app),
    );
    assert_eq!(status, 0);
    assert!(out.contains("dry_run: generate") && out.contains("bitrate: 640k"));

    let (status, out, _) = run_with(
        &[
            "engine-stem-cli",
            "generate",
            file,
            "--dry-run",
            "--model",
            "model.onnx",
        ],
        Mode::Human,
        false,
        Some(&app),
    );
    assert_eq!(status, 0);
    assert!(out.contains("ONNX Model Inference (model.onnx)"));

    // Without a model, generate encrypts the prepared input; verbose prints the plan.
    let (status, out, err) = run_with(
        &["engine-stem-cli", "--verbose", "generate", file],
        Mode::Human,
        false,
        Some(&app),
    );
    assert_eq!(status, 0, "{err}");
    assert!(out.contains("Generating Engine DJ .stems file:"));
    assert!(out.contains("Target Audio Quality"));
    assert!(dir.path().join("track.stems").is_file());

    // A missing model file is rejected before touching the runtime.
    let (status, _, err) = run_with(
        &[
            "engine-stem-cli",
            "generate",
            "-f",
            file,
            "-m",
            "absent.onnx",
        ],
        Mode::Agent,
        false,
        Some(&app),
    );
    assert_eq!(status, 1);
    assert!(err.contains("does not exist"));

    // A present model drives the ONNX runtime, which is unavailable in tests.
    let model = dir.path().join("model.onnx");
    std::fs::write(&model, b"not a real model").unwrap();
    let (status, _, err) = run_with(
        &[
            "engine-stem-cli",
            "generate",
            "-f",
            file,
            "-m",
            model.to_str().unwrap(),
        ],
        Mode::Agent,
        false,
        Some(&app),
    );
    assert_eq!(status, 1);
    assert!(err.contains("ONNX"));
}

#[test]
fn cancellation_and_writer_failures_are_reported_once() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    let app = install(dir.path());
    let plain = testfixture::stems_container(&[
        b"0123456789abcdef".as_slice(),
        b"fedcba9876543210".as_slice(),
    ]);
    let input = dir.path().join("song.m4a");
    std::fs::write(&input, &plain).unwrap();

    let (status, _out, err) = run_with(
        &[
            "engine-stem-cli",
            "encrypt",
            input.to_str().unwrap(),
            dir.path().join("out.stems").to_str().unwrap(),
        ],
        Mode::Agent,
        true,
        Some(&app),
    );
    assert_eq!(status, 130);
    assert_eq!(err.lines().count(), 1);
    assert!(err.contains("conversion cancelled"));

    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("output unavailable"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    for args in [
        vec!["engine-stem-cli", "skill"],
        vec!["engine-stem-cli", "--version"],
    ] {
        let mut errors = Vec::new();
        let status = engine_stem_cli::entry(
            args.iter().map(OsString::from),
            &mut Broken,
            &mut errors,
            Mode::Agent,
            &AtomicBool::new(false),
        );
        assert_eq!(status, 1);
        assert_eq!(String::from_utf8(errors).unwrap().lines().count(), 1);
    }
}

#[test]
fn native_binary_reports_version_and_agent_alert() {
    let output = Command::new(env!("CARGO_BIN_EXE_engine-stem-cli"))
        .arg("--version")
        .env("AGENT", "1")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"v1.1.0\n");
    assert!(output.stderr.is_empty());

    let output = Command::new(env!("CARGO_BIN_EXE_engine-stem-cli"))
        .arg("--help")
        .env("AGENT", "yes")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stdout.starts_with(b"ALERT:"));
}

#[test]
fn skill_documents_the_live_command_tree() {
    let guide = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/skills/engine-stem-cli/SKILL.md"
    ))
    .unwrap();
    assert!(guide.lines().any(|line| line == "name: engine-stem-cli"));
    let missing = cli_command_kit::skill_omissions(
        &engine_stem_cli::command(),
        &engine_stem_cli::help_options(),
        &guide,
    );
    assert!(missing.is_empty(), "{missing:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn native_sigint_cancels_before_publishing_the_output() {
    use std::os::unix::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let app = install(dir.path());
    let fifo = dir.path().join("input.m4a");
    let output = dir.path().join("target.stems");
    std::fs::write(&output, b"existing").unwrap();
    rustix::fs::mkfifoat(
        rustix::fs::CWD,
        &fifo,
        rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
    )
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_engine-stem-cli"))
        .args(["encrypt", "-f"])
        .arg(&fifo)
        .arg(&output)
        .env("ENGINE_DJ_APP_PATH", &app)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut writer = loop {
        match std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
            .open(&fifo)
        {
            Ok(writer) => break writer,
            Err(error) => {
                if std::time::Instant::now() >= deadline || child.try_wait().unwrap().is_some() {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("child did not open the FIFO: {error}");
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let state = std::fs::read_to_string(format!("/proc/{}/wchan", child.id())).unwrap();
        if state.trim().ends_with("pipe_read") {
            break;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("child did not enter the input read: {state}");
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    rustix::process::kill_process(
        rustix::process::Pid::from_child(&child),
        rustix::process::Signal::INT,
    )
    .unwrap();
    writer
        .write_all(&testfixture::stems_container(&[
            b"0123456789abcdef",
            b"fedcba9876543210",
        ]))
        .unwrap();
    drop(writer);
    let result = child.wait_with_output().unwrap();
    assert_eq!(result.status.code(), Some(130));
    let errors = String::from_utf8(result.stderr).unwrap();
    assert_eq!(errors.lines().count(), 1);
    assert!(errors.contains("conversion cancelled"));
    assert_eq!(std::fs::read(&output).unwrap(), b"existing");
}
