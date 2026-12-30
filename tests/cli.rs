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
    assert_eq!(c, 2);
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

/// A new directory for one test, removed when dropped.
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("pdxq-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }

    fn file(&self, name: &str, content: &[u8]) -> String {
        let p = self.path(name);
        std::fs::write(&p, content).unwrap();
        p
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn conversion_failures_exit_with_2() {
    assert_eq!(code(&["--to-json", "no/such/file.txt"], b"").2, 2);
    assert_eq!(code(&["--to-json"], b"a = }").2, 2);
    assert_eq!(code(&["--from-json", "no/such/file.json"], b"").2, 2);
    assert_eq!(code(&["--from-json"], b"{").2, 2);
}

#[test]
fn output_to_a_file() {
    let dir = TempDir::new("output");
    let input = dir.file("in.txt", "a = \"日本\"\r\nb = 1 # c\r\n".as_bytes());
    let json = dir.path("out.json");
    let (out, err, c) = code(&["--to-json", &input, "-o", &json], b"");
    assert_eq!((out.as_str(), c), ("", 0), "{err}");
    let back = dir.path("back.txt");
    let (_, err, c) = code(&["--from-json", &json, "--output", &back], b"");
    assert_eq!(c, 0, "{err}");
    assert_eq!(read(&back), read(&input));

    // An existing file is replaced, also when it is the input.
    let (_, err, c) = code(&["-r", ".b", &back, "-o", &back], b"");
    assert_eq!(c, 0, "{err}");
    assert_eq!(read(&back), "1\n");

    // Errors without any output leave the old file.
    assert_eq!(code(&[".a | error", &input, "-o", &back], b"").2, 5);
    assert_eq!(code(&[".a |", &input, "-o", &back], b"").2, 3);
    let bad = br#"{"entries": [{"value": "x"}]} {"#;
    let (_, err, c) = code(&["--from-json", "-o", &back], bad);
    assert_eq!(c, 2);
    assert!(err.contains("not written"), "{err}");
    assert_eq!(read(&back), "1\n");

    // A query without results makes an empty file, like a redirection.
    assert_eq!(code(&[".nothing", &input, "-o", &back], b"").2, 0);
    assert_eq!(read(&back), "");

    let (_, err, c) = code(&[".", &input, "-o", &dir.path("no/dir.txt")], b"");
    assert_eq!(c, 2);
    assert!(err.contains("directory does not exist"), "{err}");
    assert_eq!(dir.names(), ["back.txt", "in.txt", "out.json"]);
}

#[cfg(unix)]
#[test]
fn output_keeps_links_permissions_and_devices() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("output-unix");
    let real = dir.file("real.txt", b"old");
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
    let link = dir.path("link.txt");
    std::os::unix::fs::symlink("real.txt", &link).unwrap();
    assert_eq!(code(&["-n", "1", "-o", &link], b"").2, 0);
    assert_eq!(read(&real), "1\n");
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    let mode = std::fs::metadata(&real).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);

    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o440)).unwrap();
    let (_, err, c) = code(&["-n", "2", "-o", &real], b"");
    assert_eq!(c, 2);
    assert!(err.contains("read-only"), "{err}");
    assert_eq!(read(&real), "1\n");

    let (out, _, c) = code(&["-n", "3", "-o", "/dev/stdout"], b"");
    assert_eq!((out.as_str(), c), ("3\n", 0));
}

fn doc(path: &str, value: &str) -> String {
    serde_json::json!({"path": path, "entries": [{"key": "a", "op": "=", "value": value}], "end": "\n"})
        .to_string()
}

