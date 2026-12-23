//! Turns a CST back into text.
//!
//! Trivia that is `Some` is written as is, so a parsed document is
//! reproduced byte for byte.  Trivia that is `None` gets the default layout
//! described by [`Layout`].

use crate::cst::{Block, Document, Encoding, Entry, Format, Value};
use crate::parser::{bare_len, is_delim};

/// Where an entry sits, which decides its default layout.
#[derive(Debug, Clone, Copy)]
pub struct Ctx {
    /// Nesting depth of the entry: 0 for top-level entries.
    pub depth: usize,
    /// Whether the entry is the first one of the file.
    pub first_in_file: bool,
    /// Whether the enclosing block is laid out on one line.
    pub inline: bool,
}

/// Default layout for trivia that is `None`.
pub struct Layout<'a> {
    pub newline: &'a str,
    pub indent: &'a str,
}

impl Layout<'_> {
    pub fn of(doc: &Document) -> Layout<'_> {
        Layout {
            newline: &doc.newline,
            indent: &doc.indent,
        }
    }

    pub fn before(&self, ctx: Ctx) -> String {
        if ctx.first_in_file {
            String::new()
        } else if ctx.inline {
            " ".into()
        } else {
            format!("{}{}", self.newline, self.indent.repeat(ctx.depth))
        }
    }

    pub fn after_key(&self) -> &'static str {
        " "
    }

    pub fn after_op(&self, implicit: bool) -> &'static str {
        if implicit { "" } else { " " }
    }

    pub fn after_tag(&self) -> &'static str {
        " "
    }

    /// Trivia before the `}` of `block`, whose entries are at `depth`.
    pub fn close(&self, block: &Block, depth: usize) -> String {
        if block.is_inline_style() {
            " ".into()
        } else {
            format!("{}{}", self.newline, self.indent.repeat(depth - 1))
        }
    }

    pub fn end(&self, doc: &Document) -> String {
        if doc.entries.is_empty() {
            String::new()
        } else {
            self.newline.to_string()
        }
    }
}

/// Writes a document to text (without encoding it to bytes).
pub fn write_document(doc: &Document) -> String {
    if doc.format == Format::Localisation {
        return crate::loc::write_document(doc);
    }
    let mut w = Writer {
        out: String::new(),
        layout: Layout::of(doc),
        open_comment: false,
    };
    if doc.bom {
        // Written as the character so that `write_document` returns valid text;
        // `write_bytes` handles the encoding.
        w.out.push('\u{feff}');
    }
    for (i, e) in doc.entries.iter().enumerate() {
        let ctx = Ctx {
            depth: 0,
            first_in_file: i == 0,
            inline: false,
        };
        w.entry(e, ctx);
    }
    let end = doc.end.clone().unwrap_or_else(|| w.layout.end(doc));
    w.trivia(&end);
    w.out
}

/// A character that the document's encoding cannot represent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodeError {
    pub ch: char,
    pub encoding: Encoding,
    /// 1-based position of the character in the written text.
    pub line: usize,
    pub column: usize,
}

impl std::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}: {:?} (U+{:04X}) cannot be written in {}; \
             set \"encoding\" to \"utf-8\" to write the file as UTF-8",
            self.line,
            self.column,
            self.ch,
            self.ch as u32,
            self.encoding.name()
        )
    }
}

impl std::error::Error for EncodeError {}

/// Writes a document to bytes, restoring the original encoding.
///
/// Fails if the document contains a character that its encoding cannot
/// represent, such as `中` in a Windows-1252 file.
pub fn write_bytes(doc: &Document) -> Result<Vec<u8>, EncodeError> {
    let text = write_document(doc);
    if doc.encoding == Encoding::Utf8 {
        return Ok(text.into_bytes());
    }
    let mut out = Vec::with_capacity(text.len());
    let body = match text.strip_prefix('\u{feff}') {
        Some(rest) if doc.bom => {
            out.extend_from_slice(b"\xEF\xBB\xBF");
            rest
        }
        _ => &text,
    };
    for (i, c) in body.char_indices() {
        let byte = match doc.encoding {
            Encoding::Utf8 => unreachable!(),
            Encoding::Latin1 => u8::try_from(c as u32).ok(),
            Encoding::Windows1252 => {
                let mut buf = [0; 4];
                let (bytes, _, unmappable) =
                    encoding_rs::WINDOWS_1252.encode(c.encode_utf8(&mut buf));
                (!unmappable).then(|| bytes[0])
            }
        };
        match byte {
            Some(b) => out.push(b),
            None => {
                let before = &body[..i];
                let line_start = before.rfind('\n').map_or(0, |p| p + 1);
                return Err(EncodeError {
                    ch: c,
                    encoding: doc.encoding,
                    line: before.matches('\n').count() + 1,
                    column: before[line_start..].chars().count() + 1,
                });
            }
        }
    }
    Ok(out)
}

struct Writer<'a> {
    out: String,
    layout: Layout<'a>,
    /// The output ends inside a comment, so a newline is needed before the
    /// next token.
    open_comment: bool,
}

