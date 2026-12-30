//! Tokenizer for the query language.

use super::QueryError;
use super::value::{Val, parse_int};

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    /// `.`
    Dot,
    /// `..`
    DotDot,
    /// `.foo` or `."foo"`
    Field(String),
    /// `..foo` or `.."foo"`
    DeepField(String),
    Ident(String),
    /// `$name`
    Var(String),
    /// `@name`, with the `@`
    Format(String),
    Num(f64),
    /// An integer that `f64` cannot hold exactly.
    Int(i128),
    /// `1936.1.1`: kept as text.
    Date(String),
    Str(Vec<StrPart>),
    Op(&'static str),
}

#[derive(Debug, Clone, PartialEq)]
pub enum StrPart {
    Lit(String),
    /// `\( ... )`: the tokens inside the parentheses.
    Interp(Vec<(Tok, usize)>),
}

const OPS: &[&str] = &[
    "//=", "|=", "+=", "-=", "*=", "/=", "%=", "//", "==", "!=", "<=", ">=", "|", ",", "<", ">",
    "+", "-", "*", "/", "%", "(", ")", "[", "]", "{", "}", ";", "?", "=", ":",
];

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_field_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

pub fn tokenize(src: &str) -> Result<Vec<(Tok, usize)>, QueryError> {
    let mut lx = Lexer {
        src,
        bytes: src.as_bytes(),
        pos: 0,
    };
    let toks = lx.run(false)?;
    Ok(toks)
}

