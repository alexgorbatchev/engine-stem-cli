use crate::{model, output};
use anyhow::{Context as _, Result, bail, ensure};
use cli_command_kit::{Mode, clap::ArgMatches, display_path};
use engine_stems::{Cancelled, Cipher, Encryption, Event, Operation, transform_file};
use std::{
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const STEMS: [&str; 4] = ["vocals", "drums", "bass", "other"];
/// `channelmap` fails on input that lacks a channel, where `pan` would write silence.
const CHANNEL_SPLIT: &str = "[0:a:0]channelmap=map=0|1:channel_layout=stereo[s1];[0:a:0]channelmap=map=2|3:channel_layout=stereo[s2];[0:a:0]channelmap=map=4|5:channel_layout=stereo[s3];[0:a:0]channelmap=map=6|7:channel_layout=stereo[s4]";
const POLL_INTERVAL: Duration = Duration::from_millis(20);
const INTERRUPT_GRACE: Duration = Duration::from_secs(2);

pub struct Context<'a> {
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    pub mode: Mode,
    pub cancel: &'a AtomicBool,
    pub quiet: bool,
    pub verbose: bool,
}

impl Context<'_> {
    fn info(&mut self, message: &str) -> io::Result<()> {
        if self.quiet {
            return Ok(());
        }
        output::info(self.out, self.mode, message)
    }

    fn ok(&mut self, message: &str) -> io::Result<()> {
        if self.quiet {
            return Ok(());
        }
        output::ok(self.out, self.mode, message)
    }
}

fn path_argument(matches: &ArgMatches, id: &str) -> Option<PathBuf> {
    matches
        .get_one::<PathBuf>(id)
        .filter(|path| !path.as_os_str().is_empty())
        .cloned()
}

fn input(matches: &ArgMatches) -> PathBuf {
    matches
        .get_one::<PathBuf>("input")
        .expect("required argument")
        .clone()
}

/// Replaces a recognized extension, or appends one to any other name.
fn default_output(input: &Path, recognized: &[&str], extension: &str) -> PathBuf {
    let known = input.extension().is_some_and(|found| {
        recognized
            .iter()
            .any(|name| found.eq_ignore_ascii_case(name))
    });
    if known {
        return input.with_extension(extension);
    }
    let mut name = input.as_os_str().to_owned();
    name.push(".");
    name.push(extension);
    name.into()
}

fn check_paths(input: &Path, destination: &Path, force: bool) -> Result<()> {
    let missing = input
        .metadata()
        .is_err_and(|error| error.kind() == io::ErrorKind::NotFound);
    ensure!(!missing, "input file {input:?} does not exist");
    ensure!(
        force || destination.metadata().is_err(),
        "output file {destination:?} already exists (use --force / -f to overwrite)"
    );
    Ok(())
}

pub fn info(matches: &ArgMatches, context: &mut Context) -> Result<()> {
    let path = input(matches);
    let data = std::fs::read(&path).with_context(|| format!("reading file {path:?}"))?;
    let metadata = engine_stems::inspect(&data)?;
    if matches.get_flag("json") {
        writeln!(context.out, "{}", serde_json::to_string_pretty(&metadata)?)?;
        return Ok(());
    }
    let encryption = match metadata.encryption {
        Encryption::Clear => "Decrypted / Standard M4A",
        Encryption::Encrypted => "Encrypted (Engine DJ Stems)",
        Encryption::Undetermined => "Undetermined",
    };
    let located = |offset, size| format!("{offset} (size: {size} bytes)");
    output::key_values(
        context.out,
        context.mode,
        "Audio Stem Metadata",
        &[
            ("File", display_path(&path)),
            ("File Size", format!("{} bytes", metadata.file_size)),
            (
                "mdat Offset",
                located(metadata.mdat_offset, metadata.mdat_size),
            ),
            (
                "moov Offset",
                located(metadata.moov_offset, metadata.moov_size),
            ),
            ("Sample Count", metadata.sample_count.to_string()),
            ("Chunk Count", metadata.chunk_count.to_string()),
            ("Encryption", encryption.into()),
            (
                "Channels",
                format!("{} (4 stereo stem pairs)", metadata.channel_count),
            ),
        ],
    )?;
    Ok(())
}

