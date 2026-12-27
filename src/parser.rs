//! Lossless parser for Clausewitz / PDX script.
//!
//! The parser is tolerant where the game is: a stray `}` at the top level and
//! a missing `}` at the end of the file are accepted (and reported as
//! warnings) without losing any text.

use crate::cst::{
    Block, Document, Encoding, Entry, Format, Key, Operator, Scalar, Tagged, Text, Value,
    is_value_tag,
};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
    pub line: usize,
    pub column: usize,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for ParseError {}

/// A problem the parser recovered from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub message: String,
    pub line: usize,
    pub column: usize,
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: warning: {}",
            self.line, self.column, self.message
        )
    }
}

#[derive(Debug)]
pub struct Parsed {
    pub document: Document,
    pub warnings: Vec<Warning>,
    /// The decoded source text (without the BOM).  Entry offsets point into it,
    /// and the texts in the document are parts of it.
    pub source: Text,
}

/// Decodes raw bytes and parses them.
pub fn parse_bytes(bytes: &[u8]) -> Result<Parsed, ParseError> {
    decode_and_parse(bytes, parse_source)
}

/// Strips a UTF-8 BOM, decodes the rest (as Windows-1252 if it is not UTF-8) and
/// parses it with `parse`.
pub(crate) fn decode_and_parse(
    bytes: &[u8],
    parse: impl FnOnce(bool, Text) -> Result<Parsed, ParseError>,
) -> Result<Parsed, ParseError> {
    let (bom, rest) = match bytes.strip_prefix(b"\xEF\xBB\xBF") {
        Some(rest) => (true, rest),
        None => (false, bytes),
    };
    let (text, encoding) = match std::str::from_utf8(rest) {
        Ok(s) => (s.to_string(), Encoding::Utf8),
        Err(_) => {
            let (text, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(rest);
            (text.into_owned(), Encoding::Windows1252)
        }
    };
    if text.len() > Text::MAX_LEN {
        return Err(ParseError {
            message: "files larger than 4 GiB are not supported".into(),
            line: 1,
            column: 1,
        });
    }
    let (_, text) = split_bom(text);
    let mut parsed = parse(bom, text)?;
    parsed.document.encoding = encoding;
    if encoding == Encoding::Windows1252 {
        parsed.warnings.insert(
            0,
            Warning {
                message: "file is not valid UTF-8; decoded as Windows-1252".into(),
                line: 1,
                column: 1,
            },
        );
    }
    Ok(parsed)
}

/// Parses text.  A leading BOM character, if any, is recorded and stripped.
pub fn parse_str(text: &str) -> Result<Parsed, ParseError> {
    let (bom, source) = split_bom(text.to_string());
    parse_source(bom, source)
}

/// Splits off a leading BOM character.
pub(crate) fn split_bom(text: String) -> (bool, Text) {
    let bom = text.starts_with('\u{feff}');
    let text = Text::from(text);
    let start = if bom { '\u{feff}'.len_utf8() } else { 0 };
    (bom, text.slice(start..text.len()))
}

fn parse_source(bom: bool, source: Text) -> Result<Parsed, ParseError> {
    let text = source.as_str();
    let mut p = Parser {
        source: &source,
        src: text,
        pos: 0,
        warnings: Vec::new(),
        depth: 0,
    };
    let (entries, end, _) = p.parse_entries(true)?;
    let document = Document {
        bom,
        encoding: Encoding::Utf8,
        format: Format::Script,
        newline: detect_newline(text).to_string(),
        indent: detect_indent(text),
        entries,
        end: Some(end),
    };
    Ok(Parsed {
        document,
        warnings: p.warnings,
        source,
    })
}

pub(crate) fn detect_newline(text: &str) -> &'static str {
    if text.contains("\r\n") { "\r\n" } else { "\n" }
}

fn detect_indent(text: &str) -> String {
    for line in text.lines() {
        let trimmed = line.trim_start_matches([' ', '\t']);
        if trimmed.is_empty() || trimmed.len() == line.len() {
            continue;
        }
        if line.starts_with('\t') {
            return "\t".into();
        }
        let n = line.len() - line.trim_start_matches(' ').len();
        if (2..=8).contains(&n) {
            return " ".repeat(n);
        }
        return "\t".into();
    }
    "\t".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tok {
    Eof,
    Open,
    Close,
    Op(Operator, usize),
    Bare(usize),
    Quoted(usize),
}

pub(crate) fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c)
}

