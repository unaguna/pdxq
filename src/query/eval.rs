//! Evaluator: runs a parsed query on a value and collects the outputs.

use super::loc_table::LocTable;
use super::parser::{Ast, BinOp, InterpPart};
use super::value::{Atom, Node, Val, compare, equal, fmt_num, is_plain_number, total_order};
use crate::cst::Entry;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

/// A runtime error.  `error(v)` raises any value; `try ... catch` gets it.
#[derive(Debug, Clone)]
pub struct RunError {
    pub value: Val,
    /// The entry (or file) that caused the error.
    at: Option<Node>,
}

impl RunError {
    fn msg(s: impl Into<String>) -> RunError {
        RunError::raise(Val::str(s.into()))
    }

    fn raise(value: Val) -> RunError {
        RunError { value, at: None }
    }

    /// Records where the error happened, unless that is already known or `v`
    /// is not an entry.
    fn at(mut self, v: &Val) -> RunError {
        if let (None, Val::Node(n)) = (&self.at, v) {
            self.at = Some(n.clone());
        }
        self
    }

    /// `file:line` of the entry that caused the error, or only the file.
    /// `None` when no file was involved.
    pub fn location(&self) -> Option<String> {
        let n = self.at.as_ref()?;
        let file = n.doc.path.as_deref().unwrap_or("<stdin>");
        Some(match n.line() {
            Some(l) => format!("{file}:{l}"),
            None => file.to_string(),
        })
    }

    pub fn message(&self) -> String {
        match &self.value {
            Val::Str(s) => s.to_string(),
            v => format!("{} (not a string)", to_text(v)),
        }
    }
}

type R<T> = Result<T, RunError>;
type Outs = R<Vec<Val>>;

/// Variables, the localisation table for `loc`, and options.
#[derive(Clone, Default)]
pub struct Env {
    vars: Vars,
    loc: Option<Rc<LocTable>>,
    ignore_case: bool,
}

/// A persistent linked list, so closures can share it.
#[derive(Clone, Default)]
struct Vars(Option<Rc<(String, Val, Vars)>>);

impl Env {
    pub fn bind(&self, name: &str, v: Val) -> Env {
        Env {
            vars: Vars(Some(Rc::new((name.to_string(), v, self.vars.clone())))),
            loc: self.loc.clone(),
            ignore_case: self.ignore_case,
        }
    }

    /// Sets the table that `loc` looks texts up in.
    pub fn with_loc(&self, table: LocTable) -> Env {
        Env {
            loc: Some(Rc::new(table)),
            ..self.clone()
        }
    }

    /// Sets whether `.name` and `has` ignore the case of ASCII letters in keys.
    pub fn with_ignore_case(&self, ignore_case: bool) -> Env {
        Env {
            ignore_case,
            ..self.clone()
        }
    }

    /// Whether the entry has the key `name`.
    fn key_matches(&self, e: &Entry, name: &str) -> bool {
        e.key
            .as_ref()
            .is_some_and(|k| self.name_matches(k.scalar.text.as_str(), name))
    }

    fn name_matches(&self, key: &str, name: &str) -> bool {
        key == name || (self.ignore_case && key.eq_ignore_ascii_case(name))
    }

    fn get(&self, name: &str) -> Option<&Val> {
        let mut cur = &self.vars;
        while let Some(rc) = &cur.0 {
            if rc.0 == name {
                return Some(&rc.1);
            }
            cur = &rc.2;
        }
        None
    }
}

pub fn run(ast: &Ast, input: &Val, env: &Env) -> Outs {
    eval(ast, input, env)
}

fn err<T>(s: impl Into<String>) -> R<T> {
    Err(RunError::msg(s))
}

/// An error caused by the value `v`.
fn err_at<T>(v: &Val, s: impl Into<String>) -> R<T> {
    Err(RunError::msg(s).at(v))
}

/// An error caused by an operand: the one that is not a number, if it is an
/// entry, or else whichever is an entry.
fn err_operands<T>(l: &Val, r: &Val, s: impl Into<String>) -> R<T> {
    let (first, second) = if l.as_num().is_some() { (r, l) } else { (l, r) };
    Err(RunError::msg(s).at(first).at(second))
}

/// Short description of a value for error messages.
fn desc(v: &Val) -> String {
    let t = v.type_name();
    match v.atom() {
        Atom::Str(s) => {
            let s: String = s.chars().take(30).collect();
            format!("{t} \"{s}\"")
        }
        Atom::Num(_) | Atom::Int(_) => format!("{t} {}", to_text(v)),
        _ => t.to_string(),
    }
}

/// Text of a value for string interpolation, `tostring` and `-r`.
pub fn to_text(v: &Val) -> String {
    match v.atom() {
        Atom::Null => "null".into(),
        Atom::Bool(b) => b.to_string(),
        Atom::Num(n) => fmt_num(n),
        Atom::Int(i) => i.to_string(),
        Atom::Str(s) => s.to_string(),
        Atom::Arr(_) | Atom::Obj(_) | Atom::Block(_) => super::output::to_pdx(v),
    }
}

