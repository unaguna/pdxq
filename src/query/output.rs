//! Printing query results as PDX script, raw text or JSON.

use super::value::{Atom, Node, Val, fmt_num, is_plain_number, parse_int, parse_num};
use crate::cst::{Block, Document, Entry, Format, Key, Operator, Scalar, Text, Value};
use crate::json::{ToJsonOptions, entry_to_json, to_json};
use crate::loc;
use crate::writer::{is_valid_bare, sanitize_quoted, write_document};
use serde_json::Value as Json;

const INDENT: &str = "\t";

/// A result written as PDX script: entries as `key = value`, other values as
/// bare or quoted scalars, arrays and objects as `{ ... }`.  Comments inside blocks are
/// kept; the text is re-indented to start at column 0.
pub fn to_pdx(v: &Val) -> String {
    if let Val::Node(n) = v
        && n.doc.document.format == Format::Localisation
    {
        return loc_text(n);
    }
    if let Val::Node(n) = v
        && n.is_root()
    {
        let mut doc = n.doc.document.clone();
        doc.bom = false;
        return write_document(&doc).replace("\r\n", "\n");
    }
    let mut doc = Document::new();
    doc.entries.push(val_entry(v, 0));
    doc.end = Some(Text::new());
    write_document(&doc)
}

/// A node of a localisation file, written in the localisation syntax with
/// `"` escaped as `\"`.
fn loc_text(n: &Node) -> String {
    let doc = &n.doc.document;
    let escaped = |e: &Entry| {
        let mut d = Document {
            entries: vec![e.clone()],
            ..Document::new()
        };
        loc::escape_document(&mut d);
        d.entries.pop().unwrap()
    };
    let text = match n.entry() {
        None => {
            let mut d = doc.clone();
            d.bom = false;
            loc::escape_document(&mut d);
            loc::write_document(&d)
        }
        Some(e) if n.as_value => loc::block_to_string(doc, &escaped(e)),
        Some(e) => loc::entry_to_string(doc, &escaped(e)),
    };
    text.replace("\r\n", "\n")
}

/// Like [`to_pdx`], but strings and scalar entries are written as their bare
/// text, without the key and without quotes.
pub fn to_raw(v: &Val) -> String {
    match v.atom() {
        Atom::Str(s) => s.to_string(),
        Atom::Num(n) => fmt_num(n),
        Atom::Int(i) => i.to_string(),
        _ => to_pdx(v),
    }
}

/// `file:line: ` for results that come from a file.
pub fn location(v: &Val) -> Option<String> {
    let Val::Node(n) = v else { return None };
    let file = n.doc.path.as_deref().unwrap_or("<stdin>");
    Some(match n.line() {
        Some(l) => format!("{file}:{l}: "),
        None => format!("{file}: "),
    })
}

pub fn to_json_value(v: &Val, with_location: bool) -> Json {
    match v {
        Val::Null => Json::Null,
        Val::Bool(b) => Json::Bool(*b),
        Val::Num(n) => num_json(*n),
        Val::Int(i) => int_json(*i),
        Val::Str(s) => Json::String(s.to_string()),
        Val::Arr(a) => Json::Array(a.iter().map(|x| to_json_value(x, with_location)).collect()),
        Val::Obj(o) => Json::Object(
            o.iter()
                .map(|(k, x)| (k.to_string(), field_json(x, with_location)))
                .collect(),
        ),
        Val::Node(n) => node_json(n, with_location),
    }
}

/// A value inside an object.  The object gives it a name, so an entry is
/// written as its value only, and as a number if it is one: `{id: .id}` is
/// for other tools, not for `--from-json`.
fn field_json(v: &Val, with_location: bool) -> Json {
    match v {
        Val::Arr(a) => Json::Array(a.iter().map(|x| field_json(x, with_location)).collect()),
        Val::Node(n) => match n.scalar() {
            Some(s) => scalar_json(s),
            None => node_json(
                &Node {
                    as_value: true,
                    ..n.clone()
                },
                with_location,
            ),
        },
        _ => to_json_value(v, with_location),
    }
}

fn scalar_json(s: &Scalar) -> Json {
    let number = if !is_plain_number(s) {
        None
    } else if let Some(i) = parse_int(&s.text) {
        // Beyond 64 bits the digits are kept as a string.
        (i64::try_from(i).is_ok() || u64::try_from(i).is_ok()).then(|| int_json(i))
    } else {
        parse_num(&s.text).filter(|n| n.abs() < 1e15).map(num_json)
    };
    number.unwrap_or_else(|| Json::String(s.text.to_string()))
}

fn num_json(n: f64) -> Json {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        Json::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map_or(Json::Null, Json::Number)
    }
}

/// Integers beyond 64 bits are rounded: `serde_json` cannot hold them.
fn int_json(i: i128) -> Json {
    if let Ok(i) = i64::try_from(i) {
        Json::from(i)
    } else if let Ok(u) = u64::try_from(i) {
        Json::from(u)
    } else {
        num_json(i as f64)
    }
}

