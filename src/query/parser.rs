//! Parser for the query language (a subset of jq with PDX-specific paths).

use super::QueryError;
use super::eval::BUILTINS;
use super::lexer::{StrPart, Tok, tokenize};

#[derive(Debug, Clone, PartialEq)]
pub enum Ast {
    Identity,
    /// `..`
    Recurse,
    /// `.foo`, `.foo[n]`: entries with the key (optionally only the n-th one).
    Field(String, Option<Box<Ast>>),
    /// `.[e]`
    Index(Box<Ast>),
    /// `.[]`
    Iterate,
    Pipe(Box<Ast>, Box<Ast>),
    Comma(Box<Ast>, Box<Ast>),
    Neg(Box<Ast>),
    Bin(BinOp, Box<Ast>, Box<Ast>),
    And(Box<Ast>, Box<Ast>),
    Or(Box<Ast>, Box<Ast>),
    /// `a // b`
    Alt(Box<Ast>, Box<Ast>),
    Try(Box<Ast>, Option<Box<Ast>>),
    Num(f64),
    /// An integer that `f64` cannot hold exactly.
    Int(i128),
    Str(String),
    Interp(Vec<InterpPart>),
    Array(Option<Box<Ast>>),
    /// `{ key: value, ... }`
    Object(Vec<(Ast, Ast)>),
    Var(String),
    /// `src as $name | body`
    As(Box<Ast>, String, Box<Ast>),
    /// `reduce src as $name (init; update)`
    Reduce(Box<Ast>, String, Box<Ast>, Box<Ast>),
    /// `if c then a elif ... else b end`
    If(Vec<(Ast, Ast)>, Option<Box<Ast>>),
    Call(String, Vec<Ast>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum InterpPart {
    Lit(String),
    Expr(Ast),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

pub fn parse(src: &str) -> Result<Ast, QueryError> {
    let toks = tokenize(src)?;
    let mut p = Parser {
        toks,
        pos: 0,
        end: src.len(),
    };
    if p.toks.is_empty() {
        return Ok(Ast::Identity);
    }
    let ast = p.pipe()?;
    p.expect_end()?;
    Ok(ast)
}

struct Parser {
    toks: Vec<(Tok, usize)>,
    pos: usize,
    /// Source position used for errors at the end of input.
    end: usize,
}

fn b(a: Ast) -> Box<Ast> {
    Box::new(a)
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|(t, _)| t)
    }

    fn here(&self) -> usize {
        self.toks.get(self.pos).map_or(self.end, |(_, p)| *p)
    }

    fn err<T>(&self, msg: impl Into<String>) -> Result<T, QueryError> {
        Err(QueryError::at(self.here(), msg))
    }

    fn is_op(&self, op: &str) -> bool {
        matches!(self.peek(), Some(Tok::Op(o)) if *o == op)
    }

    fn is_kw(&self, kw: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(i)) if i == kw)
    }

    fn eat_op(&mut self, op: &str) -> bool {
        if self.is_op(op) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_kw(&mut self, kw: &str) -> bool {
        if self.is_kw(kw) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expect_op(&mut self, op: &str) -> Result<(), QueryError> {
        if self.eat_op(op) {
            Ok(())
        } else {
            self.err(format!("expected '{op}'{}", self.found()))
        }
    }

    fn expect_kw(&mut self, kw: &str) -> Result<(), QueryError> {
        if self.eat_kw(kw) {
            Ok(())
        } else {
            self.err(format!("expected '{kw}'{}", self.found()))
        }
    }

    fn found(&self) -> String {
        match self.peek() {
            None => " but the query ended".into(),
            Some(t) => format!(" but found {}", describe(t)),
        }
    }

    fn expect_end(&self) -> Result<(), QueryError> {
        match self.peek() {
            None => Ok(()),
            Some(t) => self.err(format!("unexpected {}", describe(t))),
        }
    }

    fn pipe(&mut self) -> Result<Ast, QueryError> {
        let lhs = self.comma()?;
        if self.eat_op("|") {
            Ok(Ast::Pipe(b(lhs), b(self.pipe()?)))
        } else {
            Ok(lhs)
        }
    }

    fn comma(&mut self) -> Result<Ast, QueryError> {
        let mut lhs = self.alt()?;
        while self.eat_op(",") {
            lhs = Ast::Comma(b(lhs), b(self.alt()?));
        }
        Ok(lhs)
    }

    fn alt(&mut self) -> Result<Ast, QueryError> {
        let lhs = self.or()?;
        if let Some(Tok::Op(op)) = self.peek()
            && matches!(*op, "=" | "|=" | "+=" | "-=" | "*=" | "/=" | "%=" | "//=")
        {
            return self.err(format!("assignment ('{op}') is not supported yet"));
        }
        if self.eat_op("//") {
            Ok(Ast::Alt(b(lhs), b(self.alt()?)))
        } else {
            Ok(lhs)
        }
    }

    fn or(&mut self) -> Result<Ast, QueryError> {
        let mut lhs = self.and()?;
        while self.eat_kw("or") {
            lhs = Ast::Or(b(lhs), b(self.and()?));
        }
        Ok(lhs)
    }

    fn and(&mut self) -> Result<Ast, QueryError> {
        let mut lhs = self.compare()?;
        while self.eat_kw("and") {
            lhs = Ast::And(b(lhs), b(self.compare()?));
        }
        Ok(lhs)
    }

    fn compare(&mut self) -> Result<Ast, QueryError> {
        let lhs = self.additive()?;
        let op = match self.peek() {
            Some(Tok::Op("==")) => BinOp::Eq,
            Some(Tok::Op("!=")) => BinOp::Ne,
            Some(Tok::Op("<")) => BinOp::Lt,
            Some(Tok::Op("<=")) => BinOp::Le,
            Some(Tok::Op(">")) => BinOp::Gt,
            Some(Tok::Op(">=")) => BinOp::Ge,
            _ => return Ok(lhs),
        };
        self.pos += 1;
        let rhs = self.additive()?;
        Ok(Ast::Bin(op, b(lhs), b(rhs)))
    }

    fn additive(&mut self) -> Result<Ast, QueryError> {
        let mut lhs = self.multiplicative()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op("+")) => BinOp::Add,
                Some(Tok::Op("-")) => BinOp::Sub,
                _ => return Ok(lhs),
            };
            self.pos += 1;
            lhs = Ast::Bin(op, b(lhs), b(self.multiplicative()?));
        }
    }

    fn multiplicative(&mut self) -> Result<Ast, QueryError> {
        let mut lhs = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(Tok::Op("*")) => BinOp::Mul,
                Some(Tok::Op("/")) => BinOp::Div,
                Some(Tok::Op("%")) => BinOp::Mod,
                _ => return Ok(lhs),
            };
            self.pos += 1;
            lhs = Ast::Bin(op, b(lhs), b(self.unary()?));
        }
    }

    fn unary(&mut self) -> Result<Ast, QueryError> {
        if self.eat_op("-") {
            return Ok(Ast::Neg(b(self.unary()?)));
        }
        self.postfix(true)
    }

    /// A term followed by path suffixes (`.foo`, `[n]`, `[]`, `?`), and
    /// optionally `as $x | body`.
    fn postfix(&mut self, allow_as: bool) -> Result<Ast, QueryError> {
        let mut acc = self.term()?;
        // `.foo.[n]` indexes the result instead of picking the n-th `foo`.
        let mut dotted = false;
        loop {
            let was_dotted = std::mem::take(&mut dotted);
            match self.peek() {
                Some(Tok::Field(name)) => {
                    let f = Ast::Field(name.clone(), None);
                    self.pos += 1;
                    acc = pipe(acc, f);
                }
                Some(Tok::DeepField(name)) => {
                    let f = deep_field(name.clone());
                    self.pos += 1;
                    acc = pipe(acc, f);
                }
                Some(Tok::Dot)
                    if matches!(self.toks.get(self.pos + 1), Some((Tok::Op("["), _))) =>
                {
                    self.pos += 1;
                    dotted = true;
                }
                Some(Tok::Op("[")) => {
                    self.pos += 1;
                    if self.eat_op("]") {
                        acc = pipe(acc, Ast::Iterate);
                        continue;
                    }
                    let idx = self.pipe()?;
                    self.expect_op("]")?;
                    acc = if was_dotted {
                        pipe(acc, Ast::Index(b(idx)))
                    } else {
                        apply_index(acc, idx)
                    };
                }
                Some(Tok::Op("?")) => {
                    self.pos += 1;
                    acc = Ast::Try(b(acc), None);
                }
                _ => break,
            }
        }
        if allow_as && self.eat_kw("as") {
            let name = self.var_name()?;
            self.expect_op("|")?;
            let body = self.pipe()?;
            return Ok(Ast::As(b(acc), name, b(body)));
        }
        Ok(acc)
    }

    fn var_name(&mut self) -> Result<String, QueryError> {
        match self.peek() {
            Some(Tok::Var(v)) => {
                let v = v.clone();
                self.pos += 1;
                Ok(v)
            }
            _ => self.err(format!("expected a variable like $x{}", self.found())),
        }
    }

    fn term(&mut self) -> Result<Ast, QueryError> {
        let Some(tok) = self.peek().cloned() else {
            return self.err("unexpected end of query");
        };
        let start = self.here();
        self.pos += 1;
        Ok(match tok {
            Tok::Dot => Ast::Identity,
            Tok::DotDot => Ast::Recurse,
            Tok::Field(name) => Ast::Field(name, None),
            Tok::DeepField(name) => deep_field(name),
            Tok::Num(n) => Ast::Num(n),
            Tok::Int(i) => Ast::Int(i),
            Tok::Date(d) => Ast::Str(d),
            Tok::Str(parts) => string(parts, self.end)?,
            Tok::Var(v) => Ast::Var(v),
            Tok::Op("(") => {
                let e = self.pipe()?;
                self.expect_op(")")?;
                e
            }
            Tok::Op("[") => {
                if self.eat_op("]") {
                    Ast::Array(None)
                } else {
                    let e = self.pipe()?;
                    self.expect_op("]")?;
                    Ast::Array(Some(b(e)))
                }
            }
            Tok::Op("{") => {
                let mut fields = Vec::new();
                if !self.eat_op("}") {
                    loop {
                        fields.push(self.object_field()?);
                        if self.eat_op("}") {
                            break;
                        }
                        if !self.eat_op(",") {
                            return self.err(format!("expected ',' or '}}'{}", self.found()));
                        }
                    }
                }
                Ast::Object(fields)
            }
            Tok::Format(name) => {
                check_call(&name, 0, start)?;
                Ast::Call(name, Vec::new())
            }
            Tok::Ident(id) => match id.as_str() {
                "if" => self.if_rest()?,
                "try" => {
                    let body = self.postfix(false)?;
                    let catch = if self.eat_kw("catch") {
                        Some(b(self.postfix(false)?))
                    } else {
                        None
                    };
                    Ast::Try(b(body), catch)
                }
                "reduce" => {
                    let src = self.postfix(false)?;
                    self.expect_kw("as")?;
                    let name = self.var_name()?;
                    self.expect_op("(")?;
                    let init = self.pipe()?;
                    self.expect_op(";")?;
                    let update = self.pipe()?;
                    self.expect_op(")")?;
                    Ast::Reduce(b(src), name, b(init), b(update))
                }
                "def" | "foreach" | "label" | "import" | "include" => {
                    return Err(QueryError::at(
                        start,
                        format!("'{id}' is not supported yet"),
                    ));
                }
                "then" | "elif" | "else" | "end" | "as" | "catch" | "and" | "or" => {
                    return Err(QueryError::at(start, format!("unexpected '{id}'")));
                }
                _ => {
                    let mut args = Vec::new();
                    if self.eat_op("(") {
                        loop {
                            args.push(self.pipe()?);
                            if self.eat_op(")") {
                                break;
                            }
                            self.expect_op(";")?;
                        }
                    }
                    check_call(&id, args.len(), start)?;
                    Ast::Call(id, args)
                }
            },
            t => {
                return Err(QueryError::at(
                    start,
                    format!("unexpected {}", describe(&t)),
                ));
            }
        })
    }

    /// `key: value` in an object, or a short form: `id` for `id: .id`, `$x`
    /// for `x: $x`.
    fn object_field(&mut self) -> Result<(Ast, Ast), QueryError> {
        let (key, short) = match self.peek().cloned() {
            Some(Tok::Ident(name)) => {
                self.pos += 1;
                (Ast::Str(name.clone()), Some(Ast::Field(name, None)))
            }
            Some(Tok::Str(parts)) => {
                self.pos += 1;
                let key = string(parts, self.end)?;
                (key.clone(), Some(Ast::Index(b(key))))
            }
            Some(Tok::Var(name)) => {
                self.pos += 1;
                return Ok((Ast::Str(name.clone()), Ast::Var(name)));
            }
            Some(Tok::Op("(")) => {
                self.pos += 1;
                let key = self.pipe()?;
                self.expect_op(")")?;
                (key, None)
            }
            _ => return self.err(format!("expected a key like id: .id{}", self.found())),
        };
        if let Some(value) = short
            && !self.is_op(":")
        {
            return Ok((key, value));
        }
        self.expect_op(":")?;
        // A ',' ends the value, so this is a pipe of terms without commas.
        let mut stages = vec![self.alt()?];
        while self.eat_op("|") {
            stages.push(self.alt()?);
        }
        let last = stages.pop().unwrap();
        let value = stages
            .into_iter()
            .rfold(last, |acc, s| Ast::Pipe(b(s), b(acc)));
        Ok((key, value))
    }

    fn if_rest(&mut self) -> Result<Ast, QueryError> {
        let mut branches = Vec::new();
        loop {
            let cond = self.pipe()?;
            self.expect_kw("then")?;
            let then = self.pipe()?;
            branches.push((cond, then));
            if !self.eat_kw("elif") {
                break;
            }
        }
        let otherwise = if self.eat_kw("else") {
            Some(b(self.pipe()?))
        } else {
            None
        };
        self.expect_kw("end")?;
        Ok(Ast::If(branches, otherwise))
    }
}