/// Evaluates `ast`.  An error that does not yet name the entry that caused it
/// gets the input here, so the innermost entry is reported.
fn eval(ast: &Ast, input: &Val, env: &Env) -> Outs {
    eval_ast(ast, input, env).map_err(|e| e.at(input))
}

fn eval_ast(ast: &Ast, input: &Val, env: &Env) -> Outs {
    match ast {
        Ast::Identity => Ok(vec![input.clone()]),
        Ast::Recurse => {
            let mut out = Vec::new();
            recurse(input, &mut out);
            Ok(out)
        }
        Ast::Field(name, nth) => {
            let found = field(input, name, env)?;
            match nth {
                None => Ok(found),
                Some(idx) => {
                    let mut out = Vec::new();
                    for i in eval(idx, input, env)? {
                        if let Val::Obj(_) = input {
                            // Keys are unique here, so `[n]` is about the value.
                            for v in &found {
                                out.extend(index(v, &i, env)?);
                            }
                        } else {
                            out.extend(pick(&found, &i)?);
                        }
                    }
                    Ok(out)
                }
            }
        }
        Ast::Index(idx) => {
            let mut out = Vec::new();
            for i in eval(idx, input, env)? {
                out.extend(index(input, &i, env)?);
            }
            Ok(out)
        }
        Ast::Iterate => iterate(input),
        Ast::Pipe(a, b) => {
            let mut out = Vec::new();
            for v in eval(a, input, env)? {
                out.extend(eval(b, &v, env)?);
            }
            Ok(out)
        }
        Ast::Comma(a, b) => {
            let mut out = eval(a, input, env)?;
            out.extend(eval(b, input, env)?);
            Ok(out)
        }
        Ast::Neg(a) => eval(a, input, env)?
            .iter()
            .map(|v| {
                if let Some(i) = v.as_int().and_then(i128::checked_neg) {
                    return Ok(Val::int(i));
                }
                match v.as_num() {
                    Some(n) => Ok(Val::Num(-n)),
                    None => err_at(v, format!("cannot negate {}", desc(v))),
                }
            })
            .collect(),
        Ast::Bin(op, a, b) => {
            let rhs = eval(b, input, env)?;
            let mut out = Vec::new();
            for l in eval(a, input, env)? {
                for r in &rhs {
                    out.push(binop(*op, &l, r)?);
                }
            }
            Ok(out)
        }
        Ast::And(a, b) | Ast::Or(a, b) => {
            let is_and = matches!(ast, Ast::And(..));
            let mut out = Vec::new();
            for l in eval(a, input, env)? {
                if l.truthy() != is_and {
                    out.push(Val::Bool(!is_and));
                    continue;
                }
                for r in eval(b, input, env)? {
                    out.push(Val::Bool(r.truthy()));
                }
            }
            Ok(out)
        }
        Ast::Alt(a, b) => {
            let good: Vec<Val> = match eval(a, input, env) {
                Ok(v) => v.into_iter().filter(Val::truthy).collect(),
                Err(_) => Vec::new(),
            };
            if good.is_empty() {
                eval(b, input, env)
            } else {
                Ok(good)
            }
        }
        Ast::Try(body, catch) => match eval(body, input, env) {
            Ok(v) => Ok(v),
            Err(e) => match catch {
                Some(c) => eval(c, &e.value, env),
                None => Ok(Vec::new()),
            },
        },
        Ast::Num(n) => Ok(vec![Val::Num(*n)]),
        Ast::Int(i) => Ok(vec![Val::Int(*i)]),
        Ast::Str(s) => Ok(vec![Val::str(s.as_str())]),
        Ast::Interp(parts) => {
            let mut acc = vec![String::new()];
            for p in parts {
                match p {
                    InterpPart::Lit(s) => acc.iter_mut().for_each(|a| a.push_str(s)),
                    InterpPart::Expr(e) => {
                        let vals = eval(e, input, env)?;
                        let mut next = Vec::new();
                        for a in &acc {
                            for v in &vals {
                                next.push(format!("{a}{}", to_text(v)));
                            }
                        }
                        acc = next;
                    }
                }
            }
            Ok(acc.into_iter().map(Val::str).collect())
        }
        Ast::Array(None) => Ok(vec![Val::Arr(Rc::new(Vec::new()))]),
        Ast::Array(Some(e)) => Ok(vec![Val::Arr(Rc::new(eval(e, input, env)?))]),
        Ast::Object(fields) => {
            let mut acc: Vec<Vec<(Rc<str>, Val)>> = vec![Vec::new()];
            for (key, value) in fields {
                let keys = eval(key, input, env)?;
                let mut vals = eval(value, input, env)?;
                // A missing key gives no output, but the object is still wanted.
                if vals.is_empty() {
                    vals.push(Val::Null);
                }
                let mut next = Vec::new();
                for a in &acc {
                    for k in &keys {
                        let k: Rc<str> = want_str(k, "object key")?.into();
                        for v in &vals {
                            let mut a = a.clone();
                            a.push((k.clone(), v.clone()));
                            next.push(a);
                        }
                    }
                }
                acc = next;
            }
            Ok(acc.into_iter().map(Val::obj).collect())
        }
        Ast::Var(name) => match env.get(name) {
            Some(v) => Ok(vec![v.clone()]),
            None => err(format!("${name} is not defined")),
        },
        Ast::As(src, name, body) => {
            let mut out = Vec::new();
            for v in eval(src, input, env)? {
                out.extend(eval(body, input, &env.bind(name, v))?);
            }
            Ok(out)
        }
        Ast::Reduce(src, name, init, update) => {
            let mut out = Vec::new();
            for start in eval(init, input, env)? {
                let mut acc = Some(start);
                for v in eval(src, input, env)? {
                    let Some(cur) = acc else { break };
                    acc = eval(update, &cur, &env.bind(name, v))?.pop();
                }
                out.extend(acc);
            }
            Ok(out)
        }
        Ast::If(branches, otherwise) => eval_if(branches, otherwise.as_deref(), input, env),
        Ast::Call(name, args) => call(name, args, input, env),
    }
}

