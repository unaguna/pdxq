//! Values that flow through a query.

use crate::cst::{Block, Document, Entry, LineIndex, Text, Value};
use std::cell::OnceCell;
use std::cmp::Ordering;
use std::rc::Rc;

/// A parsed input file.
#[derive(Debug)]
pub struct Doc {
    pub document: Document,
    /// Decoded source text, for line numbers.
    pub source: Text,
    /// File name (`None` for stdin).
    pub path: Option<String>,
    /// Built from `source` the first time a line number is needed.
    pub lines: OnceCell<LineIndex>,
}

impl Doc {
    pub fn lines(&self) -> &LineIndex {
        self.lines.get_or_init(|| LineIndex::new(&self.source))
    }
}

/// A reference to the whole file (empty path) or to one entry in it.
#[derive(Debug, Clone)]
pub struct Node {
    pub doc: Rc<Doc>,
    /// Indexes of the entries from the top level down to this one.
    pub path: Rc<[usize]>,
    /// Produced by `value`: the node stands for the entry's value, so it is
    /// printed without its key.
    pub as_value: bool,
}

impl Node {
    pub fn root(doc: Rc<Doc>) -> Node {
        Node {
            doc,
            path: Rc::from(Vec::new()),
            as_value: false,
        }
    }

    pub fn entry(&self) -> Option<&Entry> {
        let (last, parents) = self.path.split_last()?;
        let mut entries = &self.doc.document.entries;
        for &i in parents {
            entries = &block_of(&entries[i].value)?.entries;
        }
        entries.get(*last)
    }

    /// The entries of the block this node stands for (the file's top level
    /// for the root).  `None` for a scalar entry.
    pub fn children(&self) -> Option<&[Entry]> {
        match self.entry() {
            None => Some(&self.doc.document.entries),
            Some(e) => block_of(&e.value).map(|b| b.entries.as_slice()),
        }
    }

    pub fn child(&self, i: usize) -> Node {
        let mut path = self.path.to_vec();
        path.push(i);
        Node {
            doc: self.doc.clone(),
            path: Rc::from(path),
            as_value: false,
        }
    }

    pub fn parent(&self) -> Option<Node> {
        let (_, parents) = self.path.split_last()?;
        Some(Node {
            doc: self.doc.clone(),
            path: Rc::from(parents),
            as_value: false,
        })
    }

    pub fn is_root(&self) -> bool {
        self.path.is_empty()
    }

    /// Nesting depth of the entry (0 for top-level entries).
    pub fn depth(&self) -> usize {
        self.path.len().saturating_sub(1)
    }

    pub fn line(&self) -> Option<usize> {
        let e = self.entry()?;
        Some(self.doc.lines().line(e.offset))
    }

    /// The text of a scalar entry.
    pub fn scalar(&self) -> Option<&crate::cst::Scalar> {
        match &self.entry()?.value {
            Value::Scalar(s) => Some(s),
            _ => None,
        }
    }
}

pub fn block_of(v: &Value) -> Option<&Block> {
    match v {
        Value::Scalar(_) => None,
        Value::Block(b) => Some(b),
        Value::Tagged(t) => Some(&t.block),
    }
}

#[derive(Debug, Clone)]
pub enum Val {
    Null,
    Bool(bool),
    Num(f64),
    /// An integer that `f64` cannot hold exactly; made by [`Val::int`].
    Int(i128),
    Str(Rc<str>),
    Arr(Rc<Vec<Val>>),
    /// Made by `{ ... }`: unique keys, in the order they were added.
    Obj(Rc<Vec<(Rc<str>, Val)>>),
    Node(Node),
}

