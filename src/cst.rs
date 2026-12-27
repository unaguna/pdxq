//! Concrete syntax tree (CST) for Clausewitz / PDX script files.
//!
//! The tree keeps everything that is needed to reproduce the source text
//! byte for byte: whitespace, comments, line endings, quoting, operators,
//! and the order of (possibly duplicated) keys.
//!
//! "Trivia" (whitespace, comments and stray tokens that the parser chose to
//! tolerate) is stored as raw text in `Option<Text>` fields.  `Some` means
//! "write exactly this"; `None` means "use the default layout", which is what
//! entries created by hand (or from JSON without layout information) get.

pub use crate::text::Text;

/// A parsed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// Whether the file started with a UTF-8 byte order mark.
    pub bom: bool,
    /// How the file was decoded.
    pub encoding: Encoding,
    /// Which syntax the file is written in.
    pub format: Format,
    /// Line ending used for newly laid out text.
    pub newline: String,
    /// Indentation unit used for newly laid out text.
    pub indent: String,
    /// Top-level statements.
    pub entries: Vec<Entry>,
    /// Trivia after the last entry, up to the end of the file.
    pub end: Option<Text>,
}

/// The syntax of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    /// Clausewitz / PDX script (`key = value`).
    #[default]
    Script,
    /// A localisation file (`l_english:` followed by ` KEY:0 "text"`).
    ///
    /// Each language header is a top-level entry whose block holds the
    /// texts.  Keys use [`Operator::Eq`], the number after `:` is in
    /// [`Key::version`], and the whitespace between the `:` (or the number)
    /// and the text is in [`Key::after_op`].
    Localisation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    /// Not valid UTF-8: decoded as Windows-1252 (as the WHATWG Encoding
    /// Standard defines it, so the five bytes that Windows-1252 leaves
    /// undefined map to the C1 control of the same value).  Every byte has a
    /// character, so the bytes can be restored exactly.
    Windows1252,
    /// Each character is the byte of the same value.  Only read from JSON
    /// made by older versions (`"encoding": "latin1"`); files are decoded as
    /// [`Encoding::Windows1252`].
    Latin1,
}

impl Encoding {
    /// The name used in the `encoding` field of the JSON form.
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "utf-8",
            Encoding::Windows1252 => "windows-1252",
            Encoding::Latin1 => "latin1",
        }
    }
}

/// One statement: `key op value`, or a bare `value` inside an array-like block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Trivia before the entry.
    pub before: Option<Text>,
    pub key: Option<Key>,
    pub value: Value,
    /// Trivia after the value on the same line, only used for a trailing
    /// comment (`a = b # comment`).  The newline itself is not included.
    pub after: Option<Text>,
    /// Byte offset of the start of the entry in the source (0 when built by hand).
    pub offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    pub scalar: Scalar,
    /// Trivia between the key and the operator (or the `{` when the operator
    /// is implicit).
    pub after_key: Option<Text>,
    pub op: Operator,
    /// Trivia between the operator and the value.  Always empty when the
    /// operator is implicit.
    pub after_op: Option<Text>,
    /// Localisation files only: the number after the `:` (`KEY:0 "text"`).
    pub version: Option<Text>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operator {
    /// `foo { ... }` without `=`.
    Implicit,
    Eq,
    Lt,
    Gt,
    Le,
    Ge,
    Ne,
    EqEq,
    /// `?=`
    Exists,
}