fn eval_if(branches: &[(Ast, Ast)], otherwise: Option<&Ast>, input: &Val, env: &Env) -> Outs {
    let Some(((cond, then), rest)) = branches.split_first() else {
        return match otherwise {
            Some(e) => eval(e, input, env),
            None => Ok(vec![input.clone()]),
        };
    };
    let mut out = Vec::new();
    for c in eval(cond, input, env)? {
        if c.truthy() {
            out.extend(eval(then, input, env)?);
        } else {
            out.extend(eval_if(rest, otherwise, input, env)?);
        }
    }
    Ok(out)
}

/// The input and everything below it, in document order.
fn recurse(v: &Val, out: &mut Vec<Val>) {
    out.push(v.clone());
    match v {
        Val::Arr(a) => a.iter().for_each(|x| recurse(x, out)),
        Val::Obj(o) => o.iter().for_each(|(_, x)| recurse(x, out)),
        Val::Node(n) => {
            if let Some(children) = n.children() {
                for i in 0..children.len() {
                    recurse(&Val::Node(n.child(i)), out);
                }
            }
        }
        _ => {}
    }
}

/// `.[i]`: the i-th item, or what has the key when `i` is a string.
fn index(input: &Val, i: &Val, env: &Env) -> Outs {
    match i.atom() {
        Atom::Str(s) => field(input, s, env),
        _ => Ok(pick(&iterate(input)?, i)?.into_iter().collect()),
    }
}

/// `.name`: all the entries of the block with that key, in order, or the value
/// in an object.  Empty for a scalar entry; an error for strings, numbers and
/// arrays.
fn field(input: &Val, name: &str, env: &Env) -> Outs {
    match input {
        Val::Null => Ok(Vec::new()),
        Val::Obj(o) => Ok(o
            .iter()
            .filter(|(k, _)| env.name_matches(k, name))
            .map(|(_, v)| v.clone())
            .collect()),
        Val::Node(n) => match n.children() {
            Some(children) => Ok(children
                .iter()
                .enumerate()
                .filter(|(_, e)| env.key_matches(e, name))
                .map(|(i, _)| Val::Node(n.child(i)))
                .collect()),
            // A scalar entry has no children, like a block without the key:
            // `..focus | .id` skips `prerequisite = { focus = X }`.
            None => Ok(Vec::new()),
        },
        _ => err(format!("cannot get .{name} of {}", desc(input))),
    }
}

/// `.[]`: the entries of a block, the elements of an array or the values of an
/// object.
fn iterate(input: &Val) -> Outs {
    match input {
        Val::Arr(a) => Ok(a.as_ref().clone()),
        Val::Obj(o) => Ok(o.iter().map(|(_, v)| v.clone()).collect()),
        Val::Node(n) => match n.children() {
            Some(children) => Ok((0..children.len()).map(|i| Val::Node(n.child(i))).collect()),
            None => err(format!("cannot iterate over {}", desc(input))),
        },
        _ => err(format!("cannot iterate over {}", desc(input))),
    }
}

/// The `idx`-th item, counting from the end when negative.
fn pick(items: &[Val], idx: &Val) -> R<Option<Val>> {
    let Some(i) = idx.as_num() else {
        return err_at(idx, format!("cannot use {} as an index", desc(idx)));
    };
    let i = i.floor() as i64;
    let i = if i < 0 { items.len() as i64 + i } else { i };
    Ok(usize::try_from(i).ok().and_then(|i| items.get(i)).cloned())
}

/// Exact arithmetic on integers.  `None` when the result is not an integer or
/// does not fit, and for other operands and operators.
fn int_op(op: BinOp, l: &Val, r: &Val) -> Option<Val> {
    let (a, b) = (l.as_int()?, r.as_int()?);
    let n = match op {
        BinOp::Add => a.checked_add(b)?,
        BinOp::Sub => a.checked_sub(b)?,
        BinOp::Mul => a.checked_mul(b)?,
        BinOp::Div if a.checked_rem(b)? == 0 => a.checked_div(b)?,
        BinOp::Mod => a.checked_rem(b)?,
        _ => return None,
    };
    Some(Val::int(n))
}