impl Writer<'_> {
    fn trivia(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        if self.open_comment && !s.starts_with(['\r', '\n']) {
            // `s` would be swallowed by the comment.
            self.out.push_str(self.layout.newline);
            self.open_comment = false;
        }
        self.out.push_str(s);
        match s.rsplit_once('\n') {
            Some((_, last_line)) => self.open_comment = last_line.contains('#'),
            None => self.open_comment |= s.contains('#'),
        }
    }

    fn token(&mut self, s: &str) {
        if self.open_comment {
            self.out.push_str(self.layout.newline);
            self.open_comment = false;
        }
        if let (Some(prev), Some(next)) = (self.out.chars().last(), s.bytes().next()) {
            let prev_bare =
                prev.is_ascii() && !is_delim(prev as u8) || !prev.is_ascii() && prev != '\u{feff}';
            let next_bare = bare_len(s.as_bytes()) > 0;
            let joins_op = (prev == '!' || prev == '?') && next == b'=';
            let splits_op = matches!(prev, '<' | '>' | '=') && next == b'=';
            if (prev_bare && next_bare) || joins_op || splits_op {
                self.out.push(' ');
            }
        }
        self.out.push_str(s);
    }

    fn scalar(&mut self, s: &crate::cst::Scalar) {
        if s.quoted {
            self.token(&format!("\"{}\"", s.text));
        } else {
            self.token(&s.text);
        }
    }

    fn entry(&mut self, e: &Entry, ctx: Ctx) {
        let before = e.before.clone().unwrap_or_else(|| self.layout.before(ctx));
        self.trivia(&before);
        if let Some(k) = &e.key {
            self.scalar(&k.scalar);
            let implicit = k.op == crate::cst::Operator::Implicit;
            self.trivia(k.after_key.as_deref().unwrap_or(self.layout.after_key()));
            if !implicit {
                self.token(k.op.as_str());
                self.trivia(k.after_op.as_deref().unwrap_or(self.layout.after_op(false)));
            }
        }
        match &e.value {
            Value::Scalar(s) => self.scalar(s),
            Value::Block(b) => self.block(b, ctx.depth + 1),
            Value::Tagged {
                tag,
                after_tag,
                block,
            } => {
                self.token(tag);
                self.trivia(after_tag.as_deref().unwrap_or(self.layout.after_tag()));
                self.block(block, ctx.depth + 1);
            }
        }
        if let Some(after) = &e.after {
            self.trivia(after);
        }
    }

    fn block(&mut self, b: &Block, depth: usize) {
        self.token("{");
        let inline = b.is_inline_style();
        for e in &b.entries {
            let ctx = Ctx {
                depth,
                first_in_file: false,
                inline,
            };
            self.entry(e, ctx);
        }
        let close = b
            .close
            .clone()
            .unwrap_or_else(|| self.layout.close(b, depth));
        self.trivia(&close);
        if b.closed {
            self.token("}");
        }
    }
}

/// Whether `s` can be written without quotes and read back as the same scalar.
pub fn is_valid_bare(s: &str) -> bool {
    !s.is_empty() && bare_len(s.as_bytes()) == s.len() && crate::cst::Operator::parse(s).is_none()
}

/// Makes `s` safe to put between quotes: escapes `"` that would end the
/// string and a final lone `\` that would escape the closing quote.  Text
/// that is already safe is returned unchanged.
pub fn sanitize_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(n) => {
                    out.push('\\');
                    out.push(n);
                }
                None => out.push_str("\\\\"),
            },
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cst::*;

    fn kv(k: &str, v: Value) -> Entry {
        Entry {
            before: None,
            key: Some(Key {
                scalar: Scalar::bare(k),
                after_key: None,
                op: Operator::Eq,
                after_op: None,
                version: None,
            }),
            value: v,
            after: None,
            offset: 0,
        }
    }

    fn bare(v: &str) -> Entry {
        Entry {
            before: None,
            key: None,
            value: Value::Scalar(Scalar::bare(v)),
            after: None,
            offset: 0,
        }
    }

    fn block(entries: Vec<Entry>) -> Value {
        Value::Block(Block {
            entries,
            close: None,
            closed: true,
        })
    }

    #[test]
    fn default_layout() {
        let mut doc = Document::new();
        doc.entries.push(kv(
            "a",
            block(vec![
                kv("b", Value::Scalar(Scalar::bare("c"))),
                kv("color", block(vec![bare("1"), bare("2")])),
                kv("empty", block(vec![])),
            ]),
        ));
        doc.entries
            .push(kv("d", Value::Scalar(Scalar::quoted("e f"))));
        assert_eq!(
            write_document(&doc),
            "a = {\n\tb = c\n\tcolor = { 1 2 }\n\tempty = { }\n}\nd = \"e f\"\n"
        );
    }

    #[test]
    fn separators_are_inserted() {
        let mut doc = Document::new();
        let mut a = bare("a");
        a.before = Some(String::new());
        let mut b = bare("b");
        b.before = Some(String::new());
        b.after = Some(" # c".into());
        let mut d = kv("x!", Value::Scalar(Scalar::bare("y")));
        d.before = Some(String::new());
        d.key.as_mut().unwrap().after_key = Some(String::new());
        doc.entries = vec![a, b, d];
        doc.end = Some(String::new());
        let text = write_document(&doc);
        assert_eq!(text, "a b # c\nx! = y");
    }

    #[test]
    fn quoting_helpers() {
        assert!(is_valid_bare("GER"));
        assert!(is_valid_bare("var:5.owner^num"));
        assert!(!is_valid_bare(""));
        assert!(!is_valid_bare("a b"));
        assert!(!is_valid_bare("a!=b"));
        assert_eq!(sanitize_quoted(r#"a "b" \n \"#), r#"a \"b\" \n \\"#);
        assert_eq!(sanitize_quoted(r#"ok \" fine"#), r#"ok \" fine"#);
    }
}