/// Bytes that end a bare scalar.
pub(crate) fn is_delim(b: u8) -> bool {
    is_ws(b) || matches!(b, b'{' | b'}' | b'=' | b'<' | b'>' | b'"' | b'#')
}

/// Length of the bare scalar starting at the beginning of `s` (0 if none).
pub(crate) fn bare_len(s: &[u8]) -> usize {
    let mut i = 0;
    while i < s.len() {
        let b = s[i];
        if is_delim(b) {
            break;
        }
        // `!=` and `?=` are operators even when written without spaces.
        if (b == b'!' || b == b'?') && s.get(i + 1) == Some(&b'=') {
            break;
        }
        i += 1;
    }
    i
}

/// Returns the operator at the beginning of `s` and its length.
fn op_at(s: &[u8]) -> Option<(Operator, usize)> {
    let two = |a, b| s.len() >= 2 && s[0] == a && s[1] == b;
    if two(b'<', b'=') {
        Some((Operator::Le, 2))
    } else if two(b'>', b'=') {
        Some((Operator::Ge, 2))
    } else if two(b'!', b'=') {
        Some((Operator::Ne, 2))
    } else if two(b'=', b'=') {
        Some((Operator::EqEq, 2))
    } else if two(b'?', b'=') {
        Some((Operator::Exists, 2))
    } else {
        match s.first() {
            Some(b'=') => Some((Operator::Eq, 1)),
            Some(b'<') => Some((Operator::Lt, 1)),
            Some(b'>') => Some((Operator::Gt, 1)),
            _ => None,
        }
    }
}

/// The deepest block nesting the parser accepts.
///
/// The parser, the writer, the JSON conversion and the query evaluator all
/// recurse once per level, so an unbounded depth would overflow the stack and
/// abort the process.  Real game files stay far below this (the vanilla HOI4
/// files nest a few dozen levels at most).
pub const MAX_DEPTH: usize = 1000;

struct Parser<'a> {
    /// The whole text; the strings in the tree are parts of it.
    source: &'a Text,
    /// The same text as `source`.
    src: &'a str,
    pos: usize,
    warnings: Vec<Warning>,
    /// The number of blocks currently open.
    depth: usize,
}

