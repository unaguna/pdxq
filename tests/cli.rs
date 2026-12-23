use std::io::Write;
use std::path::MAIN_SEPARATOR_STR as SEP;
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
fn deep_nesting_is_a_parse_error() {
    let deep = "a = {".repeat(100_000);
    let (_, err, ok) = pdxq(&["--to-json", "-"], deep.as_bytes());
    assert!(!ok);
    assert!(err.contains("nested more than"), "{err}");
}

#[cfg(unix)]
#[test]
fn directory_loop_is_skipped() {
    let dir = std::env::temp_dir().join(format!("pdxq-loop-{}", std::process::id()));
    let sub = dir.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("x.txt"), "a = 1\n").unwrap();
    let _ = std::fs::remove_file(sub.join("back"));
    std::os::unix::fs::symlink("..", sub.join("back")).unwrap();
    let (out, err, ok) = pdxq(&["-r", ".a", dir.to_str().unwrap()], b"");
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(ok, "{err}");
    assert_eq!(out, b"1\n");
    assert!(err.contains("directory loop"), "{err}");
}

#[test]
fn no_mode_is_an_error() {
    let (_, _, ok) = pdxq(&[], b"");
    assert!(!ok);
}

fn code(args: &[&str], stdin: &[u8]) -> (String, String, i32) {
    let out = Command::new(env!("CARGO_BIN_EXE_pdxq"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut c| {
            c.stdin.take().unwrap().write_all(stdin)?;
            c.wait_with_output()
        })
        .unwrap();
    (
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        out.status.code().unwrap(),
    )
}

#[test]
fn query_outputs() {
    let (out, err, c) = code(&["-r", ".focus_tree.focus.id", SAMPLE], b"");
    assert_eq!((out.as_str(), c), ("GER_a\nGER_b\n", 0), "{err}");

    let (out, _, _) = code(
        &["--with-location", "..date | select(op == \">\")", SAMPLE],
        b"",
    );
    assert_eq!(out, "tests/fixtures/sample.txt:10: date > 1939.1.1.12\n");

    let (out, _, _) = code(&[".focus_tree.focus[1]", SAMPLE], b"");
    assert_eq!(out, "focus = { id = GER_b cost = -.15 }\n");

    let (out, _, _) = code(
        &["-j", "-c", "..countries | value"],
        b"a = { countries = { GER ITA } }",
    );
    assert_eq!(out, "[{\"value\":\"GER\"},{\"value\":\"ITA\"}]\n");

    let (out, _, _) = code(&["-n", "-r", "--arg", "x", "GER", "\"\\($x)_a\""], b"");
    assert_eq!(out, "GER_a\n");

    let (out, _, _) = code(&["-s", "length", SAMPLE, SAMPLE], b"");
    assert_eq!(out, "2\n");
}

#[test]
fn query_exit_codes() {
    assert_eq!(code(&["-e", ".nothing", SAMPLE], b"").2, 1);
    assert_eq!(code(&["-e", "has(\"focus_tree\")", SAMPLE], b"").2, 0);
    let (_, err, c) = code(&[".a |"], b"");
    assert_eq!(c, 3);
    assert!(err.contains("syntax error"), "{err}");
    let (_, err, c) = code(&["1 | .x"], b"a = b");
    assert_eq!(c, 5);
    assert!(err.contains("error (<stdin>)"), "{err}");
    assert_eq!(code(&[".", "no/such/file.txt"], b"").2, 2);
}

#[test]
fn to_json_still_takes_the_first_argument_as_a_file() {
    let (out, err, c) = code(&["--to-json", "-c", "--no-trivia", SAMPLE, SAMPLE], b"");
    assert_eq!(c, 0, "{err}");
    assert_eq!(out.lines().count(), 2);
}

#[test]
fn query_from_file() {
    let dir = std::env::temp_dir().join(format!("pdxq-from-file-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("in.txt");
    std::fs::write(&input, "a = { id = GER } a = { id = ITA }").unwrap();
    let query = "# comment\n.a\n| select(.id == \"ITA\") | .id\n";
    let q = |name: &str, bytes: Vec<u8>| {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        p.to_str().unwrap().to_owned()
    };
    let utf8 = q("q.pdxq", query.as_bytes().to_vec());
    let bom = q(
        "bom.pdxq",
        [&[0xEF, 0xBB, 0xBF][..], query.as_bytes()].concat(),
    );
    let mut le = vec![0xFF, 0xFE];
    le.extend(query.encode_utf16().flat_map(u16::to_le_bytes));
    let le = q("le.pdxq", le);
    let mut be = vec![0xFE, 0xFF];
    be.extend(query.encode_utf16().flat_map(u16::to_be_bytes));
    let be = q("be.pdxq", be);
    let input = input.to_str().unwrap();

    for file in [&utf8, &bom, &le, &be] {
        for args in [
            &["-r", "-f", file, input][..],
            &["-r", input, "--from-file", file],
        ] {
            let (out, err, ok) = pdxq(args, b"");
            assert!(ok, "{args:?}: {err}");
            assert_eq!(out, b"ITA\n", "{args:?}");
        }
    }
    // Input from stdin when no file is given.
    let (out, err, ok) = pdxq(&["-r", "-f", &utf8], b"a = { id = ITA }");
    assert!(ok, "{err}");
    assert_eq!(out, b"ITA\n");

    let cp932 = q("cp932.pdxq", b".a | select(.id == \"\x93\xfa\")".to_vec());
    let (_, err, ok) = pdxq(&["-f", &cp932, input], b"");
    assert!(!ok);
    assert!(err.contains("UTF-8"), "{err}");

    let (_, err, ok) = pdxq(&["-f", dir.join("missing").to_str().unwrap(), input], b"");
    assert!(!ok);
    assert!(err.contains("missing"), "{err}");

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unknown_function_fails_before_reading_files() {
    let (out, err, c) = code(&["-r", "foo", SAMPLE, SAMPLE], b"");
    assert_eq!((out.as_str(), c), ("", 3));
    assert_eq!(err.matches("foo/0 is not defined").count(), 1, "{err}");
}

#[test]
fn windows_1252_is_decoded_and_restored() {
    // Š “ ” in Windows-1252, plus all bytes 0x80-0xFF (including the five
    // that Windows-1252 leaves undefined).
    let mut input = b"name = \"Fran\x8aois \x93q\x94\"\nall = \"".to_vec();
    input.extend((0x80..=0xFF).filter(|&b| b != b'"'));
    input.extend_from_slice(b"\"\n");

    let (out, err, ok) = pdxq(&["-r", ".name", "-"], &input);
    assert!(ok, "{err}");
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "Fran\u{160}ois \u{201c}q\u{201d}\n"
    );
    assert!(err.contains("Windows-1252"), "{err}");

    let (out, _, ok) = pdxq(&["-q", "-e", ".name == \"FranŠois “q”\"", "-"], &input);
    assert!(ok);
    assert_eq!(out, b"true\n");

    let (json, err, ok) = pdxq(&["--to-json", "-c", "-"], &input);
    assert!(ok, "{err}");
    let v: serde_json::Value = serde_json::from_slice(&json).unwrap();
    assert_eq!(v["encoding"], "windows-1252");
    let (back, err, ok) = pdxq(&["--from-json"], &json);
    assert!(ok, "{err}");
    assert_eq!(back, input);
}

#[test]
fn windows_1252_unrepresentable_character_is_an_error() {
    let json = br#"{"encoding": "windows-1252", "entries": [{"key": "a", "op": "=", "value": "x"}, {"key": "b", "op": "=", "value": "\u4e2d", "quoted": true}]}"#;
    let (out, err, ok) = pdxq(&["--from-json"], json);
    assert!(!ok);
    assert!(out.is_empty());
    assert!(err.contains("<stdin>:2:6:"), "{err}");
    assert!(err.contains("U+4E2D"), "{err}");

    // Switching the encoding to UTF-8 writes it.
    let json = String::from_utf8(json.to_vec())
        .unwrap()
        .replace("windows-1252", "utf-8");
    let (out, err, ok) = pdxq(&["--from-json"], json.as_bytes());
    assert!(ok, "{err}");
    assert_eq!(String::from_utf8(out).unwrap(), "a = x\nb = \"中\"\n");
}

#[test]
fn legacy_latin1_json_writes_the_same_bytes() {
    // JSON made by older versions mapped each byte to the same code point.
    let json = br#"{"encoding": "latin1", "entries": [{"key": "a", "op": "=", "value": "\u008a\u00e9", "quoted": true}], "end": "\n"}"#;
    let (out, err, ok) = pdxq(&["--from-json"], json);
    assert!(ok, "{err}");
    assert_eq!(out, b"a = \"\x8a\xe9\"\n");
}

const LOC_DIR: &str = "tests/fixtures/localisation";
const LOC: &str = "tests/fixtures/localisation/focus_l_english.yml";

#[test]
fn query_localisation() {
    let (out, err, c) = code(&["-r", ".l_english.GER_army_reform", LOC], b"");
    assert_eq!((out.as_str(), c), ("Army Reform\n", 0), "{err}");

    // `\"` and unescaped inner quotes both mean `"`; `\n` is kept as written.
    let (out, _, _) = code(&["-r", ".l_english.GER_quote", LOC], b"");
    assert_eq!(out, "§Y\"Expert\"§! and \"Lineage\"\n");
    let (out, _, _) = code(&["-r", ".l_english.GER_army_reform_desc", LOC], b"");
    assert_eq!(out, "Rebuild the §YReichswehr§!.\\nNow.\n");

    // Entries are printed in the localisation syntax.
    let (out, _, _) = code(&[".l_english.GER_quote", LOC], b"");
    assert_eq!(
        out,
        "GER_quote: \"§Y\\\"Expert\\\"§! and \\\"Lineage\\\"\" # both forms\n"
    );
    let (out, _, _) = code(&["-r", ".l_english[] | version", LOC], b"");
    assert_eq!(out, "0\n0\nnull\n");

    // Directories: only `*l_<language>.yml`, YAML-style indentation and all.
    let (out, err, _) = code(
        &["--with-location", "-r", "..GER_army_reform", LOC_DIR],
        b"",
    );
    // Files found in a directory are joined with the platform's separator.
    assert_eq!(
        out,
        format!(
            "{LOC_DIR}{SEP}GER - Germany l_japanese.yml:3: 陸軍改革\n\
             {LOC_DIR}{SEP}focus_l_english.yml:3: Army Reform\n"
        )
    );
    assert_eq!(err, "");

    // stdin is recognised by its language header.
    let (out, _, _) = code(&["-r", ".l_german.A"], b"l_german:\n  A: \"x\"\n");
    assert_eq!(out, "x\n");

    // The whole file is printed back as it was, apart from the BOM.
    let (out, _, _) = code(&["."], b"l_english:\n A:0 \"x\" # c\n\n B: \"y\"\n");
    assert_eq!(out, "l_english:\n A:0 \"x\" # c\n\n B: \"y\"\n");
}

#[test]
fn to_json_rejects_localisation() {
    let (_, err, c) = code(&["--to-json", LOC], b"");
    assert_eq!(c, 1);
    assert!(err.contains("cannot be converted to JSON"), "{err}");
}

const SCRIPT: &[u8] = b"focus = { id = A } focus = { id = B } focus = { id = C }";

#[test]
fn loc_function() {
    let dir = "tests/fixtures/loc_table";
    // The first definition wins, except that `replace/` comes first.
    let (out, err, c) = code(
        &["--loc", dir, "-r", r#"..focus | "\(.id)\t\(.id | loc)""#],
        SCRIPT,
    );
    assert_eq!(
        (out.as_str(), c),
        ("A\tfirst A\nB\treplaced B\nC\tnull\n", 0),
        "{err}"
    );
    assert!(
        err.contains("2 texts have a key that was already defined"),
        "{err}"
    );

    let (out, _, _) = code(
        &["-q", "--loc", dir, "-r", "..focus.id | select(loc == null)"],
        SCRIPT,
    );
    assert_eq!(out, "C\n");

    let (out, _, _) = code(
        &["-q", "--loc", dir, "--with-location", ".focus[0].id | loc"],
        SCRIPT,
    );
    assert_eq!(
        out,
        format!("{dir}{SEP}a_l_english.yml:2: A: \"first A\"\n")
    );

    let (out, _, _) = code(
        &["--loc", dir, "--lang", "german", "-r", ".focus[0].id | loc"],
        SCRIPT,
    );
    assert_eq!(out, "deutsch\n");

    // A file can be given directly, and strings work as keys.
    let (out, _, _) = code(
        &[
            "-q",
            "--loc",
            "tests/fixtures/loc_table/b_l_english.yml",
            "-n",
            "-r",
            r#""A" | loc"#,
        ],
        b"",
    );
    assert_eq!(out, "second A\n");

    let (_, err, c) = code(&["-n", r#""A" | loc"#], b"");
    assert_eq!(c, 5);
    assert!(err.contains("--loc"), "{err}");
}
