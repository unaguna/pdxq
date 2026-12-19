use std::io::Write;
use std::process::{Command, Stdio};

fn pdxq(args: &[&str], stdin: &[u8]) -> (Vec<u8>, String, bool) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_pdxq"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.stdout,
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.success(),
    )
}

const SAMPLE: &str = "tests/fixtures/sample.txt";

#[test]
fn json_roundtrip_is_byte_exact() {
    let original = std::fs::read(SAMPLE).unwrap();
    for flags in [&["--to-json"][..], &["--to-json", "-c", "--with-location"]] {
        let mut args = flags.to_vec();
        args.push(SAMPLE);
        let (json, err, ok) = pdxq(&args, b"");
        assert!(ok, "{err}");
        let (back, err, ok) = pdxq(&["--from-json"], &json);
        assert!(ok, "{err}");
        assert_eq!(back, original);
    }
}

#[test]
fn json_shape() {
    let (json, _, ok) = pdxq(
        &["--to-json", "-c", "--no-trivia", "-"],
        b"a = { date > 1939.1.1 GER \"x y\" c = rgb { 1 2 3 } }",
    );
    assert!(ok);
    let v: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(
        v["entries"][0]["value"],
        serde_json::json!([
            {"key": "date", "op": ">", "value": "1939.1.1"},
            {"value": "GER"},
            {"value": "x y", "quoted": true},
            {"key": "c", "op": "=", "value": [{"value": "1"}, {"value": "2"}, {"value": "3"}], "tag": "rgb"}
        ])
    );
}

#[test]
fn parse_error_is_reported() {
    let (_, err, ok) = pdxq(&["--to-json", "-"], b"a = {\n  b = \n}");
    assert!(!ok);
    assert!(err.contains("<stdin>:3:1"), "{err}");
}

#[test]
fn no_mode_is_an_error() {
    let (_, _, ok) = pdxq(&[], b"");
    assert!(!ok);
}
