//! Lossless parser and writer for localisation files (`*_l_english.yml`).
//!
//! The files look like YAML but are not: the text runs from the first `"`
//! to the last one on the line, so `"§Y"Expert"§! trait."` is one text with
//! unescaped quotes inside.
//!
//! ```text
//! l_english:
//!  GER_army_reform:0 "Army Reform" # comment
//!  GER_army_reform_desc: "..."
//! ```
//!
//! The file becomes a [`Document`] with [`Format::Localisation`]: each
//! language header is a top-level entry whose block holds the texts, so the
//! query language works on it unchanged (`.l_english.GER_army_reform`).
//! Every byte is kept in the trivia, so [`write_document`] reproduces the
//! file exactly.

use crate::cst::{Block, Document, Encoding, Entry, Format, Key, Operator, Scalar, Value};
use crate::parser::{ParseError, Parsed, Warning, decode_and_parse, detect_newline};
use std::path::Path;

/// Whether a file given by name should be read as localisation: `.yml` or
/// `.yaml`.
pub fn is_localisation_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("yml") || e.eq_ignore_ascii_case("yaml"))
}

/// Whether a file found in a directory is a localisation file: a `.yml`
/// whose name ends with `l_<language>`, like the game requires
/// (`focus_l_english.yml`, `GER - Germany l_english.yml`).  Other `.yml`
/// files, such as CI settings, are skipped.
pub fn is_localisation_file_name(path: &Path) -> bool {
    if !path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("yml"))
    {
        return false;
    }
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let stem = stem.to_ascii_lowercase();
    stem.match_indices("l_").any(|(i, _)| {
        let lang = &stem[i + 2..];
        (i == 0 || !stem.as_bytes()[i - 1].is_ascii_alphanumeric())
            && !lang.is_empty()
            && lang.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    })
}

/// Whether text looks like a localisation file: its first line that is not
/// blank or a comment is a language header such as `l_english:`.
pub fn looks_like_localisation(text: &str) -> bool {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for line in text.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let head = t.split('#').next().unwrap_or("").trim_end();
        return head
            .strip_suffix(':')
            .is_some_and(|k| is_language_key(k) && !k.contains(char::is_whitespace));
    }
    false
}

