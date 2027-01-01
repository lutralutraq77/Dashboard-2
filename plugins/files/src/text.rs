//! Bytes as text: what can be shown and edited, and what goes through JSON.

use serde::{Deserialize, Serialize};

/// How the lines of a text end.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ends {
    Unix,
    Windows,
    /// Both, or older ones. A text field in a browser would change them.
    Mixed,
}

impl Ends {
    pub fn of(text: &str) -> Self {
        let both = text.matches("\r\n").count();
        let (returns, lines) = (text.matches('\r').count(), text.matches('\n').count());
        match (returns, both) {
            (0, _) => Self::Unix,
            (returns, both) if returns == both && both == lines => Self::Windows,
            _ => Self::Mixed,
        }
    }

    /// Text from a page, which only has plain line ends.
    pub fn put(self, text: &str) -> String {
        match self {
            Self::Windows => text.replace("\r\n", "\n").replace('\n', "\r\n"),
            _ => text.into(),
        }
    }
}

/// The text in some bytes, or nothing if they are something else. With `cut`, the last letter may be
/// half there.
pub fn as_text(bytes: &[u8], cut: bool) -> Option<&str> {
    let good = |text: &str| !text.contains('\0');
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text).filter(|text| good(text)),
        Err(error) if cut && error.error_len().is_none() => {
            let text = std::str::from_utf8(&bytes[..error.valid_up_to()]).ok()?;
            Some(text).filter(|text| good(text))
        }
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_keep_their_ends() {
        assert_eq!(Ends::of("a\nb\n"), Ends::Unix);
        assert_eq!(Ends::of(""), Ends::Unix);
        assert_eq!(Ends::of("a\r\nb\r\n"), Ends::Windows);
        for mixed in ["a\r\nb\n", "a\rb", "a\r\r\n", "a\r\nb\r"] {
            assert_eq!(Ends::of(mixed), Ends::Mixed, "{mixed:?}");
        }
        assert_eq!(Ends::Windows.put("a\nb"), "a\r\nb");
        assert_eq!(Ends::Unix.put("a\nb"), "a\nb");
    }

    #[test]
    fn text_is_told_from_the_rest() {
        assert_eq!(as_text("Grüße".as_bytes(), false), Some("Grüße"));
        let half = &"Grüß".as_bytes()[..5];
        assert_eq!(as_text(half, true), Some("Grü"));
        assert_eq!(as_text(half, false), None);
        assert_eq!(as_text(b"a\0b", false), None);
        assert_eq!(as_text(b"a\0b\xc3", true), None);
        assert_eq!(as_text(b"\xff\xfeab", true), None);
        assert_eq!(as_text(b"", false), Some(""));
    }
}
