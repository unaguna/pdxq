//! The query language: a jq-like language that works directly on PDX script.
//!
//! Entries (`key op value`) flow through a query.  `.focus` gives every
//! `focus` entry of a block (duplicate keys included, in order), and an entry
//! is used as its value in comparisons and arithmetic, while `key`, `op`,
//! `line` and similar functions read the entry itself.

mod eval;
mod lexer;
mod loc_table;
pub mod output;
mod parser;
pub mod value;

pub use eval::{Env, RunError};
pub use loc_table::LocTable;
pub use value::{Doc, Node, Val};

use std::fmt;
use std::rc::Rc;

/// A syntax error in a query, with its byte position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryError {
    pub message: String,
    pub pos: Option<usize>,
}

impl QueryError {
    pub(crate) fn at(pos: usize, message: impl Into<String>) -> QueryError {
        QueryError {
            message: message.into(),
            pos: Some(pos),
        }
    }

    /// The message with the query and a caret under the error position.
    pub fn render(&self, query: &str) -> String {
        let Some(pos) = self.pos else {
            return self.message.clone();
        };
        let pos = pos.min(query.len());
        let line_start = query[..pos].rfind('\n').map_or(0, |i| i + 1);
        let line_end = query[pos..].find('\n').map_or(query.len(), |i| pos + i);
        let col = query[line_start..pos].chars().count();
        format!(
            "{}\n    {}\n    {}^",
            self.message,
            &query[line_start..line_end],
            " ".repeat(col)
        )
    }
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.pos {
            Some(p) => write!(f, "{} (at position {})", self.message, p),
            None => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for QueryError {}

/// A compiled query.
#[derive(Debug, Clone)]
pub struct Query {
    ast: parser::Ast,
}

impl Query {
    pub fn parse(src: &str) -> Result<Query, QueryError> {
        Ok(Query {
            ast: parser::parse(src)?,
        })
    }

    /// Runs the query on one input and returns all its outputs.
    pub fn run(&self, input: &Val, env: &Env) -> Result<Vec<Val>, RunError> {
        eval::run(&self.ast, input, env)
    }
}

/// Wraps a parsed file as a query input.
///
/// In localisation files, the texts are what the game shows: `\"` becomes
/// `"`.
pub fn input_of(parsed: crate::Parsed, path: Option<String>) -> Val {
    let mut document = parsed.document;
    if document.format == crate::cst::Format::Localisation {
        crate::loc::unescape_document(&mut document);
    }
    Val::Node(Node::root(Rc::new(Doc {
        document,
        source: parsed.source,
        path,
        lines: Default::default(),
    })))
}

#[cfg(test)]
mod tests;
