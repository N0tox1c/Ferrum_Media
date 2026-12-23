//! Small native CLI for the isolated WAV/PCM profile, not FFmpeg command compatibility.
//! Local output requires a caller-controlled directory supporting hard links: no
//! overwrite fallback, no crash durability guarantee. A killed process may leave a
//! private staging directory. Standard output is a stream and cannot be rolled back.
use crate::{dsp::ResampleMode, pipeline, plan::{self, JobSpec}};
use fm_core::cancellation::{CancellationSource, CancellationToken};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const ENCODE_USAGE: &str =
    "rffmpeg -i <WAV|-> [-ar HZ] [-c:a pcm_s16le] [--resampler linear|bandlimited] [--allow-metadata-loss] [--timeout-ms 0..86400000] [--explain-plan] [--] <WAV|->";
pub const PROBE_USAGE: &str = "rffprobe [-i] <WAV|->  (header-only JSON; payload not verified)";

type Outcome<T> = Result<T, String>;

#[derive(Debug)]
struct Encode { input: OsString, output: OsString, spec: JobSpec, timeout_ms: Option<u64>, explain: bool }

fn looks_like_option(value: &OsStr) -> bool {
    value != OsStr::new("-") && value.as_encoded_bytes().starts_with(b"-")
}

fn file_arg(value: Option<OsString>, name: &str, literal: bool) -> Outcome<OsString> {
    let v = value.ok_or_else(|| format!("missing {name}"))?;
    if v.is_empty() || (!literal && looks_like_option(&v)) {
        return Err(format!("invalid {name}: {v:?} (use a path such as ./-name for a leading dash)"));
    }
    Ok(v)
}

fn parse_encode(mut it: impl Iterator<Item=OsString>) -> Outcome<Encode> {
    if it.next().as_deref() != Some(OsStr::new("-i")) { return Err(ENCODE_USAGE.into()); }
    let input = file_arg(it.next(), "input after -i", false)?;
    let mut spec = JobSpec::default();
    let mut saw_codec = false;
    let mut timeout_ms = None;
    let mut resampler_seen = false;
    let mut explain = false;
    let output = loop {
        let v = it.next().ok_or("missing output")?;
        match v.to_str() {
            Some("-c:a") if !saw_codec => {
                if it.next().as_deref() != Some(OsStr::new("pcm_s16le")) {
                    return Err("this profile supports only -c:a pcm_s16le".into());
                }
                saw_codec = true;
            }
            Some("-ar") if spec.output_rate.is_none() => {
                let rate = it.next().and_then(|v| v.to_str().and_then(|s| {
                    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) { return None; }
                    s.parse::<u32>().ok().filter(|n| *n > 0)
                })).ok_or("-ar requires a positive integer in Hz")?;
                spec.output_rate = Some(rate);
            }
            Some("--resampler") if !resampler_seen => {
                let mode = it.next().ok_or("--resampler requires linear or bandlimited")?;
                spec.resample_mode = match mode.to_str() {
                    Some("linear") => ResampleMode::Linear,
                    Some("bandlimited") => ResampleMode::Bandlimited,
                    _ => return Err("--resampler requires linear or bandlimited".into()),
                };
                resampler_seen = true;
            }
            Some("--explain-plan") if !explain => explain = true,
            Some("--timeout-ms") if timeout_ms.is_none() => {
                let ms = it.next().and_then(|v| v.to_str().and_then(|s| {
                    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) { return None; }
                    s.parse::<u64>().ok().filter(|n| *n <= 86_400_000)
                })).ok_or("--timeout-ms requires integer milliseconds from 0 to 86400000")?;
                timeout_ms = Some(ms);
            }
            Some("--allow-metadata-loss") if !spec.allow_metadata_loss => spec.allow_metadata_loss = true,
            Some("--") => break file_arg(it.next(), "output after --", true)?,
            _ if looks_like_option(&v) => return Err(format!("unsupported or repeated option: {v:?}")),
            _ => break file_arg(Some(v), "output", false)?,
        }
    };
    if it.next().is_some() { return Err("unexpected argument after the single output".into()); }
    Ok(Encode { input, output, spec, timeout_ms, explain })
}

fn parse_probe(mut it: impl Iterator<Item=OsString>) -> Outcome<OsString> {
    let first = it.next();
    let path = if first.as_deref() == Some(OsStr::new("-i")) { it.next() } else { first };
    let path = file_arg(path, "probe input", false)?;
    if it.next().is_some() { return Err(PROBE_USAGE.into()); }
    Ok(path)
}

static SEQ: AtomicU64 = AtomicU64::new(0);