fn binop(op: BinOp, l: &Val, r: &Val) -> R<Val> {
    if let Some(v) = int_op(op, l, r) {
        return Ok(v);
    }
    let cmp = |want: fn(Ordering) -> bool| Val::Bool(compare(l, r).is_some_and(want));
    Ok(match op {
        BinOp::Eq => Val::Bool(equal(l, r)),
        BinOp::Ne => Val::Bool(!equal(l, r)),
        BinOp::Lt => cmp(|o| o == Ordering::Less),
        BinOp::Le => cmp(|o| o != Ordering::Greater),
        BinOp::Gt => cmp(|o| o == Ordering::Greater),
        BinOp::Ge => cmp(|o| o != Ordering::Less),
        BinOp::Add => match (l.atom(), r.atom()) {
            (Atom::Null, _) => r.clone(),
            (_, Atom::Null) => l.clone(),
            (Atom::Arr(a), Atom::Arr(b)) => Val::Arr(Rc::new(a.iter().chain(b).cloned().collect())),
            (Atom::Obj(a), Atom::Obj(b)) => Val::obj(a.iter().chain(b).cloned()),
            _ => match (l.as_num(), r.as_num()) {
                (Some(a), Some(b)) => Val::Num(a + b),
                _ => match (l.atom(), r.atom()) {
                    (Atom::Str(a), Atom::Str(b)) => Val::str(format!("{a}{b}")),
                    _ => {
                        return err_operands(
                            l,
                            r,
                            format!("cannot add {} and {}", desc(l), desc(r)),
                        );
                    }
                },
            },
        },
        BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
            if op == BinOp::Sub
                && let (Atom::Arr(a), Atom::Arr(b)) = (l.atom(), r.atom())
            {
                return Ok(Val::Arr(Rc::new(
                    a.iter()
                        .filter(|x| !b.iter().any(|y| equal(x, y)))
                        .cloned()
                        .collect(),
                )));
            }
            let (Some(a), Some(b)) = (l.as_num(), r.as_num()) else {
                let name = match op {
                    BinOp::Sub => "subtract",
                    BinOp::Mul => "multiply",
                    BinOp::Div => "divide",
                    _ => "take the remainder of",
                };
                return err_operands(l, r, format!("cannot {name} {} and {}", desc(l), desc(r)));
            };
            match op {
                BinOp::Sub => Val::Num(a - b),
                BinOp::Mul => Val::Num(a * b),
                BinOp::Div if b == 0.0 => return err_at(r, "division by zero"),
                BinOp::Div => Val::Num(a / b),
                _ => {
                    let (a, b) = (a.trunc() as i64, b.trunc() as i64);
                    if b == 0 {
                        return err_at(r, "remainder by zero");
                    }
                    Val::Num((a % b) as f64)
                }
            }
        }
    })
}

/// Evaluates every argument and calls `f` for each combination.
fn cartesian(args: &[Ast], input: &Val, env: &Env, f: &mut dyn FnMut(&[Val]) -> R<Val>) -> Outs {
    let mut combos: Vec<Vec<Val>> = vec![Vec::new()];
    for a in args {
        let vals = eval(a, input, env)?;
        let mut next = Vec::new();
        for c in &combos {
            for v in &vals {
                let mut c = c.clone();
                c.push(v.clone());
                next.push(c);
            }
        }
        combos = next;
    }
    combos.iter().map(|c| f(c)).collect()
}

fn want_str<'a>(v: &'a Val, what: &str) -> R<&'a str> {
    match v.atom() {
        Atom::Str(s) => Ok(s),
        _ => err_at(v, format!("{what}: expected a string, got {}", desc(v))),
    }
}

fn want_arr(v: &Val, what: &str) -> R<Vec<Val>> {
    match v {
        Val::Arr(_) | Val::Obj(_) => iterate(v),
        Val::Node(n) if n.children().is_some() => iterate(v),
        _ => err(format!(
            "{what}: expected an array, an object or a block, got {}",
            desc(v)
        )),
    }
}

fn arr(v: Vec<Val>) -> Val {
    Val::Arr(Rc::new(v))
}

fn one(v: Val) -> Outs {
    Ok(vec![v])
}

thread_local! {
    static REGEX_CACHE: std::cell::RefCell<HashMap<String, Rc<regex::Regex>>> = Default::default();
}

/// A compiled regular expression with the flags that are not part of it.
struct Pattern {
    re: Rc<regex::Regex>,
    /// `g`: all the matches, not only the first one.
    global: bool,
    /// `n`: ignore empty matches.
    skip_empty: bool,
}

impl Pattern {
    fn matches<'s>(&self, s: &'s str) -> Vec<regex::Captures<'s>> {
        self.re
            .captures_iter(s)
            .filter(|c| !(self.skip_empty && c[0].is_empty()))
            .take(if self.global { usize::MAX } else { 1 })
            .collect()
    }

    /// The named groups of a match as an object; `null` for a group that did
    /// not take part.
    fn groups(&self, c: &regex::Captures) -> Val {
        Val::obj(self.re.capture_names().flatten().map(|name| {
            let v = c.name(name).map_or(Val::Null, |m| Val::str(m.as_str()));
            (Rc::from(name), v)
        }))
    }
}

