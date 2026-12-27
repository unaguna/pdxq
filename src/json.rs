//! Conversion between the CST and JSON.
//!
//! A document becomes
//!
//! ```json
//! { "path": "...", "newline": "\r\n", "indent": "\t", "entries": [ ... ], "end": "..." }
//! ```
//!
//! and every statement becomes an object in an `entries` array, in source
//! order, so duplicated keys and their order survive:
//!
//! ```json
//! { "key": "focus", "op": "=", "value": [ ... ] }
//! { "key": "date", "op": ">", "value": "1939.1.1" }
//! { "value": "GER" }
//! ```
//!
//! `value` is a string for a scalar and an array of entries for a block.
//! Optional fields: `quoted` / `key_quoted` (the scalar was written in
//! quotes), `tag` (`rgb { ... }`), `unclosed` (the block was not closed
//! before the end of the file), `trivia` (layout and comments that differ
//! from the default layout) and `line` (with `--with-location`).

use crate::cst::{Block, Document, Encoding, Entry, Key, Operator, Scalar, Tagged, Text, Value};
use crate::writer::{Ctx, Layout, is_valid_bare, sanitize_quoted};
use serde_json::{Map, Value as Json};

#[derive(Debug, Clone, Default)]
pub struct ToJsonOptions<'a> {
    /// Keep comments and layout (needed for a lossless round trip).
    pub trivia: bool,
    /// Line index of the source text, to add a `line` field to every entry.
    pub lines: Option<&'a crate::cst::LineIndex>,
    /// Path to record in the document.
    pub path: Option<&'a str>,
}

pub fn to_json(doc: &Document, opts: &ToJsonOptions) -> Json {
    let layout = Layout::of(doc);
    let conv = ToJson {
        opts,
        layout: &layout,
    };
    let mut m = Map::new();
    if let Some(p) = opts.path {
        m.insert("path".into(), p.into());
    }
    if doc.bom {
        m.insert("bom".into(), true.into());
    }
    if doc.encoding != Encoding::Utf8 {
        m.insert("encoding".into(), doc.encoding.name().into());
    }
    m.insert("newline".into(), doc.newline.clone().into());
    m.insert("indent".into(), doc.indent.clone().into());
    let entries = doc
        .entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let ctx = Ctx {
                depth: 0,
                first_in_file: i == 0,
                inline: false,
            };
            conv.entry(e, ctx)
        })
        .collect();
    m.insert("entries".into(), Json::Array(entries));
    if opts.trivia
        && let Some(end) = &doc.end
        && *end != layout.end(doc)
    {
        m.insert("end".into(), end.as_str().into());
    }
    Json::Object(m)
}

/// Converts one entry at nesting depth `depth` (0 for top-level entries).
/// Use options without trivia: trivia depends on the surrounding layout.
pub fn entry_to_json(doc: &Document, e: &Entry, depth: usize, opts: &ToJsonOptions) -> Json {
    let layout = Layout::of(doc);
    let conv = ToJson {
        opts,
        layout: &layout,
    };
    conv.entry(
        e,
        Ctx {
            depth,
            first_in_file: false,
            inline: false,
        },
    )
}

struct ToJson<'a> {
    opts: &'a ToJsonOptions<'a>,
    layout: &'a Layout<'a>,
}