fn node_json(n: &Node, with_location: bool) -> Json {
    let path = n.doc.path.as_deref();
    let opts = ToJsonOptions {
        trivia: false,
        lines: with_location.then(|| n.doc.lines()),
        path,
    };
    let Some(e) = n.entry() else {
        return to_json(&n.doc.document, &opts);
    };
    let mut j = entry_to_json(&n.doc.document, e, n.depth(), &opts);
    if n.as_value {
        return j.get("value").cloned().unwrap_or(Json::Null);
    }
    if with_location && let (Json::Object(m), Some(p)) = (&mut j, path) {
        m.insert("path".into(), p.into());
    }
    j
}

fn scalar(text: &str) -> Scalar {
    if is_valid_bare(text) {
        Scalar::bare(text)
    } else {
        Scalar::quoted(sanitize_quoted(text))
    }
}

fn scalar_entry(text: &str) -> Entry {
    keyless(Value::Scalar(scalar(text)))
}

fn keyless(value: Value) -> Entry {
    Entry {
        before: None,
        key: None,
        value,
        after: None,
        offset: 0,
    }
}

/// The entry that represents `v` when written at nesting depth `depth`.
fn val_entry(v: &Val, depth: usize) -> Entry {
    match v {
        Val::Null => scalar_entry("null"),
        Val::Bool(b) => scalar_entry(if *b { "true" } else { "false" }),
        Val::Num(n) => scalar_entry(&fmt_num(*n)),
        Val::Int(i) => scalar_entry(&i.to_string()),
        Val::Str(s) => scalar_entry(s),
        Val::Arr(items) => keyless(Value::Block(Block {
            entries: items.iter().map(|x| val_entry(x, depth + 1)).collect(),
            close: None,
            closed: true,
        })),
        Val::Obj(fields) => keyless(Value::Block(Block {
            entries: fields
                .iter()
                .map(|(k, x)| Entry {
                    key: Some(Key {
                        scalar: scalar(k),
                        after_key: None,
                        op: Operator::Eq,
                        after_op: None,
                        version: None,
                    }),
                    ..val_entry(x, depth + 1)
                })
                .collect(),
            close: None,
            closed: true,
        })),
        Val::Node(n) => match n.entry() {
            None => keyless(Value::Block(Block {
                entries: n
                    .doc
                    .document
                    .entries
                    .iter()
                    .map(|e| {
                        let mut e = e.clone();
                        e.before = None;
                        reindent_entry(&mut e, &n.doc.document.indent, 0, depth + 1);
                        e
                    })
                    .collect(),
                close: None,
                closed: true,
            })),
            Some(e) => {
                let mut e = e.clone();
                e.before = None;
                e.after = None;
                if n.as_value {
                    e.key = None;
                }
                reindent_entry(&mut e, &n.doc.document.indent, n.depth(), depth);
                e
            }
        },
    }
}

/// Moves the layout of `e` from depth `from` to depth `to`: after each line
/// break, `from` indentation units are replaced by `to` tabs.
fn reindent_entry(e: &mut Entry, unit: &str, from: usize, to: usize) {
    let fix = |t: &mut Option<Text>| {
        // Only line breaks are affected.
        if let Some(s) = t
            && s.contains('\n')
        {
            *s = reindent(s, unit, from, to).into();
        }
    };
    fix(&mut e.before);
    fix(&mut e.after);
    if let Some(k) = &mut e.key {
        fix(&mut k.after_key);
        fix(&mut k.after_op);
    }
    let block = match &mut e.value {
        Value::Scalar(_) => return,
        Value::Block(b) => b,
        Value::Tagged(t) => {
            fix(&mut t.after_tag);
            &mut t.block
        }
    };
    fix(&mut block.close);
    for c in &mut block.entries {
        reindent_entry(c, unit, from, to);
    }
}

fn reindent(s: &str, unit: &str, from: usize, to: usize) -> String {
    let s = s.replace("\r\n", "\n");
    if !s.contains('\n') || unit.is_empty() {
        return s;
    }
    let mut out = String::with_capacity(s.len());
    for (i, line) in s.split('\n').enumerate() {
        if i == 0 {
            out.push_str(line);
            continue;
        }
        out.push('\n');
        let mut rest = line;
        let mut n = 0;
        while n < from
            && let Some(r) = rest.strip_prefix(unit)
        {
            rest = r;
            n += 1;
        }
        if n == from {
            out.push_str(&INDENT.repeat(to));
        } else {
            // Indented less than expected (e.g. a comment at column 0): keep it.
            out.push_str(&INDENT.repeat(n.min(to)));
        }
        out.push_str(rest);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reindent_lines() {
        assert_eq!(reindent("\n\t\t\tx", "\t", 2, 0), "\n\tx");
        assert_eq!(reindent("\r\n    a", "    ", 1, 2), "\n\t\ta");
        assert_eq!(reindent("\n# c\n\t\ty", "\t", 2, 1), "\n# c\n\ty");
    }
}