#[test]
fn write_replaces_only_changed_files() {
    let dir = TempDir::new("write");
    let same = dir.file("same.txt", b"a = 1\n");
    let changed = dir.file("changed.txt", b"a = 1\n");
    let new = dir.path("new.txt");
    let old_time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    let f = std::fs::File::options().write(true).open(&same).unwrap();
    f.set_modified(old_time).unwrap();
    drop(f);
    let json = [doc(&same, "1"), doc(&changed, "2"), doc(&new, "3")].concat();

    let (out, err, c) = code(&["--from-json", "--write", "--dry-run"], json.as_bytes());
    assert_eq!(c, 0, "{err}");
    assert_eq!(out, format!("{changed}\n{new}\n"));
    assert_eq!(read(&changed), "a = 1\n");
    assert_eq!(dir.names(), ["changed.txt", "same.txt"]);

    let (out, err, c) = code(&["--from-json", "--write"], json.as_bytes());
    assert_eq!((out.as_str(), c), ("", 0), "{err}");
    assert_eq!(read(&changed), "a = 2\n");
    assert_eq!(read(&new), "a = 3\n");
    let time = std::fs::metadata(&same).unwrap().modified().unwrap();
    assert_eq!(time, old_time);
    assert_eq!(dir.names(), ["changed.txt", "new.txt", "same.txt"]);
}

#[test]
fn write_does_nothing_when_any_document_is_bad() {
    let dir = TempDir::new("write-bad");
    let file = dir.file("f.txt", b"a = 1\n");
    let good = doc(&file, "2");
    for bad in [
        "{".to_owned(),
        r#"{"entries": []}"#.to_owned(),
        r#"{"entries": [{"vaule": 1}]}"#.to_owned(),
        doc(&file, "3"),
        doc(&dir.path("no/dir.txt"), "3"),
    ] {
        let json = format!("{good}{bad}");
        let (_, err, c) = code(&["--from-json", "--write"], json.as_bytes());
        assert_eq!(c, 2, "{bad}");
        assert!(err.contains("no files were written"), "{err}");
        assert_eq!(read(&file), "a = 1\n", "{bad}");
    }
}

#[test]
fn from_json_reads_files_made_by_powershell() {
    let json = r#"{"entries": [{"key": "a", "op": "=", "value": "\u65e5"}], "end": "\n"}"#;
    let mut utf16 = vec![0xFF, 0xFE];
    utf16.extend(json.encode_utf16().flat_map(u16::to_le_bytes));
    let utf8 = [&[0xEF, 0xBB, 0xBF][..], json.as_bytes()].concat();
    for input in [utf16, utf8] {
        let (out, err, c) = code(&["--from-json"], &input);
        assert_eq!((out.as_str(), c), ("a = 日\n", 0), "{err}");
    }
}

#[test]
fn runtime_errors_have_line_numbers() {
    let dir = TempDir::new("error-line");
    let src = b"@X = 1\nf = {\n\tid = A\n\tcost = @X\n}\n";
    let file = dir.file("q.txt", src);
    for (query, line) in [
        (".f | .cost + 1", ":4"),
        (".f | 1 + .cost", ":4"),
        ("(-.f.cost)", ":4"),
        // The operand that is not a number is the cause.
        (".\"@X\" * .f.cost", ":4"),
        // The innermost entry, when the value itself is not one.
        (".f | .cost | value | .x", ":4"),
        (".f | (.cost | value) + 1", ":2"),
        (".f | .id | error(\"bad\")", ":3"),
        ("\"x\" | .x", ""),
    ] {
        let (_, err, c) = code(&[query, &file], b"");
        assert_eq!(c, 5, "{query}");
        assert!(
            err.starts_with(&format!("pdxq: error ({file}{line}): ")),
            "{query}: {err}"
        );
    }
    // With -s, the file is still known.
    let (_, err, _) = code(&["-s", ".[] | .f.cost + 1", &file, &file], b"");
    assert!(err.contains("q.txt:4)"), "{err}");
    let (_, err, _) = code(&["-n", "1 | .x"], b"");
    assert!(err.starts_with("pdxq: error (<input>): "), "{err}");
}