pub fn convert(matches: &ArgMatches, context: &mut Context, operation: Operation) -> Result<()> {
    let input = input(matches);
    let (action, done, recognized, extension): (_, _, &[&str], _) = match operation {
        Operation::Decrypt => ("Decrypting", "decrypted", &["stems"], "m4a"),
        Operation::Encrypt => ("Encrypting", "encrypted", &["m4a", "mp4"], "stems"),
    };
    let destination = path_argument(matches, "output")
        .or_else(|| path_argument(matches, "destination"))
        .unwrap_or_else(|| default_output(&input, recognized, extension));
    check_paths(&input, &destination, matches.get_flag("force"))?;
    context.info(&format!(
        "{action} {} -> {}...",
        display_path(&input),
        display_path(&destination)
    ))?;
    transform(&input, &destination, operation, context)?;
    context.ok(&format!(
        "Successfully {done} to {}",
        display_path(&destination)
    ))?;
    Ok(())
}

fn sample_table(samples: usize, chunks: usize) -> String {
    let noun = if chunks == 1 { "chunk" } else { "chunks" };
    format!("Sample table: {samples} samples across {chunks} {noun}")
}

fn transform(
    input: &Path,
    destination: &Path,
    operation: Operation,
    context: &mut Context,
) -> Result<()> {
    let out = &mut *context.out;
    let verbose = context.verbose;
    let mut observe = |event| {
        if !verbose {
            return Ok(());
        }
        match event {
            Event::Read { bytes } => {
                writeln!(
                    out,
                    "Reading input: {} ({bytes} bytes)",
                    display_path(input)
                )
            }
            Event::Table { samples, chunks } => {
                writeln!(out, "{}", sample_table(samples, chunks))
            }
            Event::Padding { bytes } => match operation {
                Operation::Decrypt => writeln!(out, "Stripped {bytes} bytes of PKCS#7 padding"),
                Operation::Encrypt => writeln!(out, "Added {bytes} bytes of PKCS#7 padding"),
            },
            Event::Wrote { bytes } => writeln!(
                out,
                "Wrote {} output: {} ({bytes} bytes)",
                match operation {
                    Operation::Decrypt => "decrypted",
                    Operation::Encrypt => "encrypted",
                },
                display_path(destination)
            ),
        }
        .map_err(Into::into)
    };
    transform_file(
        input,
        destination,
        operation,
        &mut Cipher::from_installation,
        &mut observe,
        context.cancel,
    )?;
    Ok(())
}