/// Compiles `re` for the function `what`.
fn pattern(what: &str, re: &str, flags: &str) -> R<Pattern> {
    let mut prefix = String::new();
    for f in flags.chars() {
        match f {
            'i' | 'x' | 's' => prefix.push(f),
            'g' | 'n' => {}
            _ => return err(format!("{what}: unknown regex flag '{f}'")),
        }
    }
    let pattern = if prefix.is_empty() {
        re.to_string()
    } else {
        format!("(?{prefix}){re}")
    };
    REGEX_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if !c.contains_key(&pattern) {
            let r = regex::Regex::new(&pattern)
                .map_err(|e| RunError::msg(format!("{what}: invalid regex: {e}")))?;
            c.insert(pattern.clone(), Rc::new(r));
        }
        Ok(Pattern {
            re: c[&pattern].clone(),
            global: flags.contains('g'),
            skip_empty: flags.contains('n'),
        })
    })
}

/// `sub`, `gsub`, `capture` and `splits`.
fn regex_fn(name: &str, args: &[Ast], input: &Val, env: &Env) -> Outs {
    let s = want_str(input, name)?;
    // The replacement is run on each match, not on the input.
    let (replacement, flags) = match name {
        "sub" | "gsub" => (Some(&args[1]), args.get(2)),
        _ => (None, args.get(1)),
    };
    let flags = match flags {
        Some(f) => eval(f, input, env)?,
        None => vec![Val::str("")],
    };
    let mut out = Vec::new();
    for f in &flags {
        for re in &eval(&args[0], input, env)? {
            let mut p = pattern(name, want_str(re, name)?, want_str(f, name)?)?;
            p.global |= matches!(name, "gsub" | "splits");
            let matches = p.matches(s);
            if name == "capture" {
                out.extend(matches.iter().map(|c| p.groups(c)));
                continue;
            }
            // The text up to the end of the last match; one for each output of
            // the replacement.
            let mut done: Vec<String> = Vec::new();
            let mut end = 0;
            for (i, c) in matches.iter().enumerate() {
                let m = c.get(0).unwrap();
                let before = &s[end..m.start()];
                end = m.end();
                let Some(replacement) = replacement else {
                    out.push(Val::str(before));
                    continue;
                };
                let texts = eval(replacement, &p.groups(c), env)?;
                if i == 0 {
                    done = vec![String::new(); texts.len()];
                }
                // With several outputs, the n-th result uses the n-th output
                // for every match.
                done.truncate(texts.len());
                for (d, t) in done.iter_mut().zip(&texts) {
                    d.push_str(before);
                    d.push_str(want_str(t, name)?);
                }
            }
            let rest = &s[end..];
            if replacement.is_none() || matches.is_empty() {
                out.push(Val::str(rest));
            } else {
                out.extend(done.into_iter().map(|d| Val::str(d + rest)));
            }
        }
    }
    Ok(out)
}

/// `@tsv` and `@csv`: one line for an array, or for the values of an object or
/// a block.
fn table_row(format: &str, input: &Val) -> R<Val> {
    let csv = format == "@csv";
    let cells: Vec<String> = want_arr(input, format)?
        .iter()
        .map(|v| {
            Ok(match v.atom() {
                Atom::Null => String::new(),
                Atom::Str(s) if csv => match v {
                    Val::Node(n) if n.scalar().is_some_and(is_plain_number) => s.to_string(),
                    _ => format!("\"{}\"", s.replace('"', "\"\"")),
                },
                Atom::Str(s) => s
                    .replace('\\', "\\\\")
                    .replace('\t', "\\t")
                    .replace('\n', "\\n")
                    .replace('\r', "\\r"),
                Atom::Bool(_) | Atom::Num(_) | Atom::Int(_) => to_text(v),
                Atom::Arr(_) | Atom::Obj(_) | Atom::Block(_) => {
                    return err_at(v, format!("{format}: {} cannot be a cell", desc(v)));
                }
            })
        })
        .collect::<R<_>>()?;
    Ok(Val::str(cells.join(if csv { "," } else { "\t" })))
}

fn sort_vals(mut v: Vec<(Val, Val)>) -> Vec<(Val, Val)> {
    v.sort_by(|a, b| total_order(&a.0, &b.0));
    v
}

/// Pairs each element with the (array of) outputs of `f` for it.
fn keyed(items: Vec<Val>, f: &Ast, env: &Env) -> R<Vec<(Val, Val)>> {
    items
        .into_iter()
        .map(|x| Ok((arr(eval(f, &x, env)?), x)))
        .collect()
}