#[test]
fn large_integers_are_exact() {
    let src = b"a = 12345678901234567890 b = 12345678901234567891";
    let q =
        "(.a + 0, .a == 12345678901234567891, .a < .b, .b - .a, (.a | tonumber), -.a, .a * 1.5)";
    let (out, err, c) = code(&["-r", q], src);
    assert_eq!(c, 0, "{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[..6],
        [
            "12345678901234567890",
            "false",
            "true",
            "1",
            "12345678901234567890",
            "-12345678901234567890"
        ]
    );
    assert!(lines[6].starts_with("185185183518518"), "{out}");
    let (out, _, _) = code(&["-j", "-c", "[.b, .a | tonumber] | sort | ., type"], src);
    assert_eq!(
        out,
        "[12345678901234567890,12345678901234567891]\n\"array\"\n"
    );
}

/// Small files that differ in content, length, encoding and line endings, for
/// the tests of `-s`: text taken from the wrong file cannot go unnoticed.
struct SlurpFiles {
    dir: TempDir,
    files: Vec<String>,
}

impl SlurpFiles {
    fn new(name: &str) -> SlurpFiles {
        let dir = TempDir::new(name);
        let contents: [(&str, &[u8]); 5] = [
            (
                "a.txt",
                b"# national focuses\nfocus = {\n\tid = GER_a # first\n\tcost = 10\n}\n\
                  focus = { id = SHARED cost = 3 }\n",
            ),
            // BOM, CRLF, indented with spaces.
            (
                "b.txt",
                b"\xEF\xBB\xBF@LONGER_CONSTANT = 7\r\n\r\nfocus = {\r\n    # why\r\n    \
                  id = \"ENG b\"\r\n    cost = 2.50\r\n    color = rgb { 1 2 3 }\r\n}\r\n\
                  focus = { id = SHARED cost = 3.0 }\r\n",
            ),
            // Windows-1252: the decoded text is longer than the file.
            (
                "c.txt",
                b"focus = { name = \"Caf\xE9\" id = FRA_c cost = 1 }\n",
            ),
            // The escapes make the text shorter than in the file.
            (
                "d_l_english.yml",
                b"\xEF\xBB\xBFl_english:\n GER_a:0 \"Say \\\"hi\\\"\\nnow\" # note\n \
                  FRA_c: \"Caf\xC3\xA9\"\n",
            ),
            ("e.txt", b""),
        ];
        let files = contents.iter().map(|(n, c)| dir.file(n, c)).collect();
        SlurpFiles { dir, files }
    }

    /// Runs a query on all the files, in order.
    fn run(&self, flags: &[&str], query: &str) -> (String, String, i32) {
        let mut args = vec!["-q"];
        args.extend(flags);
        args.push(query);
        args.extend(self.files.iter().map(String::as_str));
        code(&args, b"")
    }

    /// The output of a query with `-s`, which must succeed.
    fn slurp(&self, flags: &[&str], query: &str) -> String {
        let (out, err, c) = self.run(&[&["-s"], flags].concat(), query);
        assert_eq!((err.as_str(), c), ("", 0), "{query}");
        out
    }
}

#[test]
fn slurp_keeps_the_files_apart() {
    let t = SlurpFiles::new("slurp-files");
    let names: String = t.files.iter().map(|f| format!("{f}\n")).collect();
    assert_eq!(t.slurp(&["-r"], ".[] | input_filename"), names);
    assert_eq!(t.slurp(&[], "length, (.[] | length)"), "5\n2\n3\n1\n1\n0\n");
    assert_eq!(
        t.slurp(&["-r"], ".[] | ..focus | (.id, .cost)"),
        "GER_a\n10\nSHARED\n3\nENG b\n2.50\nSHARED\n3.0\nFRA_c\n1\n"
    );
    assert_eq!(
        t.slurp(&["-r"], ".[2].focus.name, .[3].l_english[]"),
        "Café\nSay \"hi\"\\nnow\nCafé\n"
    );

    let [a, b, c, ..] = &t.files[..] else {
        panic!()
    };
    assert_eq!(
        t.slurp(&["--with-location"], ".[] | ..focus | .cost"),
        format!(
            "{a}:4: cost = 10\n{a}:6: cost = 3\n{b}:6: cost = 2.50\n\
             {b}:9: cost = 3.0\n{c}:1: cost = 1\n"
        )
    );
}

