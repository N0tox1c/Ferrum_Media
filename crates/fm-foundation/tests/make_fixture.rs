use std::process::Command;
const BIN: &str = env!("CARGO_BIN_EXE_fm-make-fixture");

#[test]
fn emits_only_binary_and_is_repeatable() {
    let run = || Command::new(BIN).args(["8000", "2", "2"]).output().unwrap();
    let a = run(); let b = run();
    assert!(a.status.success() && b.status.success());
    assert!(a.stderr.is_empty() && b.stderr.is_empty());
    assert_eq!(a.stdout, b.stdout);
    assert_eq!(a.stdout.len(), 52);
    assert_eq!(&a.stdout[44..], &[1,0,232,3,2,1,119,7]);
}

#[test]
fn bad_args_write_no_binary() {
    for args in [vec![],vec!["48000","1"],vec!["48000","2","-1"],vec!["48000","3","2"],vec!["48000","2","4294967295"],vec!["48000","1","1","extra"]] {
        let out = Command::new(BIN).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2));
        assert!(out.stdout.is_empty());
        assert!(!out.stderr.is_empty());
    }
}