/// A value with entries resolved to what they hold: what comparisons and
/// arithmetic work on.
pub enum Atom<'a> {
    Null,
    Bool(bool),
    Num(f64),
    Int(i128),
    Str(&'a str),
    Arr(&'a [Val]),
    Obj(&'a [(Rc<str>, Val)]),
    Block(&'a Node),
}

impl Val {
    pub fn str(s: impl Into<Rc<str>>) -> Val {
        Val::Str(s.into())
    }

    /// An integer: `Num` where that is exact, `Int` otherwise.
    pub fn int(i: i128) -> Val {
        if i.unsigned_abs() < MAX_SAFE {
            Val::Num(i as f64)
        } else {
            Val::Int(i)
        }
    }

    /// An object.  When a key is repeated, the last value wins.
    pub fn obj(pairs: impl IntoIterator<Item = (Rc<str>, Val)>) -> Val {
        let mut out: Vec<(Rc<str>, Val)> = Vec::new();
        for (k, v) in pairs {
            match out.iter_mut().find(|(have, _)| *have == k) {
                Some(slot) => slot.1 = v,
                None => out.push((k, v)),
            }
        }
        Val::Obj(Rc::new(out))
    }

    pub fn atom(&self) -> Atom<'_> {
        match self {
            Val::Null => Atom::Null,
            Val::Bool(b) => Atom::Bool(*b),
            Val::Num(n) => Atom::Num(*n),
            Val::Int(i) => Atom::Int(*i),
            Val::Str(s) => Atom::Str(s),
            Val::Arr(a) => Atom::Arr(a),
            Val::Obj(o) => Atom::Obj(o),
            Val::Node(n) => match n.scalar() {
                Some(s) => Atom::Str(&s.text),
                None => Atom::Block(n),
            },
        }
    }

    pub fn truthy(&self) -> bool {
        !matches!(self, Val::Null | Val::Bool(false))
    }

    pub fn type_name(&self) -> &'static str {
        match self.atom() {
            Atom::Null => "null",
            Atom::Bool(_) => "boolean",
            Atom::Num(_) | Atom::Int(_) => "number",
            Atom::Str(_) => "string",
            Atom::Arr(_) => "array",
            Atom::Obj(_) => "object",
            Atom::Block(_) => "block",
        }
    }

    /// The number this value stands for: a number, or a string that is
    /// written as a number (`10`, `-.15`, `1.000`).  Large integers are
    /// rounded; see [`Val::as_int`].
    pub fn as_num(&self) -> Option<f64> {
        match self.atom() {
            Atom::Num(n) => Some(n),
            Atom::Int(i) => Some(i as f64),
            Atom::Str(s) => parse_num(s),
            _ => None,
        }
    }
}

/// Integers below this (2^53) are exact in `f64`.
const MAX_SAFE: u128 = 1 << 53;

/// A number for comparisons, which must not round large integers.
enum Number {
    Int(i128),
    Float(f64),
}

impl Val {
    /// The integer this value stands for, if its exact value is known.
    pub fn as_int(&self) -> Option<i128> {
        match self.atom() {
            Atom::Int(i) => Some(i),
            Atom::Num(n) => (n.fract() == 0.0 && n.abs() < MAX_SAFE as f64).then_some(n as i128),
            Atom::Str(s) => parse_int(s),
            _ => None,
        }
    }

    fn number(&self) -> Option<Number> {
        match self.as_int() {
            Some(i) => Some(Number::Int(i)),
            None => self.as_num().map(Number::Float),
        }
    }
}

/// Compares by exact value, so that the order stays transitive when integers
/// and floats are mixed.
fn compare_numbers(a: &Number, b: &Number) -> Option<Ordering> {
    match (a, b) {
        (Number::Int(x), Number::Int(y)) => Some(x.cmp(y)),
        (Number::Float(x), Number::Float(y)) => x.partial_cmp(y),
        (Number::Int(x), Number::Float(y)) => compare_int_float(*x, *y),
        (Number::Float(x), Number::Int(y)) => compare_int_float(*y, *x).map(Ordering::reverse),
    }
}

fn compare_int_float(i: i128, f: f64) -> Option<Ordering> {
    const LIMIT: f64 = (1u128 << 127) as f64;
    if f.is_nan() {
        None
    } else if f >= LIMIT {
        Some(Ordering::Less)
    } else if f < -LIMIT {
        Some(Ordering::Greater)
    } else {
        let whole = f.trunc();
        Some(i.cmp(&(whole as i128)).then(whole.total_cmp(&f)))
    }
}

/// An integer such as `10` or `-3.000`.  `None` for other numbers, and for
/// integers beyond `i128`.
pub fn parse_int(s: &str) -> Option<i128> {
    let (int, frac) = s.split_once('.').unwrap_or((s, ""));
    if !frac.bytes().all(|c| c == b'0') {
        return None;
    }
    int.parse().ok()
}

pub fn parse_num(s: &str) -> Option<f64> {
    let body = s.strip_prefix(['-', '+']).unwrap_or(s);
    let (int, frac) = body.split_once('.').unwrap_or((body, ""));
    let digits = |t: &str| t.bytes().all(|c| c.is_ascii_digit());
    if (int.is_empty() && frac.is_empty()) || !digits(int) || !digits(frac) {
        return None;
    }
    s.parse().ok()
}

/// `1936.1.1` or `1936.1.1.12` as numbers.
fn parse_date(s: &str) -> Option<Vec<u64>> {
    let parts: Vec<&str> = s.split('.').collect();
    if !(3..=4).contains(&parts.len()) {
        return None;
    }
    parts.iter().map(|p| p.parse().ok()).collect()
}

fn is_date(v: &Val) -> bool {
    matches!(v.atom(), Atom::Str(s) if parse_date(s).is_some())
}

/// Whether a scalar is written as a plain number.  Not when it is quoted, nor
/// when it has leading zeros (`007`), which a number would lose.
pub fn is_plain_number(s: &crate::cst::Scalar) -> bool {
    let digits = s.text.trim_start_matches(['-', '+']).as_bytes();
    let leading_zero = matches!(digits, [b'0', b'0'..=b'9', ..]);
    !s.quoted && !leading_zero && parse_num(&s.text).is_some()
}

pub fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn is_yes(s: &str) -> Option<bool> {
    match s {
        "yes" => Some(true),
        "no" => Some(false),
        _ => None,
    }
}

/// Equality for `==`: numbers by value (`1.000 == 1`), `yes`/`no` equal to
/// `true`/`false`, blocks by content.
pub fn equal(a: &Val, b: &Val) -> bool {
    if let (Some(x), Some(y)) = (a.number(), b.number()) {
        return compare_numbers(&x, &y) == Some(Ordering::Equal);
    }
    match (a.atom(), b.atom()) {
        (Atom::Null, Atom::Null) => true,
        (Atom::Bool(x), Atom::Bool(y)) => x == y,
        (Atom::Bool(x), Atom::Str(s)) | (Atom::Str(s), Atom::Bool(x)) => is_yes(s) == Some(x),
        (Atom::Str(x), Atom::Str(y)) => x == y,
        (Atom::Arr(x), Atom::Arr(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| equal(p, q))
        }
        // The order of the keys does not matter.
        (Atom::Obj(x), Atom::Obj(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, p)| y.iter().any(|(l, q)| k == l && equal(p, q)))
        }
        (Atom::Block(x), Atom::Block(y)) => match (x.children(), y.children()) {
            (Some(p), Some(q)) => entries_equal(p, q),
            _ => false,
        },
        _ => false,
    }
}

