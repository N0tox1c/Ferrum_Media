#![forbid(unsafe_code)]
use fm_foundation::fixture::pcm_wav;
use std::{env, io::{self, Write}, process::ExitCode};

fn run() -> Result<(), (u8, String)> {
    let mut args = env::args_os().skip(1);
    let usage = || (2, String::from("usage: fm-make-fixture RATE CHANNELS FRAMES > fixture.wav"));
    let mut next = || args.next().and_then(|v| v.to_str()?.parse::<u32>().ok()).ok_or_else(usage);
    let rate = next()?;
    let channels = u16::try_from(next()?).map_err(|_| usage())?;
    let frames = next()?;
    if args.next().is_some() { return Err(usage()); }
    let wave = pcm_wav(rate, channels, frames).map_err(|e| (if e.kind() == io::ErrorKind::InvalidInput {2} else {1}, e.to_string()))?;
    let mut sink = io::stdout().lock();
    sink.write_all(&wave).and_then(|()| sink.flush()).map_err(|e| (1, e.to_string()))
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, message)) => { eprintln!("{message}"); ExitCode::from(code) }
    }
}