impl<'a> Parser<'a> {
    fn bytes(&self) -> &'a [u8] {
        self.src.as_bytes()
    }

    fn error<T>(&self, at: usize, message: impl Into<String>) -> Result<T, ParseError> {
        let (line, column) = crate::cst::line_col(self.src, at);
        Err(ParseError {
            message: message.into(),
            line,
            column,
        })
    }

    fn warn(&mut self, at: usize, message: impl Into<String>) {
        let (line, column) = crate::cst::line_col(self.src, at);
        self.warnings.push(Warning {
            message: message.into(),
            line,
            column,
        });
    }

    /// Consumes whitespace and comments.  At the top level a stray `}` is
    /// consumed too, as part of the trivia.
    fn trivia(&mut self, top_level: bool) -> Text {
        let start = self.pos;
        let b = self.bytes();
        loop {
            match b.get(self.pos) {
                Some(&c) if is_ws(c) => self.pos += 1,
                Some(b'#') => {
                    while let Some(&c) = b.get(self.pos) {
                        if c == b'\n' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                Some(b'}') if top_level => {
                    self.warn(self.pos, "unmatched '}' ignored");
                    self.pos += 1;
                }
                _ => break,
            }
        }
        self.source.slice(start..self.pos)
    }

    /// Consumes a trailing comment on the same line (`  # ...`), not
    /// including the newline.  Returns an empty string, consuming nothing,
    /// when there is no such comment.
    fn trailing_comment(&mut self) -> Text {
        let b = self.bytes();
        let mut i = self.pos;
        while matches!(b.get(i), Some(b' ' | b'\t')) {
            i += 1;
        }
        if b.get(i) != Some(&b'#') {
            return Text::new();
        }
        while let Some(&c) = b.get(i) {
            if c == b'\n' {
                break;
            }
            i += 1;
        }
        // Keep a `\r` of a CRLF with the line ending, not the comment.
        if i > self.pos && b.get(i) == Some(&b'\n') && b[i - 1] == b'\r' {
            i -= 1;
        }
        let s = self.source.slice(self.pos..i);
        self.pos = i;
        s
    }

    fn peek(&self) -> Result<Tok, ParseError> {
        let b = &self.bytes()[self.pos..];
        let Some(&c) = b.first() else {
            return Ok(Tok::Eof);
        };
        Ok(match c {
            b'{' => Tok::Open,
            b'}' => Tok::Close,
            b'"' => {
                let mut i = 1;
                loop {
                    match b.get(i) {
                        None => return self.error(self.pos, "unterminated quoted string"),
                        Some(b'\\') => i += 2,
                        Some(b'"') => break Tok::Quoted(i + 1),
                        Some(_) => i += 1,
                    }
                }
            }
            _ => {
                if let Some((op, n)) = op_at(b) {
                    Tok::Op(op, n)
                } else {
                    let n = bare_len(b);
                    debug_assert!(n > 0);
                    Tok::Bare(n)
                }
            }
        })
    }

    fn scalar(&mut self, tok: Tok) -> Scalar {
        match tok {
            Tok::Bare(n) => {
                let s = Scalar::bare(self.source.slice(self.pos..self.pos + n));
                self.pos += n;
                s
            }
            Tok::Quoted(n) => {
                let s = Scalar::quoted(self.source.slice(self.pos + 1..self.pos + n - 1));
                self.pos += n;
                s
            }
            _ => unreachable!(),
        }
    }

    /// Parses statements until `}` (when nested) or the end of the file.
    /// Returns the entries, the trivia before the end, and whether a closing
    /// `}` was consumed.
    fn parse_entries(&mut self, top_level: bool) -> Result<(Vec<Entry>, Text, bool), ParseError> {
        let mut entries = Vec::new();
        loop {
            let before = self.trivia(top_level);
            let start = self.pos;
            let tok = self.peek()?;
            let (key, value) = match tok {
                Tok::Eof => {
                    entries.shrink_to_fit();
                    return Ok((entries, before, false));
                }
                Tok::Close => {
                    self.pos += 1;
                    // Most blocks hold one or two entries, but a `Vec` starts
                    // with room for four, and entries are large.
                    entries.shrink_to_fit();
                    return Ok((entries, before, true));
                }
                Tok::Open => (None, self.block(start)?),
                Tok::Op(op, _) => {
                    return self.error(start, format!("unexpected operator '{}'", op.as_str()));
                }
                Tok::Bare(_) | Tok::Quoted(_) => {
                    let scalar = self.scalar(tok);
                    let save = self.pos;
                    let after_key = self.trivia(false);
                    match self.peek()? {
                        Tok::Op(op, n) => {
                            self.pos += n;
                            let after_op = self.trivia(false);
                            let value = self.value()?;
                            let key = Key {
                                scalar,
                                after_key: Some(after_key),
                                op,
                                after_op: Some(after_op),
                                version: None,
                            };
                            (Some(key), value)
                        }
                        Tok::Open => {
                            let at = self.pos;
                            let key = Key {
                                scalar,
                                after_key: Some(after_key),
                                op: Operator::Implicit,
                                after_op: Some(Text::new()),
                                version: None,
                            };
                            (Some(key), self.block(at)?)
                        }
                        _ => {
                            self.pos = save;
                            (None, Value::Scalar(scalar))
                        }
                    }
                }
            };
            let after = self.trailing_comment();
            entries.push(Entry {
                before: Some(before),
                key,
                value,
                after: Some(after),
                offset: start,
            });
        }
    }

    /// Parses a value after an operator.
    fn value(&mut self) -> Result<Value, ParseError> {
        let at = self.pos;
        match self.peek()? {
            Tok::Open => self.block(at),
            tok @ (Tok::Bare(_) | Tok::Quoted(_)) => {
                let scalar = self.scalar(tok);
                if !scalar.quoted && is_value_tag(&scalar.text) {
                    let save = self.pos;
                    let after_tag = self.trivia(false);
                    if self.peek()? == Tok::Open {
                        let Value::Block(block) = self.block(self.pos)? else {
                            unreachable!()
                        };
                        return Ok(Value::Tagged(Box::new(Tagged {
                            tag: scalar.text,
                            after_tag: Some(after_tag),
                            block,
                        })));
                    }
                    self.pos = save;
                }
                Ok(Value::Scalar(scalar))
            }
            Tok::Op(op, _) => self.error(
                at,
                format!("expected a value, found operator '{}'", op.as_str()),
            ),
            Tok::Close => self.error(at, "expected a value, found '}'"),
            Tok::Eof => self.error(at, "expected a value, found end of file"),
        }
    }

    /// Parses `{ ... }`; `self.pos` must be at the `{`.
    fn block(&mut self, open_at: usize) -> Result<Value, ParseError> {
        debug_assert_eq!(self.bytes()[self.pos], b'{');
        if self.depth >= MAX_DEPTH {
            return self.error(
                open_at,
                format!("blocks are nested more than {MAX_DEPTH} levels deep"),
            );
        }
        self.depth += 1;
        self.pos += 1;
        let (entries, close, closed) = self.parse_entries(false)?;
        self.depth -= 1;
        if !closed {
            self.warn(open_at, "'{' is not closed before the end of the file");
        }
        Ok(Value::Block(Block {
            entries,
            close: Some(close),
            closed,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roundtrip(src: &str) -> Parsed {
        let p = parse_str(src).unwrap();
        assert_eq!(crate::writer::write_document(&p.document), src);
        p
    }

    #[test]
    fn simple() {
        let p = roundtrip("a = b\r\nc = { d e }\r\n");
        assert_eq!(p.document.entries.len(), 2);
        assert_eq!(p.document.newline, "\r\n");
    }

    #[test]
    fn operators_and_tags() {
        let p = roundtrip("x={date>1939.1.1 a<=2 b!=c d?=e f==g}\ncolor = rgb { 1 2 3 }\nfoo{bar}");
        let Value::Block(b) = &p.document.entries[0].value else {
            panic!()
        };
        let ops: Vec<_> = b
            .entries
            .iter()
            .map(|e| e.key.as_ref().unwrap().op)
            .collect();
        assert_eq!(
            ops,
            [
                Operator::Gt,
                Operator::Le,
                Operator::Ne,
                Operator::Exists,
                Operator::EqEq
            ]
        );
        assert!(matches!(p.document.entries[1].value, Value::Tagged(_)));
        assert_eq!(
            p.document.entries[2].key.as_ref().unwrap().op,
            Operator::Implicit
        );
    }

    #[test]
    fn comments_and_quotes() {
        let p = roundtrip("# head \"unclosed\n a = \"x # y\" # tail\n\tb = \"esc \\\" q\" #\n");
        let e = &p.document.entries[0];
        assert_eq!(e.after.as_deref(), Some(" # tail"));
        assert_eq!(e.before.as_deref(), Some("# head \"unclosed\n "));
        let Value::Scalar(s) = &p.document.entries[1].value else {
            panic!()
        };
        assert_eq!(s.text, "esc \\\" q");
    }

    #[test]
    fn crlf_trailing_comment_keeps_cr_out() {
        let p = roundtrip("a = b # c\r\nd = e");
        assert_eq!(p.document.entries[0].after.as_deref(), Some(" # c"));
    }

    #[test]
    fn tolerant() {
        let p = roundtrip("a = b }\nc = { d = e");
        assert_eq!(p.warnings.len(), 2);
        roundtrip("");
        roundtrip("\u{feff}a = b");
    }

    #[test]
    fn errors() {
        assert!(parse_str("a = ").is_err());
        assert!(parse_str("= b").is_err());
        assert!(parse_str("a = \"x").is_err());
    }

    #[test]
    fn nesting_limit() {
        let ok = format!("{}{}", "a={".repeat(MAX_DEPTH), "}".repeat(MAX_DEPTH));
        let too_deep = format!("{}{}", "{".repeat(MAX_DEPTH + 1), "}".repeat(MAX_DEPTH + 1));
        let unclosed = "a={".repeat(100_000);
        // Parsing at the limit needs more stack than the default test thread has.
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                assert!(parse_str(&ok).is_ok());
                let e = parse_str(&too_deep).unwrap_err();
                assert_eq!((e.line, e.column), (1, MAX_DEPTH + 1));
                assert!(e.message.contains("nested"), "{e}");
                assert!(parse_str(&unclosed).is_err());
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn entry_lists_have_no_spare_room() {
        let p = roundtrip("a = { b = { c d } }\ne = rgb { 1 2 3 }");
        let top = &p.document.entries;
        assert_eq!((top.len(), top.capacity()), (2, 2));
        let Value::Block(a) = &top[0].value else {
            panic!()
        };
        assert_eq!((a.entries.len(), a.entries.capacity()), (1, 1));
        let Value::Tagged(t) = &top[1].value else {
            panic!()
        };
        assert_eq!((t.block.entries.len(), t.block.entries.capacity()), (3, 3));
    }

    #[test]
    fn rgb_as_plain_value() {
        let p = roundtrip("a = rgb\nb = c");
        assert_eq!(p.document.entries.len(), 2);
    }
}
