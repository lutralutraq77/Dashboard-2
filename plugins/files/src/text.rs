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

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(bytes: &[u8]) -> String {
    let mut text = Vec::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let get = |at: usize| u32::from(three.get(at).copied().unwrap_or(0));
        let value = get(0) << 16 | get(1) << 8 | get(2);
        for n in 0..4 {
            text.push(match n <= three.len() {
                true => LETTERS[(value >> (18 - 6 * n) & 63) as usize],
                false => b'=',
            });
        }
    }
    String::from_utf8(text).unwrap_or_default()
}

const fn numbers() -> [u8; 256] {
    let mut all = [255; 256];
    let mut n = 0;
    while n < 64 {
        all[LETTERS[n] as usize] = n as u8;
        n += 1;
    }
    all
}

pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    const NUMBERS: [u8; 256] = numbers();
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let short = text.bytes().rev().take(2).filter(|b| *b == b'=').count();
    let letters = &text.as_bytes()[..text.len() - short];
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    for four in letters.chunks(4) {
        let mut value = 0;
        for n in 0..4 {
            let number = four.get(n).map_or(0, |letter| NUMBERS[*letter as usize]);
            if number > 63 {
                return None;
            }
            value = value << 6 | u32::from(number);
        }
        bytes.extend(&value.to_be_bytes()[1..four.len()]);
    }
    Some(bytes)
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

    #[test]
    fn bytes_go_through_and_come_back() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xfb, 0xff, 0xfe]), "+//+");
        let all: Vec<u8> = (0..=255).collect();
        for n in [0, 1, 2, 3, 254, 255, 256] {
            assert_eq!(from_base64(&base64(&all[..n])).unwrap(), &all[..n]);
        }
        for bad in ["Z", "Zg=", "Zg-=", "Z===", "====", "Zg==Zg=="] {
            assert_eq!(from_base64(bad), None, "{bad}");
        }
    }
}