struct Lexer<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl Lexer<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn err<T>(&self, pos: usize, msg: impl Into<String>) -> Result<T, QueryError> {
        Err(QueryError::at(pos, msg))
    }

    /// Lexes until the end of input, or (with `in_interp`) until the `)` that
    /// closes a string interpolation, which is consumed.
    fn run(&mut self, in_interp: bool) -> Result<Vec<(Tok, usize)>, QueryError> {
        let mut out = Vec::new();
        let mut depth = 0usize;
        loop {
            self.skip_space();
            let start = self.pos;
            let Some(c) = self.peek() else {
                if in_interp {
                    return self.err(start, "unterminated string interpolation");
                }
                return Ok(out);
            };
            let tok = match c {
                b'.' => self.dot()?,
                b'"' => {
                    self.pos += 1;
                    Tok::Str(self.string(start)?)
                }
                b'$' => {
                    self.pos += 1;
                    let name = self.ident();
                    if name.is_empty() {
                        return self.err(start, "expected a variable name after '$'");
                    }
                    Tok::Var(name)
                }
                b'@' => {
                    self.pos += 1;
                    let name = self.ident();
                    if name.is_empty() {
                        return self.err(start, "expected a format name after '@'");
                    }
                    Tok::Format(format!("@{name}"))
                }
                b'0'..=b'9' => self.number(),
                c if is_ident_start(c) => Tok::Ident(self.ident()),
                _ => {
                    let rest = &self.src[self.pos..];
                    match OPS.iter().find(|op| rest.starts_with(**op)) {
                        Some(op) => {
                            self.pos += op.len();
                            match *op {
                                "(" => depth += 1,
                                ")" if in_interp && depth == 0 => return Ok(out),
                                ")" => depth = depth.saturating_sub(1),
                                _ => {}
                            }
                            Tok::Op(op)
                        }
                        None => {
                            let ch = rest.chars().next().unwrap();
                            return self.err(start, format!("unexpected character '{ch}'"));
                        }
                    }
                }
            };
            out.push((tok, start));
        }
    }

    fn skip_space(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_ascii_whitespace() {
                self.pos += 1;
            } else if c == b'#' {
                while let Some(c) = self.peek() {
                    if c == b'\n' {
                        break;
                    }
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
    }

    fn ident(&mut self) -> String {
        let start = self.pos;
        if self.peek().is_some_and(is_ident_start) {
            while self.peek().is_some_and(is_field_char) {
                self.pos += 1;
            }
        }
        self.src[start..self.pos].to_string()
    }

    fn field_name(&mut self) -> Result<Option<String>, QueryError> {
        match self.peek() {
            Some(c) if is_field_char(c) => {
                let start = self.pos;
                while self.peek().is_some_and(is_field_char) {
                    self.pos += 1;
                }
                Ok(Some(self.src[start..self.pos].to_string()))
            }
            Some(b'"') => {
                let start = self.pos;
                self.pos += 1;
                let parts = self.string(start)?;
                match parts.as_slice() {
                    [] => Ok(Some(String::new())),
                    [StrPart::Lit(s)] => Ok(Some(s.clone())),
                    _ => self.err(start, "string interpolation is not allowed in a field name"),
                }
            }
            _ => Ok(None),
        }
    }

    fn dot(&mut self) -> Result<Tok, QueryError> {
        self.pos += 1;
        if self.peek() == Some(b'.') {
            self.pos += 1;
            return Ok(match self.field_name()? {
                Some(name) => Tok::DeepField(name),
                None => Tok::DotDot,
            });
        }
        Ok(match self.field_name()? {
            Some(name) => Tok::Field(name),
            None => Tok::Dot,
        })
    }

    fn digits(&mut self) -> usize {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        self.pos - start
    }

    fn number(&mut self) -> Tok {
        let start = self.pos;
        self.digits();
        let mut parts = 1;
        while self.peek() == Some(b'.') {
            let save = self.pos;
            self.pos += 1;
            if self.digits() == 0 && parts > 1 {
                self.pos = save;
                break;
            }
            parts += 1;
        }
        let text = &self.src[start..self.pos];
        if parts >= 3 {
            Tok::Date(text.to_string())
        } else if let Some(i) = parse_int(text)
            && matches!(Val::int(i), Val::Int(_))
        {
            Tok::Int(i)
        } else {
            Tok::Num(text.parse().unwrap_or(0.0))
        }
    }

    /// Lexes a string body; the opening quote at `start` is already consumed.
    fn string(&mut self, start: usize) -> Result<Vec<StrPart>, QueryError> {
        let mut parts = Vec::new();
        let mut lit = String::new();
        loop {
            let Some(c) = self.src[self.pos..].chars().next() else {
                return self.err(start, "unterminated string");
            };
            self.pos += c.len_utf8();
            match c {
                '"' => break,
                '\\' => {
                    let esc_pos = self.pos - 1;
                    let Some(e) = self.src[self.pos..].chars().next() else {
                        return self.err(start, "unterminated string");
                    };
                    self.pos += e.len_utf8();
                    match e {
                        'n' => lit.push('\n'),
                        't' => lit.push('\t'),
                        'r' => lit.push('\r'),
                        '"' => lit.push('"'),
                        '\\' => lit.push('\\'),
                        '/' => lit.push('/'),
                        '(' => {
                            if !lit.is_empty() {
                                parts.push(StrPart::Lit(std::mem::take(&mut lit)));
                            }
                            let toks = self.run(true)?;
                            parts.push(StrPart::Interp(toks));
                        }
                        _ => return self.err(esc_pos, format!("unknown escape '\\{e}'")),
                    }
                }
                c => lit.push(c),
            }
        }
        if !lit.is_empty() {
            parts.push(StrPart::Lit(lit));
        }
        Ok(parts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Tok> {
        tokenize(s).unwrap().into_iter().map(|(t, _)| t).collect()
    }

    #[test]
    fn paths() {
        assert_eq!(
            toks(r#". .a ..b .."c d" .. .35 ."x""#),
            vec![
                Tok::Dot,
                Tok::Field("a".into()),
                Tok::DeepField("b".into()),
                Tok::DeepField("c d".into()),
                Tok::DotDot,
                Tok::Field("35".into()),
                Tok::Field("x".into()),
            ]
        );
    }

    #[test]
    fn literals() {
        assert_eq!(
            toks("10 1.5 1936.1.1 1939.1.1.12 $x"),
            vec![
                Tok::Num(10.0),
                Tok::Num(1.5),
                Tok::Date("1936.1.1".into()),
                Tok::Date("1939.1.1.12".into()),
                Tok::Var("x".into()),
            ]
        );
    }

    #[test]
    fn interpolation() {
        let t = toks(r#""a\(.b | f(1))c""#);
        let Tok::Str(parts) = &t[0] else { panic!() };
        assert_eq!(parts.len(), 3);
        assert!(matches!(&parts[1], StrPart::Interp(v) if v.len() == 6));
    }

    #[test]
    fn errors_have_positions() {
        let e = tokenize("a ~ b").unwrap_err();
        assert_eq!(e.pos, Some(2));
        assert!(tokenize("\"abc").is_err());
    }
}
