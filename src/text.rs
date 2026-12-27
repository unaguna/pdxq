//! The string type of the syntax tree.

use std::borrow::Borrow;
use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::{Deref, Range};
use std::sync::{Arc, LazyLock};

/// An immutable string that can be a part of a larger one.
///
/// The parser makes one string per token and per piece of layout, most of
/// them a few bytes long.  As parts of the source text they need no memory
/// of their own.  Each `Text` keeps the text it is a part of alive, so it
/// can be moved to another document freely.
///
/// It is used like a `&str`; to change it, assign a new one made from a
/// `&str` or a `String`.
#[derive(Clone)]
pub struct Text {
    whole: Arc<String>,
    start: u32,
    end: u32,
}

// Files have millions of entries, and each holds several `Option<Text>`.
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Option<Text>>() == 16 && size_of::<crate::cst::Entry>() <= 168);

impl Text {
    /// The longest string that a `Text` can hold, in bytes.
    pub const MAX_LEN: usize = u32::MAX as usize;

    pub fn new() -> Text {
        static EMPTY: LazyLock<Arc<String>> = LazyLock::new(Arc::default);
        Text {
            whole: EMPTY.clone(),
            start: 0,
            end: 0,
        }
    }

    pub fn as_str(&self) -> &str {
        &self.whole[self.start as usize..self.end as usize]
    }

    /// The part of this text at `range` (in bytes), without copying it.
    ///
    /// # Panics
    ///
    /// Like slicing a `str`: when the range is out of bounds or splits a
    /// character.
    pub fn slice(&self, range: Range<usize>) -> Text {
        // Checks the range, so that it fits into `u32` below.
        let _ = &self.as_str()[range.clone()];
        Text {
            whole: self.whole.clone(),
            start: self.start + range.start as u32,
            end: self.start + range.end as u32,
        }
    }
}

impl From<String> for Text {
    /// # Panics
    ///
    /// When the string is longer than [`Text::MAX_LEN`].
    fn from(s: String) -> Text {
        if s.is_empty() {
            return Text::new();
        }
        let end = u32::try_from(s.len()).expect("text is longer than 4 GiB");
        Text {
            whole: Arc::new(s),
            start: 0,
            end,
        }
    }
}

impl From<&str> for Text {
    fn from(s: &str) -> Text {
        s.to_owned().into()
    }
}

impl Default for Text {
    fn default() -> Text {
        Text::new()
    }
}

impl Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl Borrow<str> for Text {
    fn borrow(&self) -> &str {
        self
    }
}

impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        self
    }
}

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.as_str(), f)
    }
}

impl PartialEq for Text {
    fn eq(&self, other: &Text) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for Text {}

impl PartialEq<str> for Text {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for Text {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<String> for Text {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other
    }
}

impl PartialOrd for Text {
    fn partial_cmp(&self, other: &Text) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Text {
    fn cmp(&self, other: &Text) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl Hash for Text {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices() {
        let t = Text::from("añb = c");
        let part = t.slice(1..6);
        assert_eq!(part, "ñb =");
        // Ranges are relative to the part.
        assert_eq!(part.slice(2..3), "b");
        assert_eq!(part.slice(5..5), "");
        assert!(Arc::ptr_eq(&t.whole, &part.slice(2..3).whole));
        assert_eq!(part.slice(2..3), Text::from("b"));
        assert_eq!(Text::new(), Text::from(""));
    }

    #[test]
    #[should_panic]
    fn slices_stay_inside_the_part() {
        Text::from("abc").slice(0..1).slice(0..2);
    }
}
