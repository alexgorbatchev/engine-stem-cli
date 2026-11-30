use cli_command_kit::Mode;
use signal_hook::consts::{SIGINT, SIGTERM};
use std::{
    io,
    process::ExitCode,
    sync::{Arc, atomic::AtomicBool},
};

fn main() -> ExitCode {
    let cancel = Arc::new(AtomicBool::new(false));
    let mode = Mode::from_env();
    for signal in [SIGINT, SIGTERM] {
        if let Err(error) = signal_hook::flag::register(signal, Arc::clone(&cancel)) {
            let label = if mode == Mode::Agent {
                "ERR:"
            } else {
                "[ERROR]"
            };
            eprintln!("{label} installing interrupt handler: {error}");
            return ExitCode::FAILURE;
        }
    }
    engine_stem_cli::entry(
        std::env::args_os(),
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
        mode,
        &cancel,
    )
    .into()
}