#[test]
fn slurp_compares_across_files() {
    let t = SlurpFiles::new("slurp-compare");
    assert_eq!(
        t.slurp(
            &[],
            "[.[] | ..focus] | group_by(.id)[] | select(length > 1) | .[]"
        ),
        "focus = { id = SHARED cost = 3 }\nfocus = { id = SHARED cost = 3.0 }\n"
    );
    assert_eq!(
        t.slurp(&["-r"], "[.[] | ..focus | .id] | unique | .[]"),
        "ENG b\nFRA_c\nGER_a\nSHARED\n"
    );
    // Numbers are sorted by value, and equal ones stay in input order.
    assert_eq!(
        t.slurp(&["-r"], "[.[] | ..focus] | sort_by(.cost) | .[] | .cost"),
        "1\n2.50\n3\n3.0\n10\n"
    );
    assert_eq!(
        t.slurp(
            &[],
            ".[0].focus[1].id == .[1].focus[1].id, .[0].focus[0].id == .[1].focus[0].id"
        ),
        "true\nfalse\n"
    );
    // A script file against the text of a localisation file.
    assert_eq!(
        t.slurp(&[], ".[2].focus.name == .[3].l_english.FRA_c"),
        "true\n"
    );
}

#[test]
fn slurp_output_formats() {
    let t = SlurpFiles::new("slurp-output");
    // Comments, blank lines, quotes and each file's own indentation are kept.
    // The empty file gives the empty line at the end.
    assert_eq!(
        t.slurp(&[], ".[]"),
        "# national focuses\nfocus = {\n\tid = GER_a # first\n\tcost = 10\n}\n\
         focus = { id = SHARED cost = 3 }\n\
         @LONGER_CONSTANT = 7\n\nfocus = {\n    # why\n    id = \"ENG b\"\n    \
         cost = 2.50\n    color = rgb { 1 2 3 }\n}\nfocus = { id = SHARED cost = 3.0 }\n\
         focus = { name = \"Café\" id = FRA_c cost = 1 }\n\
         l_english:\n GER_a:0 \"Say \\\"hi\\\"\\nnow\" # note\n FRA_c: \"Café\"\n\n"
    );

    let out = t.slurp(&["-j", "-c", "--with-location"], ".[] | ..focus | .id");
    let got: Vec<serde_json::Value> = out
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let id = |file: usize, line: u32, value: &str| {
        serde_json::json!({
            "key": "id", "op": "=", "value": value, "line": line, "path": t.files[file]
        })
    };
    let mut quoted = id(1, 5, "ENG b");
    quoted["quoted"] = true.into();
    assert_eq!(
        got,
        [
            id(0, 3, "GER_a"),
            id(0, 6, "SHARED"),
            quoted,
            id(1, 9, "SHARED"),
            id(2, 1, "FRA_c"),
        ]
    );
}

#[test]
fn slurp_gives_the_same_results_as_file_by_file() {
    let t = SlurpFiles::new("slurp-same");
    for flags in [
        &[][..],
        &["-r"],
        &["-j", "-c"],
        &["-j", "-c", "--with-location"],
        &["--with-location"],
    ] {
        for query in [
            ".",
            ".[]",
            "..focus",
            "..focus | (.id, .cost, .color)",
            ".[] | key",
            ".l_english[]?",
        ] {
            let (each, err, c) = t.run(flags, query);
            assert_eq!((err.as_str(), c), ("", 0), "{flags:?} {query}");
            let all = t.slurp(flags, &format!(".[] | ({query})"));
            assert!(!all.is_empty(), "{flags:?} {query}");
            assert_eq!(all, each, "{flags:?} {query}");
        }
    }
}

