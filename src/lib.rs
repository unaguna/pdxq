//! pdxq: tools for Clausewitz / PDX script files (the format of Hearts of
//! Iron IV and other Paradox games).
//!
//! The parser builds a lossless concrete syntax tree ([`cst`]) that keeps
//! comments and layout, so a file can be converted to JSON ([`json`]),
//! edited, and written back ([`writer`]) without disturbing the rest of it.

pub mod cst;
pub mod json;
pub mod parser;
pub mod query;
pub mod writer;

pub use parser::{ParseError, Parsed, Warning, parse_bytes, parse_str};
pub use writer::{EncodeError, write_bytes, write_document};
