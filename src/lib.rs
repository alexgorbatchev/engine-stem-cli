//! Inspects, decrypts, encrypts, and extracts Engine DJ stem containers.
mod commands;
mod model;
mod output;

use anyhow::Result;
use cli_command_kit::{
    HelpOptions, Mode,
    clap::{Arg, ArgAction, ArgMatches, Command, value_parser},
    display_message,
};
use std::{ffi::OsString, io::Write, path::PathBuf, sync::atomic::AtomicBool};

/// The released version, spelled like the release tag.
pub const VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));

fn path(id: &'static str, value: &'static str, help: &'static str) -> Arg {
    Arg::new(id)
        .value_name(value)
        .value_parser(value_parser!(PathBuf))
        .help(help)
}

fn flag(id: &'static str, help: &'static str) -> Arg {
    Arg::new(id).long(id).action(ArgAction::SetTrue).help(help)
}

fn output_path(help: &'static str) -> Arg {
    path("output", "path", help).long("output").short('o')
}

fn force() -> Arg {
    flag("force", "Overwrite existing output file").short('f')
}

pub fn command() -> Command {
    Command::new("engine-stem-cli")
        .about("Engine DJ stems audio file utility")
        .args_override_self(true)
        .arg(
            flag("version", "Show version and build information")
                .short('v')
                .exclusive(true),
        )
        .arg(flag("verbose", "Enable verbose diagnostic logging").global(true))
        .arg(
            flag("quiet", "Suppress non-error output")
                .short('q')
                .global(true),
        )
        .subcommand(
            Command::new("info")
                .about("Inspect audio file metadata and stem properties")
                .arg(path("input", "file", "Container to inspect").required(true))
                .arg(flag("json", "Output metadata in JSON format")),
        )
        .subcommand(
            Command::new("decrypt")
                .about("Decrypt an Engine DJ .stems file to standard audio format")
                .arg(path("input", "input.stems", "Encrypted container").required(true))
                .arg(path(
                    "destination",
                    "output.m4a",
                    "Destination; defaults to the input name with .m4a",
                ))
                .arg(output_path("Explicit output file path"))
                .arg(force()),
        )
        .subcommand(
            Command::new("encrypt")
                .about("Encrypt an 8-channel audio file to Engine DJ .stems format")
                .arg(path("input", "input.m4a", "Prepared multichannel container").required(true))
                .arg(path(
                    "destination",
                    "output.stems",
                    "Destination; defaults to the input name with .stems",
                ))
                .arg(output_path("Explicit output file path"))
                .arg(force()),
        )
        .subcommand(
            Command::new("extract")
                .about("Extract 4 stereo stems (vocals, drums, bass, other) via FFmpeg")
                .arg(path("input", "file", "Container to split").required(true))
                .arg(path(
                    "destination",
                    "output-dir",
                    "Directory; defaults to <input-name>-stems in the working directory",
                ))
                .arg(
                    path("output-dir", "path", "Output directory for stems")
                        .long("output-dir")
                        .short('o'),
                )
                .arg(
                    Arg::new("format")
                        .long("format")
                        .value_name("format")
                        .default_value("wav")
                        .help("Output audio format (wav or m4a)"),
                )
                .arg(flag("dry-run", "Print FFmpeg command without executing")),
        )
        .subcommand(
            Command::new("generate")
                .about("Generate an Engine DJ .stems file from a source audio track")
                .arg(path("input", "input-track", "Prepared multichannel container").required(true))
                .arg(path(
                    "destination",
                    "output.stems",
                    "Destination; defaults to the input name with .stems",
                ))
                .arg(output_path("Explicit output .stems file path"))
                .arg(
                    path("model", "path", "Path to ONNX model file (.onnx)")
                        .long("model")
                        .short('m'),
                )
                .arg(
                    Arg::new("bitrate")
                        .long("bitrate")
                        .short('b')
                        .value_name("rate")
                        .default_value("640k")
                        .help("Total AAC audio bitrate (accepted but not applied)"),
                )
                .arg(force())
                .arg(flag(
                    "dry-run",
                    "Print generation pipeline summary without executing",
                )),
        )
}

pub fn help_options() -> HelpOptions {
    HelpOptions {
        skill: Some(
            cli_command_kit::SkillSource::new("alexgorbatchev/engine-stem-cli", "main")
                .expect("the fixed skill source names a GitHub repository"),
        ),
        ..Default::default()
    }
}

fn perform(
    matches: &ArgMatches,
    root: &mut Command,
    options: &HelpOptions,
    context: &mut commands::Context,
) -> Result<()> {
    if cli_command_kit::write_completion(root, matches, &mut context.out)?
        || cli_command_kit::write_skill(root, matches, options, &mut context.out)?
    {
        return Ok(());
    }
    if matches.get_flag("version") {
        writeln!(context.out, "{VERSION}")?;
        return Ok(());
    }
    match matches.subcommand() {
        Some(("info", matches)) => commands::info(matches, context),
        Some(("decrypt", matches)) => {
            commands::convert(matches, context, engine_stems::Operation::Decrypt)
        }
        Some(("encrypt", matches)) => {
            commands::convert(matches, context, engine_stems::Operation::Encrypt)
        }
        Some(("extract", matches)) => commands::extract(matches, context),
        Some(("generate", matches)) => commands::generate(matches, context),
        _ => Ok(write!(context.out, "{}", root.render_help())?),
    }
}

/// Runs the CLI and returns its exit status.
pub fn entry(
    args: impl IntoIterator<Item = OsString>,
    output: &mut dyn Write,
    diagnostics: &mut dyn Write,
    mode: Mode,
    cancel: &AtomicBool,
) -> u8 {
    let options = help_options();
    let mut root =
        cli_command_kit::setup(command(), mode, &options).expect("valid static command tree");
    let result = match root.try_get_matches_from_mut(args) {
        Ok(matches) => {
            let mut context = commands::Context {
                out: output,
                err: diagnostics,
                mode,
                cancel,
                quiet: matches.get_flag("quiet"),
                verbose: matches.get_flag("verbose"),
            };
            perform(&matches, &mut root, &options, &mut context)
        }
        Err(error) if !error.use_stderr() => output
            .write_all(error.to_string().as_bytes())
            .map_err(Into::into),
        Err(error) => {
            // Nothing can report a failure to write diagnostics.
            let _ = write!(diagnostics, "{error}");
            return 1;
        }
    };
    match result {
        Ok(()) => 0,
        Err(error) => {
            let message = display_message(&format!("{error:#}"));
            let _ = output::error(diagnostics, mode, &message);
            if error.is::<engine_stems::Cancelled>() {
                130
            } else {
                1
            }
        }
    }
}
