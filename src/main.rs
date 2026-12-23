use clap::Parser;
use pdxq::cst::LineIndex;
use pdxq::json::{ToJsonOptions, from_json, to_json};
use pdxq::query::{Env, LocTable, Query, Val, output};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// jq-like tool for Clausewitz / PDX script files (Hearts of Iron IV etc.).
///
/// Query script files directly with a jq-like language. Duplicate keys,
/// operators such as `date > 1939.1.1` and the order of entries are kept.
///
///   pdxq -r '.focus_tree.focus.id' common/national_focus/
///
///   pdxq --with-location '..date | select(op == ">")' events/
///
///   pdxq -r '..focus | select(.cost >= 10) | .id' common/national_focus/
///
/// Or convert files to JSON, process them with jq, and convert them back.
/// Comments and layout are kept, so unchanged parts of a file are written
/// back byte for byte.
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

    /// The query (not with --to-json or --from-json). See the README for
    /// the language.
    filter: Option<String>,

    /// Query: read the query from FILE instead of the command line. All
    /// positional arguments are then input files. The file may be UTF-8
    /// (with or without BOM) or UTF-16 with BOM.
    #[arg(short = 'f', long, value_name = "FILE", conflicts_with_all = ["to_json", "from_json"])]
    from_file: Option<PathBuf>,

    /// Input files or directories ("-" or nothing for stdin).
    /// Directories are searched for .txt, .gui, .gfx, .mod and .asset files,
    /// and (for queries) localisation files named like *l_english.yml.
    /// Files ending in .yml or .yaml are read as localisation.
    files: Vec<PathBuf>,

    /// Query: print strings and scalar values as raw text, without key and quotes.
    #[arg(short, long)]
    raw_output: bool,

    /// Query: print results as JSON (in the --to-json format).
    #[arg(short, long, conflicts_with = "raw_output")]
    json: bool,

    /// Query: exit with 1 if the last result is false or null, or there is none.
    #[arg(short, long)]
    exit_status: bool,

    /// Query: use null as the only input instead of reading files.
    #[arg(short, long)]
    null_input: bool,

    /// Query: run the query once on an array of all the input files.
    #[arg(short, long)]
    slurp: bool,

    /// Query: set $NAME to the string VALUE.
    #[arg(long, num_args = 2, value_names = ["NAME", "VALUE"], action = clap::ArgAction::Append)]
    arg: Vec<String>,

    /// Query: load localisation texts from PATH (a file or a directory) for
    /// the `loc` function. Can be given more than once. Texts in a folder
    /// named "replace" come first; otherwise the first definition of a key
    /// is used.
    #[arg(long, value_name = "PATH", action = clap::ArgAction::Append)]
    loc: Vec<PathBuf>,

    /// Query: the language that --loc loads (the "l_<LANG>:" header).
    #[arg(long, value_name = "LANG", default_value = "english")]
    lang: String,

    /// --to-json, --json: print each JSON document on one line.
    #[arg(short, long)]
    compact: bool,

    /// --to-json: leave out comments and layout. Converting back then
    /// writes the file in the default layout, without comments.
    #[arg(long)]
    no_trivia: bool,

    /// --to-json: add the line number of every entry ("line").
    /// Query: print "file:line: " before each result (or add "line" and
    /// "path" with --json).
    #[arg(long)]
    with_location: bool,

    /// --from-json: write each document back to the file named by its "path".
    #[arg(short, long, requires = "from_json")]
    write: bool,

    /// Do not print parser warnings.
    #[arg(short, long)]
    quiet: bool,
}

/// Exit codes, as in jq.
const EXIT_FALSY: u8 = 1;
const EXIT_USAGE: u8 = 2;
const EXIT_COMPILE: u8 = 3;
const EXIT_RUNTIME: u8 = 5;

const EXTENSIONS: &[&str] = &["txt", "gui", "gfx", "mod", "asset"];

fn main() -> ExitCode {
    // Windows gives the main thread only 1 MiB of stack, which deeply nested
    // (up to `MAX_DEPTH`) blocks overflow.  Run on a thread with a bigger one.
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(real_main)
        .expect("failed to start the main thread")
        .join()
        // A panic has already been reported; exit as an unwound main would.
        .unwrap_or(ExitCode::from(101))
}