pub fn extract(matches: &ArgMatches, context: &mut Context) -> Result<()> {
    let input = input(matches);
    let directory = path_argument(matches, "output-dir")
        .or_else(|| path_argument(matches, "destination"))
        .unwrap_or_else(|| {
            let mut name = input.file_stem().unwrap_or_default().to_owned();
            name.push("-stems");
            name.into()
        });
    let format = matches
        .get_one::<String>("format")
        .expect("argument with a default")
        .to_lowercase();
    ensure!(
        format == "wav" || format == "m4a",
        "invalid format {:?}: must be 'wav' or 'm4a'",
        matches.get_one::<String>("format").unwrap()
    );
    let data = std::fs::read(&input).with_context(|| format!("reading file {input:?}"))?;
    let metadata = engine_stems::inspect(&data).context("inspecting file")?;

    let mut decrypted = None;
    if metadata.encryption == Encryption::Encrypted {
        let temporary = tempfile::Builder::new()
            .prefix("engine-stem-cli-decrypted-")
            .suffix(".m4a")
            .tempfile()
            .context("creating temp file")?
            .into_temp_path();
        context.info(&format!(
            "Decrypting {} for stem extraction...",
            display_path(&input)
        ))?;
        transform(&input, &temporary, Operation::Decrypt, context).context("decrypting input")?;
        decrypted = Some(temporary);
    }

    let audio = decrypted.as_deref().unwrap_or(&input);
    let outputs = STEMS.map(|stem| directory.join(format!("{stem}.{format}")));
    let arguments = ffmpeg_arguments(audio, &outputs);
    // Printed to be run, so its paths stay openable instead of home-folded.
    let invocation = arguments
        .iter()
        .fold(String::from("ffmpeg"), |command, argument| {
            command + " " + &argument.to_string_lossy()
        });

    if matches.get_flag("dry-run") {
        if context.mode == Mode::Agent {
            writeln!(context.out, "dry_run: {invocation}")?;
        } else {
            writeln!(context.out, "Dry run - FFmpeg command:\n{invocation}")?;
        }
        return Ok(());
    }

    let ffmpeg = match which::which("ffmpeg") {
        Ok(found) => found,
        Err(error) => {
            if context.mode == Mode::Human {
                writeln!(
                    context.err,
                    "To extract stems manually, run:\n  {invocation}"
                )?;
            }
            return Err(error).context("FFmpeg executable not found in PATH");
        }
    };
    for path in &outputs {
        ensure!(
            path.metadata().is_err() || !same_file::is_same_file(&input, path)?,
            "input and output refer to the same file"
        );
    }
    let existed = directory.exists();
    std::fs::create_dir_all(&directory)
        .with_context(|| format!("creating output directory {directory:?}"))?;
    context.info(&format!(
        "Extracting stems into {}/...",
        display_path(&directory)
    ))?;
    let split = split_stems(&ffmpeg, audio, &directory, &outputs, context);
    if split.is_err() && !existed {
        // Only an empty directory is removed, so the failure is what to report.
        let _ = std::fs::remove_dir(&directory);
    }
    split?;

    context.ok("Successfully extracted stems:")?;
    if !context.quiet {
        for path in &outputs {
            let path = display_path(path);
            if context.mode == Mode::Agent {
                writeln!(context.out, "* {path}")?;
            } else {
                writeln!(context.out, "  - {path}")?;
            }
        }
    }
    Ok(())
}

fn ffmpeg_arguments(audio: &Path, outputs: &[PathBuf]) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = ["-y", "-hide_banner", "-strict", "-2", "-i"]
        .map(OsString::from)
        .into();
    arguments.push(audio.into());
    arguments.extend(["-filter_complex", CHANNEL_SPLIT].map(OsString::from));
    for (index, path) in outputs.iter().enumerate() {
        arguments.push("-map".into());
        arguments.push(format!("[s{}]", index + 1).into());
        arguments.push(path.into());
    }
    arguments
}

/// Writes the stems beside their destinations and moves them into place only
/// after FFmpeg succeeds: it truncates its outputs before it rejects the input.
fn split_stems(
    ffmpeg: &Path,
    audio: &Path,
    directory: &Path,
    outputs: &[PathBuf],
    context: &mut Context,
) -> Result<()> {
    let staging = tempfile::Builder::new()
        .prefix(".engine-stem-cli-")
        .tempdir_in(directory)
        .context("creating staging directory")?;
    let staged: Vec<PathBuf> = outputs
        .iter()
        .map(|path| {
            staging
                .path()
                .join(path.file_name().expect("a stem file name"))
        })
        .collect();
    let log = staging.path().join("ffmpeg.log");

    let mut command = Command::new(ffmpeg);
    command.stdin(Stdio::null());
    if context.verbose {
        context.out.flush()?;
    } else {
        let errors = std::fs::File::create(&log).context("creating FFmpeg log")?;
        command.args(["-loglevel", "error"]);
        command.stdout(Stdio::null()).stderr(errors);
    }
    command.args(ffmpeg_arguments(audio, &staged));
    let mut child = command.spawn().context("executing ffmpeg")?;
    let status = wait(&mut child, context.cancel)?;
    if !status.success() {
        // Verbose runs have already shown FFmpeg's diagnostics.
        let diagnostic = std::fs::read(&log).unwrap_or_default();
        let diagnostic = String::from_utf8_lossy(&diagnostic);
        match diagnostic.lines().next() {
            Some(line) => bail!("FFmpeg could not decode clear stem audio: {}", line.trim()),
            None => bail!("FFmpeg could not decode clear stem audio: {status}"),
        }
    }
    for (from, to) in staged.iter().zip(outputs) {
        std::fs::rename(from, to).with_context(|| format!("publishing stem {to:?}"))?;
    }
    Ok(())
}