impl ToJson<'_> {
    fn entry(&self, e: &Entry, ctx: Ctx) -> Json {
        let mut m = Map::new();
        let mut trivia = Map::new();
        let mut put = |name: &str, actual: &Option<Text>, default: &str| {
            if let Some(a) = actual
                && a != default
            {
                trivia.insert(name.into(), a.as_str().into());
            }
        };
        put("before", &e.before, &self.layout.before(ctx));
        if let Some(k) = &e.key {
            m.insert("key".into(), k.scalar.text.as_str().into());
            m.insert("op".into(), k.op.as_str().into());
            if let Some(v) = &k.version {
                m.insert("version".into(), v.as_str().into());
            }
            put("after_key", &k.after_key, self.layout.after_key());
            put(
                "after_op",
                &k.after_op,
                self.layout.after_op(k.op == Operator::Implicit),
            );
        }
        let depth = ctx.depth + 1;
        let mut unclosed = false;
        match &e.value {
            Value::Scalar(s) => {
                m.insert("value".into(), s.text.as_str().into());
                if s.quoted {
                    m.insert("quoted".into(), true.into());
                }
            }
            Value::Block(b) => {
                m.insert("value".into(), self.block(b, depth));
                put("close", &b.close, &self.layout.close(b, depth));
                unclosed = !b.closed;
            }
            Value::Tagged(t) => {
                let Tagged {
                    tag,
                    after_tag,
                    block,
                } = &**t;
                m.insert("value".into(), self.block(block, depth));
                m.insert("tag".into(), tag.as_str().into());
                put("after_tag", after_tag, self.layout.after_tag());
                put("close", &block.close, &self.layout.close(block, depth));
                unclosed = !block.closed;
            }
        }
        put("after", &e.after, "");
        if e.key.as_ref().is_some_and(|k| k.scalar.quoted) {
            m.insert("key_quoted".into(), true.into());
        }
        if self.opts.trivia {
            if !trivia.is_empty() {
                m.insert("trivia".into(), Json::Object(trivia));
            }
            if unclosed {
                m.insert("unclosed".into(), true.into());
            }
        }
        if let Some(lines) = self.opts.lines {
            m.insert("line".into(), lines.line(e.offset).into());
        }
        Json::Object(m)
    }

    fn block(&self, b: &Block, depth: usize) -> Json {
        let inline = b.is_inline_style();
        Json::Array(
            b.entries
                .iter()
                .map(|e| {
                    self.entry(
                        e,
                        Ctx {
                            depth,
                            first_in_file: false,
                            inline,
                        },
                    )
                })
                .collect(),
        )
    }
}

/// An error in JSON input, with the JSON path where it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FromJsonError {
    pub path: String,
    pub message: String,
}

impl std::fmt::Display for FromJsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.path, self.message)
    }
}

impl std::error::Error for FromJsonError {}

type R<T> = Result<T, FromJsonError>;

fn err<T>(path: &str, message: impl Into<String>) -> R<T> {
    Err(FromJsonError {
        path: path.to_string(),
        message: message.into(),
    })
}

fn check_fields(m: &Map<String, Json>, allowed: &[&str], path: &str) -> R<()> {
    for k in m.keys() {
        if !allowed.contains(&k.as_str()) {
            return err(path, format!("unknown field \"{k}\""));
        }
    }
    Ok(())
}

fn opt_str(m: &Map<String, Json>, name: &str, path: &str) -> R<Option<String>> {
    match m.get(name) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::String(s)) => Ok(Some(s.clone())),
        Some(_) => err(&format!("{path}.{name}"), "expected a string"),
    }
}

fn opt_bool(m: &Map<String, Json>, name: &str, path: &str) -> R<bool> {
    match m.get(name) {
        None | Some(Json::Null) => Ok(false),
        Some(Json::Bool(b)) => Ok(*b),
        Some(_) => err(&format!("{path}.{name}"), "expected true or false"),
    }
}

fn opt_text(m: &Map<String, Json>, name: &str, path: &str) -> R<Option<Text>> {
    Ok(opt_str(m, name, path)?.map(Text::from))
}

/// Scalar text for a JSON string, number or boolean.
fn scalar_text(v: &Json, path: &str) -> R<String> {
    match v {
        Json::String(s) => Ok(s.clone()),
        Json::Number(n) => Ok(n.to_string()),
        Json::Bool(true) => Ok("yes".into()),
        Json::Bool(false) => Ok("no".into()),
        _ => err(path, "expected a string, number or boolean"),
    }
}

/// Returns the first character that makes `s` more than whitespace and comments.
fn invalid_trivia_char(s: &str, allow_close: bool) -> Option<char> {
    let mut in_comment = false;
    for c in s.chars() {
        match c {
            '\n' => in_comment = false,
            _ if in_comment => {}
            '#' => in_comment = true,
            '}' if allow_close => {}
            c if c.is_ascii_whitespace() || c == '\x0b' => {}
            c => return Some(c),
        }
    }
    None
}

/// Builds a scalar, adding quotes when the text cannot be written bare.
fn make_scalar(text: String, quoted: bool) -> Scalar {
    if !quoted && is_valid_bare(&text) {
        Scalar::bare(text)
    } else {
        Scalar::quoted(sanitize_quoted(&text))
    }
}