#[test]
fn slurp_with_errors() {
    let t = SlurpFiles::new("slurp-errors");
    let [a, b, ..] = &t.files[..] else { panic!() };

    // A file that cannot be parsed is reported and left out of the array.
    let bad = t.dir.file("bad.txt", b"x = {\n b =\n}");
    let (out, err, c) = code(&["-s", "-r", ".[] | input_filename", a, &bad, b], b"");
    assert_eq!((out, c), (format!("{a}\n{b}\n"), 2));
    assert!(err.starts_with(&format!("pdxq: {bad}:3:1: ")), "{err}");

    // There is only one run, so a runtime error discards the results of all
    // files; without -s only those of the file with the error are lost.
    let word = t.dir.file("word.txt", b"focus = {\n\tcost = @X\n}\n");
    let (out, err, c) = code(&["-s", "-r", ".[] | ..focus | .cost + 1", a, &word, b], b"");
    assert_eq!((out.as_str(), c), ("", 5));
    assert!(
        err.starts_with(&format!("pdxq: error ({word}:2): ")),
        "{err}"
    );
    let (out, _, c) = code(&["-r", "..focus | .cost + 1", a, &word, b], b"");
    assert_eq!((out.as_str(), c), ("11\n4\n3.5\n4\n", 5));

    // The array itself has no keys.
    let (out, err, c) = code(&["-s", ".focus", a, b], b"");
    assert_eq!((out.as_str(), c), ("", 5));
    assert!(err.contains("array"), "{err}");
}

#[test]
fn ignore_case_applies_to_keys() {
    let src = b"spriteTypes = {
\tspriteType = { name = GFX_a }
\tSpriteType = { Name = GFX_b }
\tother = { name = gfx_A }
\tx = { GER ITA }
}";
    let run = |q: &str| {
        let (out, err, c) = code(&["--ignore-case", "-r", q], src);
        assert_eq!(c, 0, "{q}: {err}");
        out
    };
    let (out, _, _) = code(&["-r", "..spriteType.name"], src);
    assert_eq!(out, "GFX_a\n");
    assert_eq!(run("..spriteType.name"), "GFX_a\nGFX_b\n");
    assert_eq!(run(".SPRITETYPES.spritetype[1].name"), "GFX_b\n");
    assert_eq!(
        run(r#".spriteTypes.["spritetype"] | key"#),
        "spriteType\nSpriteType\n"
    );
    assert_eq!(
        run(r#".spriteTypes | has("SPRITETYPE"), has("sprite")"#),
        "true\nfalse\n"
    );
    // Kept inside `as` and `reduce`, which make new environments.
    assert_eq!(run("1 as $x | ..spriteType[1].name"), "GFX_b\n");
    // Values, `key` included, are compared exactly.
    assert_eq!(run(r#"[.. | select(.name? == "GFX_a")] | length"#), "1\n");
    assert_eq!(run(r#"[.. | select(key == "spriteType")] | length"#), "1\n");

    let (_, err, c) = code(&["--ignore-case", "--to-json"], src);
    assert_eq!(c, 2, "{err}");
}

#[test]
fn slurp_reads_directories_and_stdin() {
    let t = SlurpFiles::new("slurp-inputs");
    let dir = t.dir.path("");
    let (out, _, c) = code(&["-s", "-q", "-r", "length, (.[] | ..id)", &dir], b"");
    assert_eq!(
        (out.as_str(), c),
        ("5\nGER_a\nSHARED\nENG b\nSHARED\nFRA_c\n", 0)
    );
    let (out, _, c) = code(&["-s", "-r", "length, .[0].a"], b"a = b");
    assert_eq!((out.as_str(), c), ("1\nb\n", 0));
}
