//! pdxq: tools for Clausewitz / PDX script files (the format of Hearts of
//! Iron IV and other Paradox games).
//!
//! The parser builds a lossless concrete syntax tree ([`cst`]) that keeps
//! comments and layout, so a file can be converted to JSON ([`json`]),
//! edited, and written back ([`writer`]) without disturbing the rest of it.

pub mod cst;
pub mod json;
pub mod loc;
pub mod parser;
pub mod query;
mod text;
pub mod writer;

pub use parser::{ParseError, Parsed, Warning, parse_bytes, parse_str};
pub use writer::{EncodeError, write_bytes, write_document};

/// Parses a file in the syntax its name suggests: localisation for `.yml`
/// and `.yaml`, PDX script otherwise.  Without a name (stdin), localisation
/// is chosen when the text starts with a language header like `l_english:`.
pub fn parse_file(bytes: &[u8], path: Option<&std::path::Path>) -> Result<Parsed, ParseError> {
    let is_loc = match path {
        Some(p) => loc::is_localisation_path(p),
        None => loc::looks_like_localisation(&String::from_utf8_lossy(bytes)),
    };
    if is_loc {
        Ok(loc::parse_bytes(bytes))
    } else {
        parse_bytes(bytes)
    }
}
