use std::process::{Command, Stdio};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_starbrief"))
}

#[test]
fn help_and_version_are_available_offline() {
    let help = cli().args(["digest", "--help"]).output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8(help.stdout).unwrap().contains("--rank"));
    let version = cli().arg("--version").output().unwrap();
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        concat!("starbrief ", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn invalid_options_do_not_pollute_stdout() {
    for args in [
        ["--limit", "0"],
        ["--rank", "unknown"],
        ["--language", ""],
        ["--format", "xml"],
        ["--unknown", "option"],
    ] {
        let result = cli().args(args).output().unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
        assert!(!result.stderr.is_empty());
    }
}

#[test]
fn a_reader_may_close_stdout_early() {
    let mut child = cli()
        .arg("--help")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success(), "{:?}", result.stderr);
}