fn entries_equal(a: &[Entry], b: &[Entry]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            let keys = match (&x.key, &y.key) {
                (None, None) => true,
                (Some(p), Some(q)) => p.scalar.text == q.scalar.text && p.op == q.op,
                _ => false,
            };
            keys && values_equal(&x.value, &y.value)
        })
}

fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Scalar(x), Value::Scalar(y)) => x.text == y.text,
        (Value::Block(x), Value::Block(y)) => entries_equal(&x.entries, &y.entries),
        (Value::Tagged(x), Value::Tagged(y)) => {
            x.tag.eq_ignore_ascii_case(&y.tag) && entries_equal(&x.block.entries, &y.block.entries)
        }
        _ => false,
    }
}

/// Ordering for `<` `<=` `>` `>=`.  `None` when the values cannot be
/// compared meaningfully (a number and a word, a date and a number): the
/// comparison is then false, so `select(.cost > 10)` skips `cost = @CONST`.
pub fn compare(a: &Val, b: &Val) -> Option<Ordering> {
    if let (Some(x), Some(y)) = (a.number(), b.number()) {
        return compare_numbers(&x, &y);
    }
    match (a.atom(), b.atom()) {
        (Atom::Str(x), Atom::Str(y)) => match (parse_date(x), parse_date(y)) {
            (Some(p), Some(q)) => Some(p.cmp(&q)),
            (None, None) => Some(x.cmp(y)),
            _ => None,
        },
        (Atom::Num(_) | Atom::Int(_), Atom::Str(_))
        | (Atom::Str(_), Atom::Num(_) | Atom::Int(_)) => None,
        _ => Some(total_order(a, b)),
    }
}

fn rank(v: &Val) -> u8 {
    match v.atom() {
        Atom::Null => 0,
        Atom::Bool(false) => 1,
        Atom::Bool(true) => 2,
        Atom::Num(_) | Atom::Int(_) => 3,
        Atom::Str(s) if parse_num(s).is_some() => 3,
        Atom::Str(_) => 4,
        Atom::Arr(_) => 5,
        Atom::Obj(_) => 6,
        Atom::Block(_) => 7,
    }
}

