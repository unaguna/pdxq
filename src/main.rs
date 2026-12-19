use clap::Parser;
use pdxq::json::{ToJsonOptions, from_json, to_json};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// jq-like tool for Clausewitz / PDX script files (Hearts of Iron IV etc.).
///
/// Convert script files to JSON, process them with jq, and convert them
/// back. Comments and layout are kept, so unchanged parts of a file are
/// written back byte for byte.
///
///   pdxq --to-json common/national_focus/germany.txt | jq ...
///
///   pdxq --to-json f.txt | jq '...' | pdxq --from-json > f2.txt
///
///   pdxq --to-json common/ideas | jq -c '...' | pdxq --from-json --write
#[derive(Parser, Debug)]
#[command(version, verbatim_doc_comment)]
struct Cli {
    /// Convert PDX script files to JSON (one JSON document per file).
    #[arg(long, conflicts_with = "from_json")]
    to_json: bool,

    /// Convert JSON documents (as made by --to-json) back to PDX script.
    #[arg(long)]
    from_json: bool,

    /// Input files or directories ("-" or nothing for stdin).
    /// Directories are searched for .txt, .gui, .gfx, .mod and .asset files.
    files: Vec<PathBuf>,

    /// --to-json: print each JSON document on one line.
    #[arg(short, long)]
    compact: bool,

    /// --to-json: leave out comments and layout. Converting back then
    /// writes the file in the default layout, without comments.
    #[arg(long)]
    no_trivia: bool,

    /// --to-json: add the line number of every entry ("line").
    #[arg(long)]
    with_location: bool,

    /// --from-json: write each document back to the file named by its "path".
    #[arg(short, long, requires = "from_json")]
    write: bool,

    /// Do not print parser warnings.
    #[arg(short, long)]
    quiet: bool,
}

const EXTENSIONS: &[&str] = &["txt", "gui", "gfx", "mod", "asset"];

fn main() -> ExitCode {
    let cli = Cli::parse();
    let result = if cli.to_json {
        run_to_json(&cli)
    } else if cli.from_json {
        run_from_json(&cli)
    } else {
        eprintln!(
            "pdxq: the query language is not implemented yet; use --to-json or --from-json (see --help)"
        );
        return ExitCode::from(2);
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pdxq: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Expands directories into the script files they contain, sorted.
fn collect_inputs(files: &[PathBuf]) -> io::Result<Vec<Option<PathBuf>>> {
    if files.is_empty() {
        return Ok(vec![None]);
    }
    let mut out = Vec::new();
    for f in files {
        if f.as_os_str() == "-" {
            out.push(None);
        } else if f.is_dir() {
            let mut found = Vec::new();
            walk(f, &mut found)?;
            found.sort();
            out.extend(found.into_iter().map(Some));
        } else {
            out.push(Some(f.clone()));
        }
    }
    Ok(out)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            walk(&path, out)?;
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
        {
            out.push(path);
        }
    }
    Ok(())
}

fn read_input(path: Option<&Path>) -> io::Result<Vec<u8>> {
    match path {
        Some(p) => std::fs::read(p),
        None => {
            let mut buf = Vec::new();
            io::stdin().read_to_end(&mut buf)?;
            Ok(buf)
        }
    }
}

fn run_to_json(cli: &Cli) -> io::Result<bool> {
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let mut ok = true;
    for path in collect_inputs(&cli.files)? {
        let name = path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<stdin>".into());
        let bytes = match read_input(path.as_deref()) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("pdxq: {name}: {e}");
                ok = false;
                continue;
            }
        };
        let parsed = match pdxq::parse_bytes(&bytes) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("pdxq: {name}:{e}");
                ok = false;
                continue;
            }
        };
        if !cli.quiet {
            for w in &parsed.warnings {
                eprintln!("pdxq: {name}:{w}");
            }
        }
        let path_str = path.as_ref().map(|p| p.to_string_lossy().into_owned());
        let opts = ToJsonOptions {
            trivia: !cli.no_trivia,
            source: cli.with_location.then_some(parsed.source.as_str()),
            path: path_str.as_deref(),
        };
        let json = to_json(&parsed.document, &opts);
        if cli.compact {
            serde_json::to_writer(&mut out, &json)?;
        } else {
            serde_json::to_writer_pretty(&mut out, &json)?;
        }
        out.write_all(b"\n")?;
    }
    out.flush()?;
    Ok(ok)
}

fn run_from_json(cli: &Cli) -> io::Result<bool> {
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let mut ok = true;
    for path in collect_json_inputs(&cli.files) {
        let name = path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<stdin>".into());
        let bytes = match read_input(path.as_deref()) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("pdxq: {name}: {e}");
                ok = false;
                continue;
            }
        };
        let stream = serde_json::Deserializer::from_slice(&bytes).into_iter::<serde_json::Value>();
        for (i, value) in stream.enumerate() {
            let value = match value {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("pdxq: {name}: invalid JSON: {e}");
                    ok = false;
                    break;
                }
            };
            let doc = match from_json(&value) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("pdxq: {name}: document {}: {e}", i + 1);
                    ok = false;
                    continue;
                }
            };
            let bytes = pdxq::write_bytes(&doc);
            if cli.write {
                match value.get("path").and_then(|p| p.as_str()) {
                    Some(target) => {
                        if let Err(e) = std::fs::write(target, &bytes) {
                            eprintln!("pdxq: {target}: {e}");
                            ok = false;
                        }
                    }
                    None => {
                        eprintln!(
                            "pdxq: {name}: document {}: --write needs a \"path\" field",
                            i + 1
                        );
                        ok = false;
                    }
                }
            } else {
                out.write_all(&bytes)?;
            }
        }
    }
    out.flush()?;
    Ok(ok)
}

fn collect_json_inputs(files: &[PathBuf]) -> Vec<Option<PathBuf>> {
    if files.is_empty() {
        return vec![None];
    }
    files
        .iter()
        .map(|f| (f.as_os_str() != "-").then(|| f.clone()))
        .collect()
}