/// Rejects a call to a function that does not exist, as jq does at compile time.
fn check_call(name: &str, arity: usize, pos: usize) -> Result<(), QueryError> {
    if BUILTINS.contains(&(name, arity)) {
        return Ok(());
    }
    let others: Vec<String> = BUILTINS
        .iter()
        .filter(|(n, _)| *n == name)
        .map(|(n, a)| format!("{n}/{a}"))
        .collect();
    let mut msg = format!("{name}/{arity} is not defined");
    if !others.is_empty() {
        msg.push_str(&format!(" (did you mean {}?)", others.join(" or ")));
    }
    Err(QueryError::at(pos, msg))
}

fn pipe(a: Ast, b2: Ast) -> Ast {
    match a {
        Ast::Identity => b2,
        a => Ast::Pipe(b(a), b(b2)),
    }
}

fn deep_field(name: String) -> Ast {
    Ast::Pipe(
        b(Ast::Recurse),
        b(Ast::Try(b(Ast::Field(name, None)), None)),
    )
}

/// `x[i]`: right after a field, `[i]` picks the i-th of the entries with that
/// key; otherwise it indexes the result.
fn apply_index(acc: Ast, idx: Ast) -> Ast {
    match acc {
        Ast::Field(name, None) => Ast::Field(name, Some(b(idx))),
        Ast::Pipe(l, r) => match *r {
            Ast::Field(name, None) => Ast::Pipe(l, b(Ast::Field(name, Some(b(idx))))),
            Ast::Try(inner, None) if matches!(*inner, Ast::Field(_, None)) => {
                let Ast::Field(name, None) = *inner else {
                    unreachable!()
                };
                Ast::Pipe(l, b(Ast::Try(b(Ast::Field(name, Some(b(idx)))), None)))
            }
            r => Ast::Pipe(b(Ast::Pipe(l, b(r))), b(Ast::Index(b(idx)))),
        },
        acc => pipe(acc, Ast::Index(b(idx))),
    }
}

