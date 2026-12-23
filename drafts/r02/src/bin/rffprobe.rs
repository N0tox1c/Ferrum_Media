#![forbid(unsafe_code)]
use std::{io::Write, process::ExitCode};

fn main() -> ExitCode {
    match fm_r02_draft::cli::rffprobe(std::env::args_os().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let _ = writeln!(std::io::stderr().lock(), "rffprobe: {e}");
            ExitCode::FAILURE
        }
    }
}