/// Reserve a private same-parent directory, never truncate a pre-existing inode.
/// The caller controls this directory tree (not a sandbox for hostile path races).
fn private_dir(parent: &Path) -> io::Result<PathBuf> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)] { use std::os::unix::fs::DirBuilderExt; builder.mode(0o700); }
    for _ in 0..64 {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!(".fm-r02-{}-{n}.tmp", std::process::id()));
        match builder.create(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "temporary name collision limit"))
}

struct Stage { dir: PathBuf, temp: PathBuf, active: bool }
impl Stage {
    fn cleanup(&mut self) -> io::Result<()> {
        if self.active {
            match fs::remove_file(&self.temp) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            fs::remove_dir(&self.dir)?;
            self.active = false;
        }
        Ok(())
    }
}
impl Drop for Stage { fn drop(&mut self) { let _ = self.cleanup(); } }

fn stage_output<T>(dest: &Path, before_commit: impl FnOnce() -> Outcome<()>, write: impl FnOnce(&mut File) -> Outcome<T>) -> Outcome<T> {
    match fs::symlink_metadata(dest) {
        Ok(_) => return Err(format!("refusing existing output: {dest:?}")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("cannot inspect output {dest:?}: {e}")),
    }
    let parent = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let dir = private_dir(parent).map_err(|e| format!("cannot reserve staging directory: {e}"))?;
    let mut stage = Stage { temp: dir.join("payload"), dir, active: true };
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; options.mode(0o600); }
        let mut f = options.open(&stage.temp).map_err(|e| format!("cannot open staging file: {e}"))?;
        let report = write(&mut f)?;
        f.flush().and_then(|_| f.sync_all()).map_err(|e| format!("cannot finish staging file: {e}"))?;
        drop(f); // Windows may deny removal/link creation on an open handle.
        before_commit()?; // Last cooperative checkpoint before irrevocable publication.
        fs::hard_link(&stage.temp, dest).map_err(|e| format!("cannot publish new file {dest:?}: {e}"))?;
        Ok(report)
    })();
    match (result, stage.cleanup()) {
        (r, Ok(())) => r,
        (Err(e), Err(clean)) => Err(format!("{e}; staging cleanup also failed: {clean}")),
        (Ok(_), Err(e)) => Err(format!("output already published at {dest:?}; staging cleanup failed: {e}")),
    }
}

fn input<T>(arg: &OsStr, consume: impl FnOnce(&mut dyn Read) -> Outcome<T>) -> Outcome<T> {
    if arg == OsStr::new("-") { return consume(&mut io::stdin().lock()); }
    let path = Path::new(arg);
    let meta = fs::metadata(path).map_err(|e| format!("cannot inspect input {path:?}: {e}"))?;
    if !meta.is_file() { return Err(format!("expected a regular input file (use - for stdin): {path:?}")); }
    let f = File::open(path).map_err(|e| format!("cannot open input {path:?}: {e}"))?;
    consume(&mut BufReader::new(f))
}

/// The deadline is cooperative at SDK checkpoints. It cannot interrupt a
/// blocking OS read/write, and this profile does not install a signal handler.
fn job_token(ms: Option<u64>) -> Outcome<CancellationToken> {
    let deadline = ms.map(|n| Instant::now().checked_add(Duration::from_millis(n))
        .ok_or("deadline is not representable")).transpose()?;
    Ok(CancellationSource::new(deadline).token())
}