/// Built-in functions as `(name, arity)`: every pair that `call` handles.
/// The parser rejects calls to anything else.
pub(super) const BUILTINS: &[(&str, usize)] = &[
    ("empty", 0),
    ("null", 0),
    ("true", 0),
    ("false", 0),
    ("yes", 0),
    ("no", 0),
    ("not", 0),
    ("error", 0),
    ("error", 1),
    ("select", 1),
    ("recurse", 0),
    ("values", 0),
    ("type", 0),
    ("length", 0),
    ("first", 0),
    ("last", 0),
    ("first", 1),
    ("last", 1),
    ("count", 1),
    ("isempty", 1),
    ("limit", 2),
    ("nth", 2),
    ("range", 1),
    ("range", 2),
    ("map", 1),
    ("any", 0),
    ("all", 0),
    ("any", 1),
    ("all", 1),
    ("add", 0),
    ("sort", 0),
    ("unique", 0),
    ("min", 0),
    ("max", 0),
    ("sort_by", 1),
    ("unique_by", 1),
    ("group_by", 1),
    ("min_by", 1),
    ("max_by", 1),
    ("tostring", 0),
    ("tonumber", 0),
    ("ascii_downcase", 0),
    ("ascii_upcase", 0),
    ("floor", 0),
    ("ceil", 0),
    ("round", 0),
    ("abs", 0),
    ("startswith", 1),
    ("endswith", 1),
    ("ltrimstr", 1),
    ("rtrimstr", 1),
    ("contains", 1),
    ("split", 1),
    ("join", 1),
    ("test", 1),
    ("test", 2),
    ("sub", 2),
    ("sub", 3),
    ("gsub", 2),
    ("gsub", 3),
    ("capture", 1),
    ("capture", 2),
    ("splits", 1),
    ("splits", 2),
    ("@tsv", 0),
    ("@csv", 0),
    ("has", 1),
    ("keys", 0),
    ("key", 0),
    ("op", 0),
    ("value", 0),
    ("quoted", 0),
    ("tag", 0),
    ("line", 0),
    ("file", 0),
    ("input_filename", 0),
    ("parent", 0),
    ("isblock", 0),
    ("isscalar", 0),
    ("version", 0),
    ("loc", 0),
];