fn is_language_key(k: &str) -> bool {
    k.strip_prefix("l_").is_some_and(|rest| {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

/// Decodes raw bytes and parses them.  Never fails: lines that are not
/// entries are kept as trivia and reported as warnings.
pub fn parse_bytes(bytes: &[u8]) -> Parsed {
    decode_and_parse(bytes, |t| Ok::<_, ParseError>(parse_str(t)))
        .expect("the localisation parser does not fail")
}

/// Parses text.  A leading BOM character, if any, is recorded and stripped.
pub fn parse_str(text: &str) -> Parsed {
    let (bom, text) = match text.strip_prefix('\u{feff}') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let mut warnings = Vec::new();
    let mut top: Vec<Entry> = Vec::new();
    // Index in `top` of the language header that texts go into.
    let mut header: Option<usize> = None;
    // Trivia since the end of the last entry.
    let mut pending = String::new();

    let mut start = 0;
    for (no, raw) in text.split_inclusive('\n').enumerate() {
        let line_no = no + 1;
        let offset = start;
        start += raw.len();
        let (content, term) = split_terminator(raw);
        let indent_len = content.len() - content.trim_start_matches([' ', '\t']).len();
        let (indent, body) = content.split_at(indent_len);
        if body.is_empty() || body.starts_with('#') {
            pending.push_str(raw);
            continue;
        }
        let warn = |warnings: &mut Vec<Warning>, msg: &str| {
            warnings.push(Warning {
                message: msg.into(),
                line: line_no,
                column: indent.chars().count() + 1,
            })
        };
        let Some(line) = parse_line(body) else {
            warn(&mut warnings, "not a localisation entry; ignored");
            pending.push_str(raw);
            continue;
        };
        let before = std::mem::take(&mut pending) + indent;
        let key = |version, after_op| Key {
            scalar: Scalar::bare(line.key),
            after_key: Some(String::new()),
            op: Operator::Eq,
            after_op: Some(after_op),
            version,
        };
        match line.value {
            None => {
                if line.version.is_some() || !is_language_key(line.key) {
                    warn(&mut warnings, "entry without text; ignored");
                    pending = before;
                    pending.push_str(body);
                    pending.push_str(term);
                    continue;
                }
                top.push(Entry {
                    before: Some(before),
                    key: Some(key(None, String::new())),
                    value: Value::Block(Block {
                        entries: Vec::new(),
                        close: Some(String::new()),
                        closed: true,
                    }),
                    after: Some(line.after.to_string()),
                    offset: offset + indent_len,
                });
                header = Some(top.len() - 1);
            }
            Some(value) => {
                if !value.closed {
                    warn(&mut warnings, "text has no closing '\"'");
                }
                let entry = Entry {
                    before: Some(before),
                    key: Some(key(
                        line.version.map(str::to_owned),
                        line.after_op.to_string(),
                    )),
                    value: Value::Scalar(value.scalar),
                    after: Some(line.after.to_string()),
                    offset: offset + indent_len,
                };
                match header {
                    Some(h) => match &mut top[h].value {
                        Value::Block(b) => b.entries.push(entry),
                        _ => unreachable!(),
                    },
                    None => {
                        warn(
                            &mut warnings,
                            "entry before the language header (l_english:)",
                        );
                        top.push(entry);
                    }
                }
            }
        }
        pending.push_str(term);
    }

    let document = Document {
        bom,
        encoding: Encoding::Utf8,
        format: Format::Localisation,
        newline: detect_newline(text).to_string(),
        indent: " ".into(),
        entries: top,
        end: Some(pending),
    };
    Parsed {
        document,
        warnings,
        source: text.to_string(),
    }
}

fn split_terminator(raw: &str) -> (&str, &str) {
    if let Some(c) = raw.strip_suffix("\r\n") {
        (c, "\r\n")
    } else if let Some(c) = raw.strip_suffix('\n') {
        (c, "\n")
    } else {
        (raw, "")
    }
}

struct Line<'a> {
    key: &'a str,
    version: Option<&'a str>,
    after_op: &'a str,
    /// `None` for a line with only `key:`, like a language header.
    value: Option<Text>,
    /// Whitespace and comment after the value (or after the `:` of a header).
    after: &'a str,
}

struct Text {
    scalar: Scalar,
    closed: bool,
}

/// Parses `KEY:0 "text" # comment` (without the indentation).
fn parse_line(body: &str) -> Option<Line<'_>> {
    let key_len = body
        .find(|c: char| c == ':' || c == '"' || c == '#' || c.is_whitespace())
        .unwrap_or(body.len());
    if key_len == 0 || !body[key_len..].starts_with(':') {
        return None;
    }
    let key = &body[..key_len];
    let rest = &body[key_len + 1..];
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let version = (digits > 0).then(|| &rest[..digits]);
    let rest = &rest[digits..];
    let ws = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    let (after_op, rest) = rest.split_at(ws);
    if rest.is_empty() || rest.starts_with('#') {
        return Some(Line {
            key,
            version,
            after_op: "",
            value: None,
            after: &body[key_len + 1 + digits..],
        });
    }
    if version.is_none() && ws == 0 && !rest.starts_with('"') {
        // `foo:bar` is not an entry.
        return None;
    }
    let (value, after) = if let Some(inner) = rest.strip_prefix('"') {
        match closing_quote(inner) {
            Some(end) => (
                Text {
                    scalar: Scalar::quoted(&inner[..end]),
                    closed: true,
                },
                &inner[end + 1..],
            ),
            None => {
                let (text, after) = split_comment(rest);
                (
                    Text {
                        scalar: Scalar::bare(text),
                        closed: false,
                    },
                    after,
                )
            }
        }
    } else {
        let (text, after) = split_comment(rest);
        (
            Text {
                scalar: Scalar::bare(text),
                closed: true,
            },
            after,
        )
    };
    Some(Line {
        key,
        version,
        after_op,
        value: Some(value),
        after,
    })
}

/// The position of the `"` that closes a text, in the text after the
/// opening `"`.  It is the first `"` followed only by whitespace, or by
/// whitespace and a `#` comment.  Other quotes are part of the text.
fn closing_quote(inner: &str) -> Option<usize> {
    inner.match_indices('"').map(|(i, _)| i).find(|&i| {
        let after = &inner[i + 1..];
        let t = after.trim_start_matches([' ', '\t']);
        t.is_empty() || (t.starts_with('#') && t.len() < after.len())
    })
}

/// Splits an unquoted value from the whitespace and comment after it.
fn split_comment(s: &str) -> (&str, &str) {
    let mut end = s.len();
    let bytes = s.as_bytes();
    for (i, _) in s.match_indices('#') {
        if i > 0 && (bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') {
            end = i;
            break;
        }
    }
    let text = s[..end].trim_end_matches([' ', '\t']);
    (text, &s[text.len()..])
}

/// The text the game shows for a quoted value: `\"` is read as `"`.
/// Other backslash sequences, such as `\n`, are kept as written.
pub fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('"') => out.push('"'),
                Some(d) => {
                    out.push('\\');
                    out.push(d);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The inverse of [`unescape`]: writes `"` as `\"`.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => out.push_str("\\\""),
            // Keep `\x` a pair so that unescaping gives it back.
            '\\' => {
                out.push('\\');
                if let Some(&d) = chars.peek()
                    && d != '"'
                {
                    out.push(d);
                    chars.next();
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// Replaces the text of every quoted value with what the game shows
/// ([`unescape`]).  The query language works on this form; write it back
/// with [`escape_document`].
pub fn unescape_document(doc: &mut Document) {
    map_texts(&mut doc.entries, &|s| unescape(s));
}

/// The inverse of [`unescape_document`].
pub fn escape_document(doc: &mut Document) {
    map_texts(&mut doc.entries, &|s| escape(s));
}

fn map_texts(entries: &mut [Entry], f: &dyn Fn(&str) -> String) {
    for e in entries {
        match &mut e.value {
            Value::Scalar(s) if s.quoted => s.text = f(&s.text),
            Value::Scalar(_) => {}
            Value::Block(b) | Value::Tagged { block: b, .. } => map_texts(&mut b.entries, f),
        }
    }
}

/// Writes a localisation document back to text.  A parsed document is
/// reproduced byte for byte.
pub fn write_document(doc: &Document) -> String {
    let mut out = String::new();
    if doc.bom {
        out.push('\u{feff}');
    }
    for (i, e) in doc.entries.iter().enumerate() {
        write_entry(&mut out, doc, e, i == 0, 0);
    }
    match &doc.end {
        Some(end) => out.push_str(end),
        None => out.push_str(&doc.newline),
    }
    out
}

/// Writes one entry, without the trivia before it: `KEY:0 "text"`, or a
/// language header followed by its texts.
pub fn entry_to_string(doc: &Document, e: &Entry) -> String {
    let mut e = e.clone();
    e.before = Some(String::new());
    let mut out = String::new();
    write_entry(&mut out, doc, &e, true, depth_of(&e));
    out
}

/// Writes the texts of a language header, without the header.
pub fn block_to_string(doc: &Document, e: &Entry) -> String {
    let mut out = String::new();
    if let Value::Block(b) = &e.value {
        for (i, c) in b.entries.iter().enumerate() {
            let mut c = c.clone();
            if i == 0 {
                c.before = Some(String::new());
            }
            write_entry(&mut out, doc, &c, false, 1);
        }
    }
    out
}

fn depth_of(e: &Entry) -> usize {
    if matches!(e.value, Value::Scalar(_)) {
        1
    } else {
        0
    }
}

fn write_entry(out: &mut String, doc: &Document, e: &Entry, first: bool, depth: usize) {
    match &e.before {
        Some(b) => out.push_str(b),
        None if first && depth == 0 => {}
        None => {
            out.push_str(&doc.newline);
            out.push_str(&doc.indent.repeat(depth));
        }
    }
    if let Some(k) = &e.key {
        out.push_str(&k.scalar.text);
        if let Some(a) = &k.after_key {
            out.push_str(a);
        }
        out.push(':');
        if let Some(v) = &k.version {
            out.push_str(v);
        }
    }
    match &e.value {
        Value::Scalar(s) => {
            out.push_str(
                e.key
                    .as_ref()
                    .and_then(|k| k.after_op.as_deref())
                    .unwrap_or(" "),
            );
            if s.quoted {
                out.push('"');
                out.push_str(&s.text);
                out.push('"');
            } else {
                out.push_str(&s.text);
            }
            if let Some(a) = &e.after {
                out.push_str(a);
            }
        }
        Value::Block(b) | Value::Tagged { block: b, .. } => {
            if let Some(a) = &e.after {
                out.push_str(a);
            }
            for c in &b.entries {
                write_entry(out, doc, c, false, depth + 1);
            }
            if let Some(c) = &b.close {
                out.push_str(c);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(doc: &Document) -> Vec<(String, Option<String>, String, bool)> {
        let Value::Block(b) = &doc.entries[0].value else {
            panic!()
        };
        b.entries
            .iter()
            .map(|e| {
                let k = e.key.as_ref().unwrap();
                let Value::Scalar(s) = &e.value else { panic!() };
                (
                    k.scalar.text.clone(),
                    k.version.clone(),
                    s.text.clone(),
                    s.quoted,
                )
            })
            .collect()
    }

    #[test]
    fn parses_and_roundtrips() {
        let src = "\u{feff}# head\r\nl_english: # lang\r\n KEY:0 \"Text\"\r\n\r\n  # c\r\n B: \"§Y\"Quoted\"§! x.\" # \"tail\"\r\n C:1 \"a \\\"b\\\"\"\r\n";
        let p = parse_str(src);
        assert!(p.warnings.is_empty(), "{:?}", p.warnings);
        assert_eq!(p.document.entries.len(), 1);
        assert_eq!(
            texts(&p.document),
            vec![
                ("KEY".into(), Some("0".into()), "Text".into(), true),
                ("B".into(), None, "§Y\"Quoted\"§! x.".into(), true),
                ("C".into(), Some("1".into()), "a \\\"b\\\"".into(), true),
            ]
        );
        assert_eq!(write_document(&p.document), src);
    }

    #[test]
    fn keeps_odd_lines() {
        let src = "l_english:\n BROKEN:0 \"no end\n just text\n OK: bare value # c\n K:\n";
        let p = parse_str(src);
        assert_eq!(p.warnings.len(), 3, "{:?}", p.warnings);
        assert_eq!(write_document(&p.document), src);
        let t = texts(&p.document);
        assert_eq!(t[0].2, "\"no end");
        assert_eq!(t[1].2, "bare value");
    }

    #[test]
    fn file_names() {
        assert!(is_localisation_file_name(Path::new(
            "a/focus_l_english.yml"
        )));
        assert!(is_localisation_file_name(Path::new("l_simp_chinese.yml")));
        assert!(is_localisation_file_name(Path::new(
            "GER - Germany l_english.yml"
        )));
        assert!(is_localisation_file_name(Path::new("02 x l_braz_por.yml")));
        assert!(!is_localisation_file_name(Path::new("model.yml")));
        assert!(!is_localisation_file_name(Path::new(
            ".github/workflows/ci.yml"
        )));
        assert!(!is_localisation_file_name(Path::new("focus_l_english.txt")));
    }

    #[test]
    fn escapes() {
        assert_eq!(unescape(r#"a \"b\" \n c\"#), r#"a "b" \n c\"#);
        for t in [r#"a "b" \n c\"#, r#"x\\"y"#, r#"\"#, ""] {
            assert_eq!(unescape(&escape(t)), t, "{t}");
        }
    }

    #[test]
    fn sniffing() {
        assert!(looks_like_localisation(
            "\u{feff}# x\n\nl_english:\n A: \"b\""
        ));
        assert!(!looks_like_localisation("focus_tree = {}"));
    }

    #[test]
    fn single_entries() {
        let p = parse_str("l_english:\n # c\n A:0 \"x\" # t\n B: \"y\"\n");
        let h = &p.document.entries[0];
        let Value::Block(b) = &h.value else { panic!() };
        assert_eq!(entry_to_string(&p.document, &b.entries[0]), "A:0 \"x\" # t");
        assert_eq!(
            entry_to_string(&p.document, h),
            "l_english:\n # c\n A:0 \"x\" # t\n B: \"y\""
        );
        assert_eq!(block_to_string(&p.document, h), "A:0 \"x\" # t\n B: \"y\"");
    }
}