impl Operator {
    pub fn as_str(self) -> &'static str {
        match self {
            Operator::Implicit => "",
            Operator::Eq => "=",
            Operator::Lt => "<",
            Operator::Gt => ">",
            Operator::Le => "<=",
            Operator::Ge => ">=",
            Operator::Ne => "!=",
            Operator::EqEq => "==",
            Operator::Exists => "?=",
        }
    }

    pub fn parse(s: &str) -> Option<Operator> {
        Some(match s {
            "" => Operator::Implicit,
            "=" => Operator::Eq,
            "<" => Operator::Lt,
            ">" => Operator::Gt,
            "<=" => Operator::Le,
            ">=" => Operator::Ge,
            "!=" => Operator::Ne,
            "==" => Operator::EqEq,
            "?=" => Operator::Exists,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Scalar(Scalar),
    Block(Block),
    /// `rgb { 1 2 3 }`, `hsv { ... }` and similar.
    /// Boxed because it is rare, and would make every entry larger.
    Tagged(Box<Tagged>),
}

/// A block with a tag before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tagged {
    pub tag: Text,
    /// Trivia between the tag and the `{`.
    pub after_tag: Option<Text>,
    pub block: Block,
}

/// A scalar token.  The text is kept exactly as written; for quoted scalars
/// it is the raw text between the quotes, with escape sequences untouched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scalar {
    pub text: Text,
    pub quoted: bool,
}

impl Scalar {
    pub fn bare(text: impl Into<Text>) -> Self {
        Scalar {
            text: text.into(),
            quoted: false,
        }
    }

    pub fn quoted(text: impl Into<Text>) -> Self {
        Scalar {
            text: text.into(),
            quoted: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Block {
    pub entries: Vec<Entry>,
    /// Trivia before the closing `}` (or before the end of the file when the
    /// block is not closed).
    pub close: Option<Text>,
    /// `false` when the file ended before the closing `}`.
    pub closed: bool,
}

impl Block {
    /// A block is laid out on one line by default when it holds only bare
    /// scalars, like `color = { 1 2 3 }` or `countries = { GER ITA }`.
    pub fn is_inline_style(&self) -> bool {
        self.entries
            .iter()
            .all(|e| e.key.is_none() && matches!(e.value, Value::Scalar(_)))
    }
}

/// Tags that turn the block that follows them into a tagged value.
pub const VALUE_TAGS: &[&str] = &["rgb", "hsv", "hsv360", "hex", "LIST"];

pub fn is_value_tag(s: &str) -> bool {
    VALUE_TAGS.iter().any(|t| t.eq_ignore_ascii_case(s))
}

impl Document {
    pub fn new() -> Self {
        Document {
            bom: false,
            encoding: Encoding::Utf8,
            format: Format::Script,
            newline: "\n".to_string(),
            indent: "\t".to_string(),
            entries: Vec::new(),
            end: None,
        }
    }
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

/// The start offsets of all lines of a text, to find the line of a byte
/// offset in `O(log n)`.  Build it once per file instead of calling
/// [`line_col`] for every entry, which scans the text from the start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineIndex {
    /// Byte offset of the start of each line; the first is always 0.
    starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(src: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(
            src.bytes()
                .enumerate()
                .filter(|&(_, b)| b == b'\n')
                .map(|(i, _)| i + 1),
        );
        LineIndex { starts }
    }

    /// The 1-based line that contains the byte at `offset`.
    pub fn line(&self, offset: usize) -> usize {
        self.starts.partition_point(|&s| s <= offset)
    }
}

/// Converts a byte offset into a 1-based (line, column) pair.  The column
/// counts characters.
pub fn line_col(src: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(src.len());
    let before = &src[..offset];
    let line = before.matches('\n').count() + 1;
    let col = match before.rfind('\n') {
        Some(i) => before[i + 1..].chars().count() + 1,
        None => before.chars().count() + 1,
    };
    (line, col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_index_matches_line_col() {
        for src in [
            "",
            "a",
            "a\nb",
            "a\r\nb\n\nc\n",
            "\n\n",
            "é = ü\nx = { y }\n",
        ] {
            let idx = LineIndex::new(src);
            let offsets = (0..=src.len() + 2).filter(|&o| o > src.len() || src.is_char_boundary(o));
            for off in offsets {
                assert_eq!(idx.line(off), line_col(src, off).0, "{src:?} at {off}");
            }
        }
    }
}