pub fn rffmpeg(args: impl Iterator<Item=OsString>) -> Outcome<()> {
    let mut it = args.peekable();
    if it.peek().map(|s| s.as_os_str()) == Some(OsStr::new("--help")) {
        it.next(); if it.next().is_some() { return Err(ENCODE_USAGE.into()); }
        return writeln!(io::stdout().lock(), "{ENCODE_USAGE}").map_err(|e| e.to_string());
    }
    let cmd = parse_encode(it)?;
    let token = job_token(cmd.timeout_ms)?;
    token.check().map_err(|e| e.to_string())?;
    if cmd.explain {
        // Header-only planning consumes at most the known header/ancillary
        // budget and never opens or creates the destination. It says
        // nothing about whether the source payload is physically present.
        let resolved = input(&cmd.input, |reader| {
            let info = pipeline::probe(reader, &token).map_err(|e| e.to_string())?;
            plan::resolve(cmd.spec, info).map_err(|e| e.to_string())
        })?;
        let source = resolved.input();
        let target = resolved.output();
        let mode = match resolved.mode() {
            ResampleMode::Linear => "linear",
            ResampleMode::Bandlimited => "bandlimited",
        };
        let nodes = resolved.stages().map(|stage| match stage {
            plan::PlanStage::ByteSource => "\"source\"",
            plan::PlanStage::WavDemux => "\"wav_demux\"",
            plan::PlanStage::Pcm16LeDecode => "\"pcm_decode\"",
            plan::PlanStage::SampleRateDsp(_) => "\"resample\"",
            plan::PlanStage::Pcm16LeEncode => "\"pcm_encode\"",
            plan::PlanStage::WavMux => "\"wav_mux\"",
            plan::PlanStage::ByteSink => "\"sink\"",
        }).join(",");
        let mut out = io::stdout().lock();
        writeln!(out, "{{\"profile\":\"riff-pcm16le\",\"header_only\":true,\"nodes\":[{}],\"input_rate\":{},\"output_rate\":{},\"channels\":{},\"input_frames\":{},\"output_frames\":{},\"skipped_chunks\":{},\"payload_budget_bytes\":{},\"resampler\":\"{}\"}}",
            nodes,source.sample_rate,target.sample_rate,source.channels,source.frames,
            target.frames,source.skipped_chunks,plan::PAYLOAD_BUDGET_BYTES,mode)
            .and_then(|_|out.flush()).map_err(|e|e.to_string())?;
        return Ok(());
    }
    input(&cmd.input, |reader| {
        let mut render = |out: &mut dyn Write| {
            pipeline::transcode(&mut *reader, out, cmd.spec, &token)
                .map_err(|f| format!("{} ({} output bytes accepted by sink)", f.error, f.output_bytes))
        };
        if cmd.output.as_os_str() == OsStr::new("-") {
            let mut out = io::stdout().lock();
            let report = render(&mut out).map_err(|e| format!("{e}; stdout cannot be rolled back"))?;
            out.flush().map_err(|e| format!("stdout flush failed after accepting {} bytes: {e}", report.output_bytes))?;
        } else {
            stage_output(Path::new(&cmd.output), || token.check().map_err(|e| e.to_string()), |f| {
                // Buffer only the unpublished staging file. The SDK counts bytes
                // accepted by this sink, not necessarily persisted; its success
                // path already flushed. Never trigger a Drop-flush after error.
                let mut buffered = BufWriter::with_capacity(64 * 1024, f);
                let result = render(&mut buffered);
                let (_, pending) = buffered.into_parts();
                match result {
                    Err(e) => Err(e),
                    Ok(report) => match pending {
                        Ok(b) if b.is_empty() => Ok(report),
                        _ => Err("SDK completed without flushing its sink".into()),
                    },
                }
            })?;
        }
        Ok(())
    })
}

