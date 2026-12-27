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

use crate::cst::{Block, Document, Encoding, Entry, Format, Key, Operator, Scalar, Text, Value};
use crate::parser::{ParseError, Parsed, Warning, decode_and_parse, detect_newline, split_bom};
use std::ops::Range;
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
    decode_and_parse(bytes, |bom, t| Ok::<_, ParseError>(parse_source(bom, t)))
        .expect("the localisation parser does not fail")
}

/// Parses text.  A leading BOM character, if any, is recorded and stripped.
pub fn parse_str(text: &str) -> Parsed {
    let (bom, source) = split_bom(text.to_string());
    parse_source(bom, source)
}

fn parse_source(bom: bool, source: Text) -> Parsed {
    let text = source.as_str();
    let mut warnings = Vec::new();
    let mut top: Vec<Entry> = Vec::new();
    // Index in `top` of the language header that texts go into.
    let mut header: Option<usize> = None;
    // Where the trivia since the end of the last entry starts.
    let mut pending = 0;

    let mut start = 0;
    for (no, raw) in text.split_inclusive('\n').enumerate() {
        let line_no = no + 1;
        let offset = start;
        start += raw.len();
        let content = strip_terminator(raw);
        let indent_len = content.len() - content.trim_start_matches([' ', '\t']).len();
        let (indent, body) = content.split_at(indent_len);
        if body.is_empty() || body.starts_with('#') {
            continue;
        }
        let warn = |warnings: &mut Vec<Warning>, msg: &str| {
            warnings.push(Warning {
                message: msg.into(),
                line: line_no,
                column: indent.chars().count() + 1,
            })
        };
        let body_start = offset + indent_len;
        let Some(line) = parse_line(body) else {
            warn(&mut warnings, "not a localisation entry; ignored");
            continue;
        };
        let part = |r: Range<usize>| source.slice(body_start + r.start..body_start + r.end);
        let before = source.slice(pending..body_start);
        let key = |version, after_op| Key {
            scalar: Scalar::bare(part(line.key.clone())),
            after_key: Some(Text::new()),
            op: Operator::Eq,
            after_op: Some(after_op),
            version,
        };
        match line.value {
            None => {
                if line.version.is_some() || !is_language_key(&body[line.key.clone()]) {
                    warn(&mut warnings, "entry without text; ignored");
                    continue;
                }
                top.push(Entry {
                    before: Some(before),
                    key: Some(key(None, Text::new())),
                    value: Value::Block(Block {
                        entries: Vec::new(),
                        close: Some(Text::new()),
                        closed: true,
                    }),
                    after: Some(part(line.after)),
                    offset: body_start,
                });
                header = Some(top.len() - 1);
            }
            Some(value) => {
                if !value.closed {
                    warn(&mut warnings, "text has no closing '\"'");
                }
                let entry = Entry {
                    before: Some(before),
                    key: Some(key(line.version.map(part), part(line.after_op))),
                    value: Value::Scalar(Scalar {
                        text: part(value.text),
                        quoted: value.quoted,
                    }),
                    after: Some(part(line.after)),
                    offset: body_start,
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
        pending = offset + content.len();
    }

    let document = Document {
        bom,
        encoding: Encoding::Utf8,
        format: Format::Localisation,
        newline: detect_newline(text).to_string(),
        indent: " ".into(),
        entries: top,
        end: Some(source.slice(pending..source.len())),
    };
    Parsed {
        document,
        warnings,
        source,
    }
}

fn strip_terminator(raw: &str) -> &str {
    match raw.strip_suffix('\n') {
        Some(line) => line.strip_suffix('\r').unwrap_or(line),
        None => raw,
    }
}

/// The parts of a line, as byte ranges.
struct Line {
    key: Range<usize>,
    version: Option<Range<usize>>,
    after_op: Range<usize>,
    /// `None` for a line with only `key:`, like a language header.
    value: Option<LineValue>,
    /// Whitespace and comment after the value (or after the `:` of a header).
    after: Range<usize>,
}

struct LineValue {
    text: Range<usize>,
    quoted: bool,
    closed: bool,
}

/// Parses `KEY:0 "text" # comment` (without the indentation).
fn parse_line(body: &str) -> Option<Line> {
    let key_len = body
        .find(|c: char| c == ':' || c == '"' || c == '#' || c.is_whitespace())
        .unwrap_or(body.len());
    if key_len == 0 || !body[key_len..].starts_with(':') {
        return None;
    }
    // The end of the characters in `set` that start at `from`.
    let skip = |from: usize, set: &[char]| body.len() - body[from..].trim_start_matches(set).len();
    let digits = key_len + 1;
    let digits_end = skip(digits, &['0', '1', '2', '3', '4', '5', '6', '7', '8', '9']);
    let version = (digits_end > digits).then_some(digits..digits_end);
    let start = skip(digits_end, &[' ', '\t']);
    let rest = &body[start..];
    if rest.is_empty() || rest.starts_with('#') {
        return Some(Line {
            key: 0..key_len,
            version,
            after_op: digits_end..digits_end,
            value: None,
            after: digits_end..body.len(),
        });
    }
    if version.is_none() && start == digits_end && !rest.starts_with('"') {
        // `foo:bar` is not an entry.
        return None;
    }
    let quoted_len = rest.strip_prefix('"').and_then(closing_quote);
    let (value, after) = match quoted_len {
        Some(len) => {
            let text = start + 1..start + 1 + len;
            let after = text.end + 1;
            let value = LineValue {
                text,
                quoted: true,
                closed: true,
            };
            (value, after)
        }
        None => {
            let end = start + unquoted_len(rest);
            let value = LineValue {
                text: start..end,
                quoted: false,
                closed: !rest.starts_with('"'),
            };
            (value, end)
        }
    };
    Some(Line {
        key: 0..key_len,
        version,
        after_op: digits_end..start,
        value: Some(value),
        after: after..body.len(),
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

/// The length of an unquoted value, without the whitespace and comment after it.
fn unquoted_len(s: &str) -> usize {
    let mut end = s.len();
    let bytes = s.as_bytes();
    for (i, _) in s.match_indices('#') {
        if i > 0 && (bytes[i - 1] == b' ' || bytes[i - 1] == b'\t') {
            end = i;
            break;
        }
    }
    s[..end].trim_end_matches([' ', '\t']).len()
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
            Value::Scalar(s) if s.quoted => {
                let new = f(&s.text);
                // Unchanged text stays a part of the source.
                if s.text != new {
                    s.text = new.into();
                }
            }
            Value::Scalar(_) => {}
            Value::Block(b) => map_texts(&mut b.entries, f),
            Value::Tagged(t) => map_texts(&mut t.block.entries, f),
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
    e.before = Some(Text::new());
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
                c.before = Some(Text::new());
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
        Value::Block(b) => write_block(out, doc, e, b, depth),
        Value::Tagged(t) => write_block(out, doc, e, &t.block, depth),
    }
}

fn write_block(out: &mut String, doc: &Document, e: &Entry, b: &Block, depth: usize) {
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
                    k.scalar.text.to_string(),
                    k.version.as_ref().map(Text::to_string),
                    s.text.to_string(),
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