fn call(name: &str, args: &[Ast], input: &Val, env: &Env) -> Outs {
    let arity = args.len();
    let a0 = || &args[0];
    match (name, arity) {
        ("empty", 0) => Ok(Vec::new()),
        ("null", 0) => one(Val::Null),
        ("true", 0) => one(Val::Bool(true)),
        ("false", 0) => one(Val::Bool(false)),
        ("yes", 0) | ("no", 0) => one(Val::str(name)),
        ("not", 0) => one(Val::Bool(!input.truthy())),
        ("error", 0) => Err(RunError::raise(input.clone())),
        ("error", 1) => match eval(a0(), input, env)?.into_iter().next() {
            Some(v) => Err(RunError::raise(v.clone()).at(&v)),
            None => Ok(Vec::new()),
        },
        ("select", 1) => {
            for v in eval(a0(), input, env)? {
                if v.truthy() {
                    return one(input.clone());
                }
            }
            Ok(Vec::new())
        }
        ("recurse", 0) => eval(&Ast::Recurse, input, env),
        ("values", 0) => Ok(if matches!(input, Val::Null) {
            Vec::new()
        } else {
            vec![input.clone()]
        }),
        ("type", 0) => one(Val::str(input.type_name())),
        ("length", 0) => one(match input.atom() {
            Atom::Null => Val::Num(0.0),
            Atom::Bool(_) => return err("boolean has no length"),
            Atom::Num(n) => Val::Num(n.abs()),
            Atom::Int(i) => i.checked_abs().map_or(Val::Num((i as f64).abs()), Val::int),
            Atom::Str(s) => Val::Num(s.chars().count() as f64),
            Atom::Arr(a) => Val::Num(a.len() as f64),
            Atom::Obj(o) => Val::Num(o.len() as f64),
            Atom::Block(n) => Val::Num(n.children().map_or(0, <[_]>::len) as f64),
        }),
        ("first", 0) => Ok(want_arr(input, "first")?.into_iter().take(1).collect()),
        ("last", 0) => Ok(want_arr(input, "last")?
            .into_iter()
            .last()
            .into_iter()
            .collect()),
        ("first", 1) => Ok(eval(a0(), input, env)?.into_iter().take(1).collect()),
        ("last", 1) => Ok(eval(a0(), input, env)?
            .into_iter()
            .last()
            .into_iter()
            .collect()),
        ("count", 1) => one(Val::Num(eval(a0(), input, env)?.len() as f64)),
        ("isempty", 1) => one(Val::Bool(eval(a0(), input, env)?.is_empty())),
        ("limit", 2) | ("nth", 2) => {
            let items = eval(&args[1], input, env)?;
            let mut out = Vec::new();
            for n in eval(a0(), input, env)? {
                let Some(n) = n.as_num() else {
                    return err(format!("{name}: expected a number"));
                };
                let n = n.max(0.0) as usize;
                if name == "limit" {
                    out.extend(items.iter().take(n).cloned());
                } else {
                    out.extend(items.get(n).cloned());
                }
            }
            Ok(out)
        }
        ("range", 1) | ("range", 2) => {
            let mut out = Vec::new();
            cartesian(args, input, env, &mut |v| {
                let nums: Option<Vec<f64>> = v.iter().map(Val::as_num).collect();
                let Some(nums) = nums else {
                    return err("range: expected numbers");
                };
                let (from, to) = if nums.len() == 1 {
                    (0.0, nums[0])
                } else {
                    (nums[0], nums[1])
                };
                let mut i = from;
                while i < to {
                    out.push(Val::Num(i));
                    i += 1.0;
                }
                Ok(Val::Null)
            })?;
            Ok(out)
        }
        ("map", 1) => {
            let mut out = Vec::new();
            for x in want_arr(input, "map")? {
                out.extend(eval(a0(), &x, env)?);
            }
            one(arr(out))
        }
        ("any", 0) | ("all", 0) => {
            let items = want_arr(input, name)?;
            one(Val::Bool(if name == "any" {
                items.iter().any(Val::truthy)
            } else {
                items.iter().all(Val::truthy)
            }))
        }
        ("any", 1) | ("all", 1) => {
            let mut res = name == "all";
            for x in want_arr(input, name)? {
                let t = eval(a0(), &x, env)?.iter().any(Val::truthy);
                if t != res {
                    res = t;
                    break;
                }
            }
            one(Val::Bool(res))
        }
        ("add", 0) => {
            let mut acc = Val::Null;
            for x in want_arr(input, "add")? {
                acc = binop(BinOp::Add, &acc, &x)?;
            }
            one(acc)
        }
        ("sort", 0) => {
            let mut items = want_arr(input, "sort")?;
            items.sort_by(total_order);
            one(arr(items))
        }
        ("unique", 0) => {
            let mut items = want_arr(input, "unique")?;
            items.sort_by(total_order);
            items.dedup_by(|a, b| equal(a, b));
            one(arr(items))
        }
        ("min", 0) | ("max", 0) => {
            let items = want_arr(input, name)?;
            let best = if name == "min" {
                items.into_iter().min_by(total_order)
            } else {
                items.into_iter().max_by(total_order)
            };
            one(best.unwrap_or(Val::Null))
        }
        ("sort_by", 1) | ("unique_by", 1) | ("group_by", 1) | ("min_by", 1) | ("max_by", 1) => {
            let items = sort_vals(keyed(want_arr(input, name)?, a0(), env)?);
            one(match name {
                "sort_by" => arr(items.into_iter().map(|(_, v)| v).collect()),
                "min_by" => items.into_iter().next().map_or(Val::Null, |(_, v)| v),
                "max_by" => items.into_iter().last().map_or(Val::Null, |(_, v)| v),
                _ => {
                    let mut groups: Vec<(Val, Vec<Val>)> = Vec::new();
                    for (k, v) in items {
                        match groups.last_mut() {
                            Some((gk, g)) if equal(gk, &k) => g.push(v),
                            _ => groups.push((k, vec![v])),
                        }
                    }
                    if name == "unique_by" {
                        arr(groups
                            .into_iter()
                            .map(|(_, mut g)| g.swap_remove(0))
                            .collect())
                    } else {
                        arr(groups.into_iter().map(|(_, g)| arr(g)).collect())
                    }
                }
            })
        }
        ("tostring", 0) => one(match input {
            Val::Str(_) => input.clone(),
            _ => Val::str(to_text(input)),
        }),
        ("tonumber", 0) => match (input.as_int(), input.as_num()) {
            (Some(i), _) => one(Val::int(i)),
            (None, Some(n)) => one(Val::Num(n)),
            (None, None) => err(format!("cannot convert {} to a number", desc(input))),
        },
        ("ascii_downcase", 0) | ("ascii_upcase", 0) => {
            let s = want_str(input, name)?;
            one(Val::str(if name == "ascii_downcase" {
                s.to_ascii_lowercase()
            } else {
                s.to_ascii_uppercase()
            }))
        }
        ("floor", 0) | ("ceil", 0) | ("round", 0) | ("abs", 0) => {
            if let Some(i) = input.as_int() {
                let i = if name == "abs" {
                    i.checked_abs()
                } else {
                    Some(i)
                };
                if let Some(i) = i {
                    return one(Val::int(i));
                }
            }
            let Some(n) = input.as_num() else {
                return err(format!("{name}: expected a number, got {}", desc(input)));
            };
            one(Val::Num(match name {
                "floor" => n.floor(),
                "ceil" => n.ceil(),
                "round" => n.round(),
                _ => n.abs(),
            }))
        }
        ("startswith", 1)
        | ("endswith", 1)
        | ("ltrimstr", 1)
        | ("rtrimstr", 1)
        | ("contains", 1)
        | ("split", 1)
        | ("join", 1)
        | ("test", 1)
        | ("test", 2)
        | ("has", 1) => cartesian(args, input, env, &mut |v| str_fn(name, input, v, env)),
        ("sub", 2)
        | ("sub", 3)
        | ("gsub", 2)
        | ("gsub", 3)
        | ("capture", 1)
        | ("capture", 2)
        | ("splits", 1)
        | ("splits", 2) => regex_fn(name, args, input, env),
        ("@tsv", 0) | ("@csv", 0) => one(table_row(name, input)?),
        ("loc", 0) => {
            let Some(table) = &env.loc else {
                return err("loc: no localisation loaded; use --loc DIR");
            };
            let key = match input.atom() {
                Atom::Null => return one(Val::Null),
                Atom::Str(s) => s.to_string(),
                Atom::Num(_) | Atom::Int(_) => to_text(input),
                _ => return err(format!("loc: expected a key, got {}", desc(input))),
            };
            one(table.get(&key).map_or(Val::Null, |n| Val::Node(n.clone())))
        }
        ("keys", 0) => match input {
            Val::Obj(o) => one(arr(o.iter().map(|(k, _)| Val::Str(k.clone())).collect())),
            Val::Node(n) if n.children().is_some() => one(arr(n
                .children()
                .unwrap()
                .iter()
                .filter_map(|e| e.key.as_ref().map(|k| Val::str(k.scalar.text.as_str())))
                .collect())),
            _ => err(format!(
                "keys: expected a block or an object, got {}",
                desc(input)
            )),
        },
        ("key", 0)
        | ("op", 0)
        | ("value", 0)
        | ("quoted", 0)
        | ("tag", 0)
        | ("version", 0)
        | ("line", 0)
        | ("file", 0)
        | ("input_filename", 0)
        | ("parent", 0)
        | ("isblock", 0)
        | ("isscalar", 0) => node_fn(name, input),
        // The parser only lets through calls listed in `BUILTINS`.
        _ => err(format!("{name}/{arity} is not defined")),
    }
}

