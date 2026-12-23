#![forbid(unsafe_code)]
use fm_foundation::Digest;
use std::{
    env,
    fs::{self, File},
    path::Path,
    process::{Command, ExitCode, Stdio},
};

/// R00 host-tool digest comparison. The input must be a stable regular
/// file in a trusted staging directory. This is not signature verification.
fn run() -> Result<(), (u8, String)> {
    let mut args = env::args_os().skip(1);
    let usage = || (2, String::from("usage: fm-check-reference EXPECTED_SHA256 ARCHIVE"));
    let expected = args.next().ok_or_else(usage)?;
    let path = args.next().ok_or_else(usage)?;
    if args.next().is_some() {
        return Err(usage());
    }
    let expected: Digest = expected
        .to_str()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| (2, "expected 64 hex digits".into()))?;
    let p = Path::new(&path);
    if !fs::symlink_metadata(p).map_err(|e| (3, e.to_string()))?.file_type().is_file() {
        return Err((3, "expected regular file".into()));
    }
    let f = File::open(p).map_err(|e| (3, e.to_string()))?;
    if !f.metadata().map_err(|e| (3, e.to_string()))?.is_file() {
        return Err((3, "expected regular file".into()));
    }
    let out = Command::new("sha256sum")
        .stdin(Stdio::from(f))
        .output()
        .map_err(|e| (3, e.to_string()))?;
    if !out.status.success() {
        return Err((3, "host sha256sum failed".into()));
    }
    let actual: Digest = std::str::from_utf8(&out.stdout)
        .ok()
        .and_then(|s| s.strip_suffix("  -\n").or_else(|| s.strip_suffix(" *-\n")))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| (3, String::from("bad host digest output")))?;
    if actual != expected {
        return Err((1, format!("digest mismatch: expected {expected}, observed {actual}")));
    }
    println!("sha256 {actual}: MATCH");
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err((code, message)) => {
            eprintln!("{message}");
            ExitCode::from(code)
        }
    }
}