fn real_main() -> ExitCode {
    let mut cli = Cli::parse();
    let result = if cli.to_json || cli.from_json {
        if let Some(f) = cli.filter.take() {
            cli.files.insert(0, PathBuf::from(f));
        }
        if cli.to_json {
            run_to_json(&cli)
        } else {
            run_from_json(&cli)
        }
        .map(|ok| {
            if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        })
    } else {
        run_query(&cli)
    };
    match result {
        Ok(code) => code,
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pdxq: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Expands directories into the script files they contain, sorted.  With
/// `loc`, localisation files (`*l_english.yml` etc.) are included.
fn collect_inputs(files: &[PathBuf], loc: bool) -> io::Result<Vec<Option<PathBuf>>> {
    if files.is_empty() {
        return Ok(vec![None]);
    }
    let mut out = Vec::new();
    for f in files {
        if f.as_os_str() == "-" {
            out.push(None);
        } else if f.is_dir() {
            let mut found = Vec::new();
            walk(f, loc, &mut Vec::new(), &mut found)?;
            found.sort();
            out.extend(found.into_iter().map(Some));
        } else {
            out.push(Some(f.clone()));
        }
    }
    Ok(out)
}

/// Collects the script files (and, with `loc`, localisation files) under
/// `dir`.  `ancestors` holds the canonical
/// paths of the directories being walked, so that a symbolic link back to one
/// of them is reported and skipped instead of being followed forever.
fn walk(
    dir: &Path,
    loc: bool,
    ancestors: &mut Vec<PathBuf>,
    out: &mut Vec<PathBuf>,
) -> io::Result<()> {
    let canonical = std::fs::canonicalize(dir)?;
    if ancestors.contains(&canonical) {
        eprintln!(
            "pdxq: {}: warning: skipping a directory loop (symbolic link to {})",
            dir.display(),
            canonical.display()
        );
        return Ok(());
    }
    ancestors.push(canonical);
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            walk(&path, loc, ancestors, out)?;
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
            || (loc && pdxq::loc::is_localisation_file_name(&path))
        {
            out.push(path);
        }
    }
    ancestors.pop();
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
    for path in collect_inputs(&cli.files, false)? {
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
        if path.as_deref().is_some_and(pdxq::loc::is_localisation_path) {
            eprintln!("pdxq: {name}: localisation files cannot be converted to JSON yet");
            ok = false;
            continue;
        }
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
        let lines = cli.with_location.then(|| LineIndex::new(&parsed.source));
        let opts = ToJsonOptions {
            trivia: !cli.no_trivia,
            lines: lines.as_ref(),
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
            let bytes = match pdxq::write_bytes(&doc) {
                Ok(b) => b,
                Err(e) => {
                    let target = value.get("path").and_then(|p| p.as_str()).unwrap_or(&name);
                    eprintln!("pdxq: {target}:{e}");
                    ok = false;
                    continue;
                }
            };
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

/// Decodes a query file: UTF-8 (BOM optional) or UTF-16 with BOM.
fn decode_query_file(bytes: &[u8]) -> Result<String, &'static str> {
    let utf16 = |rest: &[u8], from: fn([u8; 2]) -> u16| {
        let (pairs, []) = rest.as_chunks::<2>() else {
            return Err("invalid UTF-16");
        };
        let units = pairs.iter().map(|&c| from(c));
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map_err(|_| "invalid UTF-16")
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => std::str::from_utf8(rest).map(str::to_owned),
        [0xFF, 0xFE, rest @ ..] => return utf16(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => return utf16(rest, u16::from_be_bytes),
        _ => std::str::from_utf8(bytes).map(str::to_owned),
    }
    .map_err(|_| "not UTF-8; save the file as UTF-8")
}

fn run_query(cli: &Cli) -> io::Result<ExitCode> {
    let mut files = cli.files.clone();
    let owned;
    let src = if let Some(path) = &cli.from_file {
        if let Some(f) = &cli.filter {
            files.insert(0, PathBuf::from(f));
        }
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("pdxq: {}: {e}", path.display());
                return Ok(ExitCode::from(EXIT_USAGE));
            }
        };
        owned = match decode_query_file(&bytes) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("pdxq: {}: {e}", path.display());
                return Ok(ExitCode::from(EXIT_USAGE));
            }
        };
        owned.as_str()
    } else if let Some(f) = cli.filter.as_deref() {
        f
    } else {
        eprintln!("pdxq: no query given; try 'pdxq .' or see --help");
        return Ok(ExitCode::from(EXIT_USAGE));
    };
    let query = match Query::parse(src) {
        Ok(q) => q,
        Err(e) => {
            eprintln!("pdxq: syntax error: {}", e.render(src));
            return Ok(ExitCode::from(EXIT_COMPILE));
        }
    };
    let mut env = Env::default();
    for pair in cli.arg.chunks(2) {
        env = env.bind(&pair[0], Val::str(pair[1].as_str()));
    }
    if !cli.loc.is_empty() {
        match load_loc(cli) {
            Ok(table) => env = env.with_loc(table),
            Err(e) => {
                eprintln!("pdxq: {e}");
                return Ok(ExitCode::from(EXIT_USAGE));
            }
        }
    }

    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let mut code = 0u8;
    let mut runtime_error = false;
    let mut last: Option<bool> = None;
    let mut run = |input: &Val, out: &mut io::BufWriter<io::StdoutLock>| -> io::Result<()> {
        match query.run(input, &env) {
            Ok(results) => {
                for v in &results {
                    print_result(cli, v, out)?;
                }
                if let Some(v) = results.last() {
                    last = Some(v.truthy());
                }
            }
            Err(e) => {
                let file = match input {
                    Val::Node(n) => n.doc.path.as_deref().unwrap_or("<stdin>"),
                    _ => "<input>",
                };
                eprintln!("pdxq: error ({file}): {}", e.message());
                runtime_error = true;
            }
        }
        Ok(())
    };

    if cli.null_input {
        run(&Val::Null, &mut out)?;
    } else {
        let mut inputs = Vec::new();
        for path in collect_inputs(&files, true)? {
            let name = path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "<stdin>".into());
            let parsed = match read_input(path.as_deref()) {
                Ok(b) => pdxq::parse_file(&b, path.as_deref()).map_err(|e| format!("{name}:{e}")),
                Err(e) => Err(format!("{name}: {e}")),
            };
            let parsed = match parsed {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("pdxq: {e}");
                    code = code.max(EXIT_USAGE);
                    continue;
                }
            };
            if !cli.quiet {
                for w in &parsed.warnings {
                    eprintln!("pdxq: {name}:{w}");
                }
            }
            let path_str = path.map(|p| p.to_string_lossy().into_owned());
            let input = pdxq::query::input_of(parsed, path_str);
            if cli.slurp {
                inputs.push(input);
            } else {
                run(&input, &mut out)?;
            }
        }
        if cli.slurp {
            run(&Val::Arr(std::rc::Rc::new(inputs)), &mut out)?;
        }
    }
    out.flush()?;
    if runtime_error {
        code = EXIT_RUNTIME;
    }
    if code == 0 && cli.exit_status && last != Some(true) {
        code = EXIT_FALSY;
    }
    Ok(ExitCode::from(code))
}