/// Converts JSON (as produced by [`to_json`], possibly edited) back to a document.
pub fn from_json(v: &Json) -> R<Document> {
    let Json::Object(m) = v else {
        return err("$", "expected a document object with an \"entries\" array");
    };
    check_fields(
        m,
        &[
            "path", "bom", "encoding", "newline", "indent", "entries", "end",
        ],
        "$",
    )?;
    let mut doc = Document::new();
    doc.bom = opt_bool(m, "bom", "$")?;
    doc.encoding = match opt_str(m, "encoding", "$")?.as_deref() {
        None | Some("utf-8" | "utf8") => Encoding::Utf8,
        Some("windows-1252" | "cp1252") => Encoding::Windows1252,
        Some("latin1") => Encoding::Latin1,
        Some(other) => return err("$.encoding", format!("unknown encoding \"{other}\"")),
    };
    if let Some(nl) = opt_str(m, "newline", "$")? {
        doc.newline = nl;
    }
    if let Some(indent) = opt_str(m, "indent", "$")? {
        doc.indent = indent;
    }
    doc.end = opt_text(m, "end", "$")?;
    doc.entries = match m.get("entries") {
        Some(Json::Array(a)) => entries(a, "$.entries", true)?,
        _ => return err("$.entries", "expected an array"),
    };
    Ok(doc)
}

fn entries(a: &[Json], path: &str, top_level: bool) -> R<Vec<Entry>> {
    a.iter()
        .enumerate()
        .map(|(i, e)| entry(e, &format!("{path}[{i}]"), top_level))
        .collect()
}

