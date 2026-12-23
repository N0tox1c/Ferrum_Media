use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};
static N: AtomicU64 = AtomicU64::new(0);
const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        loop {
            let p = std::env::temp_dir().join(format!(
                "fm-r00-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&p) {
                Ok(()) => return Self(p),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("fixture: {e}"),
            }
        }
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn run(d: &str, p: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fm-check-reference"))
        .arg(d)
        .arg(p)
        .output()
        .unwrap()
}
#[test]
#[cfg(target_os = "linux")]
fn file_and_mutation() {
    let tmp = Dir::new();
    let p = tmp.0.join("-file with spaces");
    fs::write(&p, b"abc").unwrap();
    let ok = run(ABC, &p);
    assert_eq!(ok.status.code(), Some(0), "{}", String::from_utf8_lossy(&ok.stderr));
    assert_eq!(String::from_utf8_lossy(&ok.stdout), format!("sha256 {ABC}: MATCH\n"));
    fs::write(&p, b"abcd").unwrap();
    let no = run(ABC, &p);
    assert_eq!(no.status.code(), Some(1));
    assert!(no.stdout.is_empty());
}
#[test]
fn bad_input_and_read() {
    let tmp = Dir::new();
    let p = tmp.0.join("absent");
    assert_eq!(run(ABC, &p).status.code(), Some(3));
    assert_eq!(run("bad", &p).status.code(), Some(2));
    assert_eq!(run(ABC, &tmp.0).status.code(), Some(3));
}