fn str_fn(name: &str, input: &Val, args: &[Val], env: &Env) -> R<Val> {
    let a = &args[0];
    Ok(match name {
        "has" => {
            let k = want_str(a, "has")?;
            match input {
                Val::Obj(o) => Val::Bool(o.iter().any(|(key, _)| env.name_matches(key, k))),
                Val::Node(n) if n.children().is_some() => {
                    Val::Bool(n.children().unwrap().iter().any(|e| env.key_matches(e, k)))
                }
                _ => {
                    return err(format!(
                        "has: expected a block or an object, got {}",
                        desc(input)
                    ));
                }
            }
        }
        "join" => {
            let sep = want_str(a, "join")?;
            let parts: Vec<String> = want_arr(input, "join")?
                .iter()
                .map(|v| match v.atom() {
                    Atom::Null => String::new(),
                    _ => to_text(v),
                })
                .collect();
            Val::str(parts.join(sep))
        }
        "contains" => match (input.atom(), a.atom()) {
            (Atom::Str(s), Atom::Str(t)) => Val::Bool(s.contains(t)),
            (Atom::Arr(xs), Atom::Arr(ys)) => {
                Val::Bool(ys.iter().all(|y| xs.iter().any(|x| equal(x, y))))
            }
            _ => Val::Bool(equal(input, a)),
        },
        _ => {
            let s = want_str(input, name)?;
            let t = want_str(a, name)?;
            match name {
                "startswith" => Val::Bool(s.starts_with(t)),
                "endswith" => Val::Bool(s.ends_with(t)),
                "ltrimstr" => Val::str(s.strip_prefix(t).unwrap_or(s)),
                "rtrimstr" => Val::str(s.strip_suffix(t).unwrap_or(s)),
                "split" => arr(s.split(t).map(Val::str).collect()),
                "test" => {
                    let flags = match args.get(1) {
                        Some(f) => want_str(f, "test")?,
                        None => "",
                    };
                    Val::Bool(pattern("test", t, flags)?.re.is_match(s))
                }
                _ => unreachable!(),
            }
        }
    })
}

fn node_fn(name: &str, input: &Val) -> Outs {
    let node: Option<&Node> = match input {
        Val::Node(n) => Some(n),
        _ => None,
    };
    let entry = node.filter(|n| !n.as_value).and_then(Node::entry);
    one(match name {
        "key" => entry
            .and_then(|e| e.key.as_ref())
            .map_or(Val::Null, |k| Val::str(k.scalar.text.as_str())),
        "op" => entry
            .and_then(|e| e.key.as_ref())
            .map_or(Val::Null, |k| Val::str(k.op.as_str())),
        "value" => match node {
            Some(n) if !n.is_root() => match n.scalar() {
                Some(s) => Val::str(s.text.as_str()),
                None => Val::Node(Node {
                    as_value: true,
                    ..n.clone()
                }),
            },
            _ => input.clone(),
        },
        "version" => entry
            .and_then(|e| e.key.as_ref())
            .and_then(|k| k.version.as_deref())
            .map_or(Val::Null, Val::str),
        "quoted" => Val::Bool(node.and_then(Node::scalar).is_some_and(|s| s.quoted)),
        "tag" => match node.and_then(Node::entry).map(|e| &e.value) {
            Some(crate::cst::Value::Tagged(t)) => Val::str(t.tag.as_str()),
            _ => Val::Null,
        },
        "line" => node
            .and_then(Node::line)
            .map_or(Val::Null, |l| Val::Num(l as f64)),
        "file" | "input_filename" => node
            .and_then(|n| n.doc.path.as_deref())
            .map_or(Val::Null, Val::str),
        "parent" => match node.and_then(Node::parent) {
            Some(p) => Val::Node(p),
            None => return Ok(Vec::new()),
        },
        "isblock" => Val::Bool(matches!(input.atom(), Atom::Block(_))),
        "isscalar" => Val::Bool(
            node.is_some_and(|n| n.scalar().is_some())
                || matches!(input, Val::Str(_) | Val::Num(_) | Val::Int(_)),
        ),
        _ => unreachable!(),
    })
}