/// A total order for `sort`, `unique`, `min` and `max`: null < false < true
/// < numbers < dates < other strings < arrays < objects < blocks, with numbers
/// and dates compared by value.  Objects are compared by their sorted keys,
/// then by the values in that order, as in jq.
pub fn total_order(a: &Val, b: &Val) -> Ordering {
    let (ra, rb) = (rank(a), rank(b));
    if ra != rb {
        return ra.cmp(&rb);
    }
    match (a.atom(), b.atom()) {
        (Atom::Arr(x), Atom::Arr(y)) => {
            for (p, q) in x.iter().zip(y) {
                let o = total_order(p, q);
                if o != Ordering::Equal {
                    return o;
                }
            }
            x.len().cmp(&y.len())
        }
        (Atom::Obj(x), Atom::Obj(y)) => {
            let sorted = |o: &[(Rc<str>, Val)]| {
                let mut o = o.to_vec();
                o.sort_by(|p, q| p.0.cmp(&q.0));
                o
            };
            let (x, y) = (sorted(x), sorted(y));
            let keys = x.iter().map(|p| &p.0).cmp(y.iter().map(|q| &q.0));
            x.iter()
                .zip(&y)
                .fold(keys, |o, (p, q)| o.then_with(|| total_order(&p.1, &q.1)))
        }
        (Atom::Block(x), Atom::Block(y)) => {
            (x.doc.path.as_deref(), &x.path[..]).cmp(&(y.doc.path.as_deref(), &y.path[..]))
        }
        // The rank says it all.  `compare` would come back here, forever.
        (Atom::Null | Atom::Bool(_), _) => Ordering::Equal,
        // `compare` has no answer for a date and another string.  They must not
        // count as equal: that would not be a total order, and sorting could
        // panic.
        _ => compare(a, b).unwrap_or_else(|| is_date(b).cmp(&is_date(a))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(parse_num("-.15"), Some(-0.15));
        assert_eq!(parse_num("1.000"), Some(1.0));
        assert_eq!(parse_num("1e5"), None);
        assert_eq!(parse_num("inf"), None);
        assert_eq!(parse_num("."), None);
        assert_eq!(parse_num("1936.1.1"), None);
        assert_eq!(fmt_num(20.0), "20");
        assert_eq!(fmt_num(0.5), "0.5");
    }

    #[test]
    fn large_integers() {
        let s = |x: &str| Val::str(x);
        let (a, b) = (s("12345678901234567890"), s("12345678901234567891"));
        assert!(!equal(&a, &b));
        assert!(equal(&a, &s("+12345678901234567890.000")));
        assert_eq!(compare(&a, &b), Some(Ordering::Less));
        assert!(equal(&a, &Val::int(12345678901234567890)));
        // Both round to the same f64, but only one is equal to it.
        let f = Val::Num(9007199254740992.0);
        assert!(equal(&s("9007199254740992"), &f));
        assert_eq!(compare(&s("9007199254740993"), &f), Some(Ordering::Greater));
        // Integers against fractions and floats beyond i128.
        assert_eq!(compare(&s("-1"), &s("-1.5")), Some(Ordering::Greater));
        assert_eq!(compare(&s("1"), &s("1.5")), Some(Ordering::Less));
        assert_eq!(compare(&a, &Val::Num(1e300)), Some(Ordering::Less));
        assert_eq!(compare(&a, &Val::Num(-1e300)), Some(Ordering::Greater));
        assert!(matches!(Val::int(-5), Val::Num(n) if n == -5.0));
        assert_eq!(parse_int("."), None);
        assert_eq!(parse_int("1936.1.1"), None);
    }

    #[test]
    fn comparisons() {
        let s = |x: &str| Val::str(x);
        assert!(equal(&s("1.000"), &Val::Num(1.0)));
        assert!(equal(&s("yes"), &Val::Bool(true)));
        assert!(!equal(&s("GER"), &s("ger")));
        assert_eq!(
            compare(&s("1939.1.1"), &s("1936.12.31")),
            Some(Ordering::Greater)
        );
        assert_eq!(compare(&s("@COST"), &Val::Num(10.0)), None);
        assert_eq!(compare(&s("9"), &s("10")), Some(Ordering::Less));
    }
}
