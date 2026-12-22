//! Checks the round trips on every script file under the given directories:
//!
//! 1. text -> CST -> text is byte for byte identical (also for localisation);
//! 2. text -> JSON (with trivia) -> text is byte for byte identical;
//! 3. text -> JSON (without trivia) -> text -> JSON gives the same JSON.
//!
//!     cargo run --release --example roundtrip -- path/to/Kaiserreich-HOI4/common ...

use pdxq::json::{ToJsonOptions, from_json, to_json};
use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(&path, out);
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("txt" | "gui" | "gfx" | "mod" | "asset")
        ) || pdxq::loc::is_localisation_file_name(&path)
        {
            out.push(path);
        }
    }
}

fn main() {
    let mut files = Vec::new();
    for arg in std::env::args().skip(1) {
        let p = PathBuf::from(arg);
        if p.is_dir() {
            walk(&p, &mut files);
        } else {
            files.push(p);
        }
    }
    files.sort();
    let (mut ok, mut parse_errors, mut failures, mut warned) = (0, 0, 0, 0);
    for f in &files {
        let bytes = std::fs::read(f).unwrap();
        let parsed = match pdxq::parse_file(&bytes, Some(f)) {
            Ok(p) => p,
            Err(e) => {
                println!("PARSE ERROR {}:{e}", f.display());
                parse_errors += 1;
                continue;
            }
        };
        if !parsed.warnings.is_empty() {
            warned += 1;
            for w in &parsed.warnings {
                println!("warning {}:{w}", f.display());
            }
        }
        let mut fail = |what: &str| {
            println!("FAIL ({what}) {}", f.display());
            failures += 1;
        };
        if pdxq::write_bytes(&parsed.document).as_ref() != Ok(&bytes) {
            fail("cst");
            continue;
        }
        if parsed.document.format == pdxq::cst::Format::Localisation {
            // Localisation cannot be converted to JSON yet.
            ok += 1;
            continue;
        }
        let full = to_json(
            &parsed.document,
            &ToJsonOptions {
                trivia: true,
                ..Default::default()
            },
        );
        let full: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&full).unwrap()).unwrap();
        if pdxq::write_bytes(&from_json(&full).unwrap()).as_ref() != Ok(&bytes) {
            fail("json");
            continue;
        }
        let bare_opts = ToJsonOptions::default();
        let bare = to_json(&parsed.document, &bare_opts);
        let text = pdxq::write_document(&from_json(&bare).unwrap());
        let again = match pdxq::parse_str(&text) {
            Ok(p) => to_json(&p.document, &bare_opts),
            Err(e) => {
                println!("REPARSE ERROR {}:{e}", f.display());
                failures += 1;
                continue;
            }
        };
        // `newline` and `indent` cannot be detected from text without line breaks.
        if again["entries"] != bare["entries"] {
            fail("formatted");
            continue;
        }
        ok += 1;
    }
    println!(
        "{} files: {ok} ok, {failures} round-trip failures, {parse_errors} parse errors, {warned} with warnings",
        files.len()
    );
    if failures + parse_errors > 0 {
        std::process::exit(1);
    }
}