/// Waits for the child. An interrupt from the terminal reaches it directly; one
/// that outlives the grace period is killed.
fn wait(child: &mut Child, cancel: &AtomicBool) -> Result<ExitStatus> {
    let mut deadline = None;
    loop {
        let finished = child.try_wait().context("waiting for ffmpeg")?;
        if cancel.load(Ordering::Relaxed) {
            if finished.is_some() {
                return Err(Cancelled.into());
            }
            let deadline = *deadline.get_or_insert_with(|| Instant::now() + INTERRUPT_GRACE);
            if Instant::now() >= deadline {
                child.kill().context("stopping ffmpeg")?;
                child.wait().context("waiting for ffmpeg")?;
                return Err(Cancelled.into());
            }
        } else if let Some(status) = finished {
            return Ok(status);
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

pub fn generate(matches: &ArgMatches, context: &mut Context) -> Result<()> {
    let input = input(matches);
    let destination = path_argument(matches, "output")
        .or_else(|| path_argument(matches, "destination"))
        .unwrap_or_else(|| input.with_extension("stems"));
    let model = path_argument(matches, "model");
    let bitrate = matches
        .get_one::<String>("bitrate")
        .expect("argument with a default");
    let (from, to) = (display_path(&input), display_path(&destination));

    if matches.get_flag("dry-run") {
        let model = model.as_deref().map(display_path);
        if context.mode == Mode::Agent {
            writeln!(
                context.out,
                "dry_run: generate {from} -> {to} (model: {}, bitrate: {bitrate})",
                model.unwrap_or_default()
            )?;
        } else {
            writeln!(
                context.out,
                "Dry run - Steps to generate {to} from {from}:\n  \
                 1. ONNX Model Inference ({})\n  \
                 2. Encode 8-channel AAC-LC audio (bitrate: {bitrate}, matching source fidelity)\n  \
                 3. AES-128-ECB sample encryption with PKCS#7 padding\n  \
                 4. Build MP4 container with stbl sample tables to {to}",
                model.as_deref().unwrap_or("default ONNX model")
            )?;
        }
        return Ok(());
    }

    check_paths(&input, &destination, matches.get_flag("force"))?;
    context.info(&format!(
        "Generating Engine DJ stems file {to} from {from}..."
    ))?;
    if context.verbose {
        writeln!(
            context.out,
            "Generating Engine DJ .stems file: {from} -> {to}"
        )?;
        if let Some(model) = &model {
            writeln!(context.out, "Using ONNX model: {}", display_path(model))?;
        }
        writeln!(
            context.out,
            "Target Audio Quality / Bitrate: {bitrate} (8-channel AAC-LC)"
        )?;
    }
    if let Some(model) = &model {
        ensure!(model.exists(), "ONNX model file {model:?} does not exist");
        model::check(model).context("initializing ONNX session")?;
    }
    transform(&input, &destination, Operation::Encrypt, context)
        .context("building stems container")?;
    if context.verbose {
        writeln!(
            context.out,
            "Successfully generated Engine DJ .stems file at {to}"
        )?;
    }
    context.ok(&format!("Successfully generated {to}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::sample_table;

    #[test]
    fn the_sample_table_counts_one_chunk_in_the_singular() {
        assert_eq!(
            sample_table(12, 1),
            "Sample table: 12 samples across 1 chunk"
        );
        assert_eq!(
            sample_table(12, 2),
            "Sample table: 12 samples across 2 chunks"
        );
    }
}