pub fn rffprobe(args: impl Iterator<Item=OsString>) -> Outcome<()> {
    let mut it = args.peekable();
    if it.peek().map(|s| s.as_os_str()) == Some(OsStr::new("--help")) {
        it.next(); if it.next().is_some() { return Err(PROBE_USAGE.into()); }
        return writeln!(io::stdout().lock(), "{PROBE_USAGE}").map_err(|e| e.to_string());
    }
    let path = parse_probe(it)?;
    let token = CancellationSource::new(None).token();
    let w = input(&path, |r| pipeline::probe(r, &token).map_err(|e| e.to_string()))?;
    let mut out = io::stdout().lock();
    writeln!(out, "{{\"format\":\"wav\",\"codec\":\"pcm_s16le\",\"header_only\":true,\"sample_rate\":{},\"channels\":{},\"frames\":{},\"skipped_chunks\":{}}}",
             w.sample_rate, w.channels, w.frames, w.skipped_chunks)
        .and_then(|_| out.flush()).map_err(|e| format!("cannot write probe JSON: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn args<'a>(s: &'a [&'a str]) -> impl Iterator<Item=OsString> + 'a {
        s.iter().map(|&v| OsString::from(v))
    }

    #[test]
    fn small_profile_has_scoped_options_and_explicit_metadata_consent() {
        let c = parse_encode(args(&["-i", "-", "-c:a", "pcm_s16le", "-ar", "44100", "--allow-metadata-loss", "--", "-output"])).unwrap();
        assert_eq!(c.input.as_os_str(), OsStr::new("-"));
        assert_eq!(c.output.as_os_str(), OsStr::new("-output"));
        assert_eq!(c.spec.output_rate, Some(44100));
        assert!(c.spec.allow_metadata_loss);
        let plain = parse_encode(args(&["-i", "test.wav", "-"])).unwrap();
        assert_eq!(plain.spec.output_rate, None);
        assert!(!plain.spec.allow_metadata_loss);
        assert_eq!(parse_probe(args(&["-"])).unwrap().as_os_str(), OsStr::new("-"));
        assert_eq!(parse_probe(args(&["-i", "a b.wav"])).unwrap().as_os_str(), OsStr::new("a b.wav"));
    }

    #[test]
    fn unknown_duplicate_malformed_or_wrong_scope_options_are_errors() {
        for argv in [
            &["-y", "-i", "a", "b"][..], &["-i", "a", "-c:a", "mp3", "b"][..],
            &["-i", "a", "-ar", "0", "b"][..], &["-i", "a", "-ar", "1.5", "b"][..],
            &["-i", "a", "-ar", "4", "-ar", "8", "b"][..], &["-i", "a", "-y", "b"][..],
            &["-i", "a", "b", "c"][..], &["-i", "a", "--"][..],
            &["-i", "a", "--allow-metadata-loss", "--allow-metadata-loss", "b"][..],
            &["-i", "-ar", "44100", "b"][..], &["-i", "a", "-c:a", "pcm_s16le", "-c:a", "pcm_s16le", "b"][..],
        ] {
            assert!(parse_encode(args(argv)).is_err(), "{argv:?}");
        }
        assert!(parse_probe(args(&["-v", "quiet", "a"])).is_err());
        assert!(parse_probe(args(&["-i"])).is_err());
    }

    #[test]
    fn bounded_timeout_reaches_real_cancellation_token() {
        let c = parse_encode(args(&["-i", "-", "--timeout-ms", "0", "-"])).unwrap();
        assert_eq!(job_token(c.timeout_ms).unwrap().check().unwrap_err().kind, fm_core::ErrorKind::Timeout);
        assert!(parse_encode(args(&["-i", "-", "--timeout-ms", "86400000", "-"])).is_ok());
        for bad in ["86400001", "-1", "1.5", "+0", "infinity", ""] {
            assert!(parse_encode(args(&["-i", "-", "--timeout-ms", bad, "-"])).is_err());
        }
        assert!(parse_encode(args(&["-i", "-", "--timeout-ms", "0", "--timeout-ms", "1", "-"])).is_err());
        assert!(job_token(None).unwrap().check().is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_paths_are_not_decoded_or_replaced() {
        use std::os::unix::ffi::OsStringExt;
        let a = OsString::from_vec(vec![b'a', 0xff]);
        let b = OsString::from_vec(vec![b'b', 0xfe]);
        let c = parse_encode([OsString::from("-i"), a.clone(), b.clone()].into_iter()).unwrap();
        assert_eq!((c.input, c.output), (a, b));
    }

    struct Sandbox(PathBuf);
    impl Sandbox {
        fn new() -> Self { Self(private_dir(&std::env::temp_dir()).unwrap()) }
        fn names(&self) -> Vec<OsString> {
            fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name()).collect()
        }
    }
    impl Drop for Sandbox { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    #[test]
    fn stage_commits_complete_bytes_and_preserves_existing_output() {
        let s = Sandbox::new();
        let dest = s.0.join("out.wav");
        stage_output(&dest, || Ok(()), |f| f.write_all(b"complete").map_err(|e| e.to_string())).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"complete");
        assert!(stage_output::<()>(&dest, || Ok(()), |_| panic!("existing destination must not be opened")).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"complete");
        assert_eq!(s.names(), [OsString::from("out.wav")]);
    }

    #[test]
    fn stage_does_not_replace_destination_appearing_at_commit() {
        let s = Sandbox::new();
        let dest = s.0.join("out.wav");
        let err = stage_output(&dest, || Ok(()), |f| {
            f.write_all(b"mine").unwrap();
            fs::write(&dest, b"other producer").unwrap();
            Ok(())
        });
        assert!(err.is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"other producer");
        assert_eq!(s.names(), [OsString::from("out.wav")]);
    }

    #[test]
    fn precommit_stop_removes_finished_stage_before_publication() {
        let s = Sandbox::new();
        let dest = s.0.join("out.wav");
        let err = stage_output(&dest, || Err("deadline before commit".into()), |f| {
            f.write_all(b"complete").unwrap(); Ok(())
        });
        assert_eq!(err.unwrap_err(), "deadline before commit");
        assert!(s.names().is_empty());
    }

    #[test]
    fn partial_staging_failure_leaves_neither_output_nor_stage() {
        let s = Sandbox::new();
        let dest = s.0.join("out.wav");
        let err = stage_output::<()>(&dest, || Ok(()), |f| {
            f.write_all(b"partial").unwrap();
            Err("truncated input".to_string())
        });
        assert_eq!(err.unwrap_err(), "truncated input");
        assert!(s.names().is_empty());
    }
    #[test]
    fn resampler_and_explain_are_explicit_and_never_repeat() {
        let c = parse_encode(args(&["-i","a.wav","--resampler","bandlimited","--explain-plan","b.wav"])).unwrap();
        assert_eq!(c.spec.resample_mode, ResampleMode::Bandlimited);
        assert!(c.explain);
        assert!(parse_encode(args(&["-i","a","--resampler","wrong","b"])).is_err());
        assert!(parse_encode(args(&["-i","a","--resampler","linear","--resampler","bandlimited","b"])).is_err());
        assert!(parse_encode(args(&["-i","a","--explain-plan","--explain-plan","b"])).is_err());
    }

}