/// Reads the localisation files named by --loc into a table.
fn load_loc(cli: &Cli) -> Result<LocTable, String> {
    let mut files = Vec::new();
    for p in &cli.loc {
        if p.is_dir() {
            let mut found = Vec::new();
            walk_loc(p, &mut found).map_err(|e| format!("{}: {e}", p.display()))?;
            found.sort();
            files.extend(found);
        } else {
            files.push(p.clone());
        }
    }
    // Files in a `replace` folder override the others.
    let in_replace = |p: &PathBuf| {
        p.components()
            .any(|c| c.as_os_str().eq_ignore_ascii_case("replace"))
    };
    files.sort_by_key(|p| !in_replace(p));

    let mut table = LocTable::new();
    for path in files {
        let name = path.display().to_string();
        let bytes = std::fs::read(&path).map_err(|e| format!("{name}: {e}"))?;
        let parsed = pdxq::loc::parse_bytes(&bytes);
        if !cli.quiet {
            for w in &parsed.warnings {
                eprintln!("pdxq: {name}:{w}");
            }
        }
        table.add(&pdxq::query::input_of(parsed, Some(name)), &cli.lang);
    }
    if table.is_empty() && !cli.quiet {
        eprintln!(
            "pdxq: warning: --loc found no texts for l_{}; check --loc and --lang",
            cli.lang
        );
    }
    if table.duplicates() > 0 && !cli.quiet {
        eprintln!(
            "pdxq: warning: --loc: {} texts have a key that was already defined; the first one is used",
            table.duplicates()
        );
    }
    Ok(table)
}

fn walk_loc(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            walk_loc(&path, out)?;
        } else if pdxq::loc::is_localisation_file_name(&path) {
            out.push(path);
        }
    }
    Ok(())
}

fn print_result(cli: &Cli, v: &Val, out: &mut impl Write) -> io::Result<()> {
    if cli.json {
        let j = output::to_json_value(v, cli.with_location);
        if cli.compact {
            serde_json::to_writer(&mut *out, &j)?;
        } else {
            serde_json::to_writer_pretty(&mut *out, &j)?;
        }
        return out.write_all(b"\n");
    }
    if cli.with_location
        && let Some(loc) = output::location(v)
    {
        out.write_all(loc.as_bytes())?;
    }
    let text = if cli.raw_output {
        output::to_raw(v)
    } else {
        output::to_pdx(v)
    };
    out.write_all(text.as_bytes())?;
    if !text.ends_with('\n') {
        out.write_all(b"\n")?;
    }
    Ok(())
}