fn entry(v: &Json, path: &str, top_level: bool) -> R<Entry> {
    let Json::Object(m) = v else {
        return err(path, "expected an entry object");
    };
    check_fields(
        m,
        &[
            "key",
            "op",
            "value",
            "quoted",
            "key_quoted",
            "tag",
            "trivia",
            "unclosed",
            "line",
        ],
        path,
    )?;
    let empty = Map::new();
    let trivia = match m.get("trivia") {
        None | Some(Json::Null) => &empty,
        Some(Json::Object(t)) => t,
        Some(_) => return err(&format!("{path}.trivia"), "expected an object"),
    };
    let tpath = format!("{path}.trivia");
    check_fields(
        trivia,
        &[
            "before",
            "after_key",
            "after_op",
            "after_tag",
            "close",
            "after",
        ],
        &tpath,
    )?;
    for (name, t) in trivia {
        if let Json::String(s) = t {
            // A stray `}` is only harmless before a top-level entry.
            let allow_close = top_level && name == "before";
            if let Some(bad) = invalid_trivia_char(s, allow_close) {
                return err(
                    &format!("{tpath}.{name}"),
                    format!("trivia may only hold whitespace and comments, found '{bad}'"),
                );
            }
        }
    }

    let key = match m.get("key") {
        None | Some(Json::Null) => {
            if m.get("op").is_some_and(|o| !o.is_null()) {
                return err(&format!("{path}.op"), "\"op\" needs a \"key\"");
            }
            None
        }
        Some(k) => {
            let text = scalar_text(k, &format!("{path}.key"))?;
            let op = match opt_str(m, "op", path)? {
                None => Operator::Eq,
                Some(s) => Operator::parse(&s).ok_or_else(|| FromJsonError {
                    path: format!("{path}.op"),
                    message: format!("unknown operator \"{s}\""),
                })?,
            };
            Some(Key {
                scalar: make_scalar(text, opt_bool(m, "key_quoted", path)?),
                after_key: opt_text(trivia, "after_key", &tpath)?,
                op,
                after_op: if op == Operator::Implicit {
                    Some(Text::new())
                } else {
                    opt_text(trivia, "after_op", &tpath)?
                },
                version: None,
            })
        }
    };

    let vpath = format!("{path}.value");
    let tag = opt_str(m, "tag", path)?;
    let value = match m.get("value") {
        Some(Json::Array(a)) => {
            let block = Block {
                entries: entries(a, &vpath, false)?,
                close: opt_text(trivia, "close", &tpath)?,
                closed: !opt_bool(m, "unclosed", path)?,
            };
            match tag {
                Some(tag) => {
                    if !is_valid_bare(&tag) {
                        return err(&format!("{path}.tag"), format!("invalid tag \"{tag}\""));
                    }
                    Value::Tagged(Box::new(Tagged {
                        tag: tag.into(),
                        after_tag: opt_text(trivia, "after_tag", &tpath)?,
                        block,
                    }))
                }
                None => Value::Block(block),
            }
        }
        Some(v) => {
            if tag.is_some() {
                return err(&format!("{path}.tag"), "\"tag\" needs an array value");
            }
            Value::Scalar(make_scalar(
                scalar_text(v, &vpath)?,
                opt_bool(m, "quoted", path)?,
            ))
        }
        None => return err(&vpath, "missing \"value\""),
    };
    if key.as_ref().is_some_and(|k| k.op == Operator::Implicit) && matches!(value, Value::Scalar(_))
    {
        return err(
            &format!("{path}.op"),
            "an empty operator needs a block value",
        );
    }
    Ok(Entry {
        before: opt_text(trivia, "before", &tpath)?,
        key,
        value,
        after: opt_text(trivia, "after", &tpath)?,
        offset: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_str;
    use crate::writer::write_document;

    fn rt(src: &str, trivia: bool) -> String {
        let p = parse_str(src).unwrap();
        let j = to_json(
            &p.document,
            &ToJsonOptions {
                trivia,
                ..Default::default()
            },
        );
        let text = serde_json::to_string(&j).unwrap();
        let back: Json = serde_json::from_str(&text).unwrap();
        write_document(&from_json(&back).unwrap())
    }

    const SAMPLE: &str = "# comment\r\n@c = 1\r\nfocus = {\r\n\tid = GER_x # trailing\r\n\tcost = @c\r\n\tcolor = rgb { 1 2 3 }\r\n\tavailable = { date > 1939.1.1 has_war = \"yes\" }\r\n\tlist = { A B C }\r\n\r\n}\r\nfocus = { id = y }\r\n";

    #[test]
    fn lossless_roundtrip() {
        assert_eq!(rt(SAMPLE, true), SAMPLE);
        assert_eq!(rt("a=b}\r\nc={d", true), "a=b}\r\nc={d");
    }

    #[test]
    fn default_layout_is_omitted() {
        let p = parse_str("a = {\n\tb = c\n\tl = { 1 2 }\n}\n").unwrap();
        let j = to_json(
            &p.document,
            &ToJsonOptions {
                trivia: true,
                ..Default::default()
            },
        );
        assert_eq!(
            serde_json::to_string(&j).unwrap(),
            r#"{"newline":"\n","indent":"\t","entries":[{"key":"a","op":"=","value":[{"key":"b","op":"=","value":"c"},{"key":"l","op":"=","value":[{"value":"1"},{"value":"2"}]}]}]}"#
        );
    }

    #[test]
    fn without_trivia_formats() {
        assert_eq!(
            rt("a={b=c # x\nl={1 2}}", false),
            "a = {\n\tb = c\n\tl = { 1 2 }\n}\n"
        );
    }

    #[test]
    fn edited_json() {
        let j: Json = serde_json::from_str(
            r#"{"entries":[{"key":"a","value":[{"key":"cost","value":1.5},{"key":"x","value":true},{"value":"two words"},{"key":"t","op":"<","value":"say \"hi\""}]}]}"#,
        )
        .unwrap();
        assert_eq!(
            write_document(&from_json(&j).unwrap()),
            "a = {\n\tcost = 1.5\n\tx = yes\n\t\"two words\"\n\tt < \"say \\\"hi\\\"\"\n}\n"
        );
    }

    #[test]
    fn rejects_bad_input() {
        let bad = [
            r#"[]"#,
            r#"{"entries":[{"key":"a"}]}"#,
            r#"{"entries":[{"key":"a","value":"b","vaule":"c"}]}"#,
            r#"{"entries":[{"key":"a","op":"~","value":"b"}]}"#,
            r#"{"entries":[{"op":"=","value":"b"}]}"#,
            r#"{"entries":[{"key":"a","value":"b","tag":"rgb"}]}"#,
            r#"{"entries":[{"key":"a","value":"b","trivia":{"before":"x"}}]}"#,
        ];
        for b in bad {
            let j: Json = serde_json::from_str(b).unwrap();
            assert!(from_json(&j).is_err(), "{b}");
        }
    }
}