fn string(parts: Vec<StrPart>, end: usize) -> Result<Ast, QueryError> {
    let mut out = Vec::new();
    for p in parts {
        match p {
            StrPart::Lit(s) => out.push(InterpPart::Lit(s)),
            StrPart::Interp(toks) => {
                let mut p = Parser { toks, pos: 0, end };
                let e = p.pipe()?;
                p.expect_end()?;
                out.push(InterpPart::Expr(e));
            }
        }
    }
    Ok(match out.as_slice() {
        [] => Ast::Str(String::new()),
        [InterpPart::Lit(s)] => Ast::Str(s.clone()),
        _ => Ast::Interp(out),
    })
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Dot => "'.'".into(),
        Tok::DotDot => "'..'".into(),
        Tok::Field(f) => format!("'.{f}'"),
        Tok::DeepField(f) => format!("'..{f}'"),
        Tok::Ident(i) => format!("'{i}'"),
        Tok::Var(v) => format!("'${v}'"),
        Tok::Format(f) => format!("'{f}'"),
        Tok::Num(n) => format!("'{n}'"),
        Tok::Int(i) => format!("'{i}'"),
        Tok::Date(d) => format!("'{d}'"),
        Tok::Str(_) => "a string".into(),
        Tok::Op(o) => format!("'{o}'"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(name: &str) -> Ast {
        Ast::Field(name.into(), None)
    }

    #[test]
    fn path_chain() {
        assert_eq!(parse(".a.b").unwrap(), Ast::Pipe(b(f("a")), b(f("b"))));
        assert_eq!(
            parse(".a[1]").unwrap(),
            Ast::Field("a".into(), Some(b(Ast::Num(1.0))))
        );
        assert_eq!(
            parse(".a.[1]").unwrap(),
            Ast::Pipe(b(f("a")), b(Ast::Index(b(Ast::Num(1.0)))))
        );
        assert_eq!(parse(".[]").unwrap(), Ast::Iterate);
        assert_eq!(parse("").unwrap(), Ast::Identity);
    }

    #[test]
    fn precedence() {
        let ast = parse(".a | .b, .c // 1 + 2 * 3 == 7 and true").unwrap();
        let Ast::Pipe(_, rhs) = ast else { panic!() };
        let Ast::Comma(_, rhs) = *rhs else { panic!() };
        assert!(matches!(*rhs, Ast::Alt(..)));
    }

    #[test]
    fn control() {
        assert!(matches!(
            parse(".[] as $x | $x").unwrap(),
            Ast::As(_, ref n, _) if n == "x"
        ));
        assert!(matches!(
            parse("reduce .[] as $x (0; . + $x)").unwrap(),
            Ast::Reduce(..)
        ));
        assert!(matches!(
            parse("if . then 1 elif . then 2 else 3 end").unwrap(),
            Ast::If(ref v, Some(_)) if v.len() == 2
        ));
        assert!(matches!(
            parse("try error catch .").unwrap(),
            Ast::Try(_, Some(_))
        ));
    }

    #[test]
    fn errors() {
        assert!(
            parse(".a = 1")
                .unwrap_err()
                .message
                .contains("not supported")
        );
        assert_eq!(parse(".a )").unwrap_err().pos, Some(3));
        assert!(parse("(.a").is_err());
        assert!(parse("{a: 1").is_err());
        assert!(parse("{a: 1,}").is_err());
        assert!(parse("{(.a)}").is_err());
        let e = parse(". | @nosuch").unwrap_err();
        assert_eq!(e.message, "@nosuch/0 is not defined");
        assert_eq!(e.pos, Some(4));
    }

    #[test]
    fn objects() {
        let field = |k: &str, v: Ast| (Ast::Str(k.into()), v);
        assert_eq!(parse("{}").unwrap(), Ast::Object(vec![]));
        assert_eq!(
            parse("{id, n: .a | .b, if: 1, $x}").unwrap(),
            Ast::Object(vec![
                field("id", f("id")),
                field("n", Ast::Pipe(b(f("a")), b(f("b")))),
                field("if", Ast::Num(1.0)),
                field("x", Ast::Var("x".into())),
            ])
        );
    }

    #[test]
    fn unknown_functions() {
        let e = parse(".a | foo").unwrap_err();
        assert_eq!(e.message, "foo/0 is not defined");
        assert_eq!(e.pos, Some(5));
        // Also inside branches that would never run.
        assert!(parse("if true then . else fooo end").is_err());
        assert!(parse("\"\\(bar(1))\"").is_err());
        let e = parse("select(.a; .b)").unwrap_err();
        assert_eq!(
            e.message,
            "select/2 is not defined (did you mean select/1?)"
        );
        assert_eq!(e.pos, Some(0));
        assert!(parse("first, first(.a), range(1; 2)").is_ok());
    }
}
