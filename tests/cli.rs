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

fn notify(args: &[&str], input: &[u8]) -> std::process::Output {
    use std::io::Write;
    let mut child = cli()
        .arg("notify")
        .args(args)
        .env_remove("SLACK_TOKEN")
        .env_remove("TEAMS_WEBHOOK_URL")
        .env_remove("TEAMS_BEARER_TOKEN")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn renders_from_file_or_stdin_without_credentials() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/rust-digest.json"
    );
    for provider in ["slack", "teams"] {
        let options = [provider, "--render-only", "--date", "2026-12-05"];
        let file = notify(&[&options[..], &["--input", path]].concat(), b"");
        let stdin = notify(&options, include_bytes!("fixtures/rust-digest.json"));
        assert!(file.status.success(), "{:?}", file.stderr);
        assert!(stdin.status.success(), "{:?}", stdin.stderr);
        assert_eq!(file.stdout, stdin.stdout);
        let message: serde_json::Value = serde_json::from_slice(&stdin.stdout).unwrap();
        assert!(message.is_object());
        assert!(message.get("channel").is_none());
    }
}

#[test]
fn empty_digests_render_null_and_skip_credentials_for_delivery() {
    let empty = br#"{"views":[{"language":null,"ranking":"trending","repositories":[]}]}"#;
    for provider in ["slack", "teams"] {
        let render = notify(&[provider, "--render-only"], empty);
        assert!(render.status.success());
        assert_eq!(render.stdout, b"null\n");
    }
    for args in [&["slack", "--channel", "C123"][..], &["teams"]] {
        let send = notify(args, empty);
        assert!(send.status.success());
        assert!(send.stdout.is_empty());
    }
}

#[test]
fn bad_input_configuration_and_credentials_report_actionable_errors() {
    for (args, input, code, error) in [
        (&["slack"][..], &b""[..], 2, "--channel"),
        (
            &["slack", "--render-only", "--channel", "C123"],
            b"",
            2,
            "--channel",
        ),
        (
            &["teams", "--render-only", "--date", "2026-02-29"],
            b"",
            2,
            "--date",
        ),
        (
            &["slack", "--render-only"],
            br#"{"views":null}"#,
            1,
            "invalid digest JSON",
        ),
        (
            &["teams"],
            &include_bytes!("fixtures/rust-digest.json")[..],
            1,
            "TEAMS_WEBHOOK_URL",
        ),
        (
            &["slack", "--channel", "C123"],
            &include_bytes!("fixtures/rust-digest.json")[..],
            1,
            "SLACK_TOKEN",
        ),
    ] {
        let output = notify(args, input);
        assert_eq!(output.status.code(), Some(code));
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains(error));
    }
    let output = notify(
        &["teams", "--render-only"],
        &vec![b' '; 2 * 1024 * 1024 + 1],
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("2 MiB"));
}
