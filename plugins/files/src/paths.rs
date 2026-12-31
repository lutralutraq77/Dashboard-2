//! Names and paths as text. Linux allows any bytes in a name, JSON only allows text. So a byte that is
//! not text becomes a letter from a part of Unicode that nobody uses, and comes back as that byte.

use std::{
    ffi::{OsStr, OsString},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Component, Path, PathBuf},
};

use plugin_kit::Refusal;

/// The letter for byte 0. The other 255 come behind it.
const FIRST: u32 = 0x10_FE00;

fn letter(byte: u8) -> char {
    char::from_u32(FIRST + u32::from(byte)).unwrap_or('?')
}

fn byte(letter: char) -> Option<u8> {
    u8::try_from(u32::from(letter).checked_sub(FIRST)?).ok()
}

pub fn to_text(name: &OsStr) -> String {
    let mut text = String::new();
    for chunk in name.as_bytes().utf8_chunks() {
        for c in chunk.valid().chars() {
            match byte(c) {
                // One of our own letters in a name would come back as something else
                Some(_) => {
                    let mut buffer = [0; 4];
                    text.extend(c.encode_utf8(&mut buffer).bytes().map(letter));
                }
                None => text.push(c),
            }
        }
        text.extend(chunk.invalid().iter().map(|b| letter(*b)));
    }
    text
}

pub fn from_text(text: &str) -> OsString {
    let mut bytes = Vec::with_capacity(text.len());
    for c in text.chars() {
        match byte(c) {
            Some(b) => bytes.push(b),
            None => bytes.extend(c.encode_utf8(&mut [0; 4]).bytes()),
        }
    }
    OsString::from_vec(bytes)
}

/// For serde: a path that may not be text.
pub mod as_text {
    use super::{Path, PathBuf, from_text, to_text};
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(path: &Path, out: S) -> Result<S::Ok, S::Error> {
        out.serialize_str(&to_text(path.as_os_str()))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<PathBuf, D::Error> {
        Ok(from_text(&String::deserialize(from)?).into())
    }
}

/// The same for one that can be missing.
pub mod as_text_if {
    use super::{PathBuf, from_text, to_text};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(path: &Option<PathBuf>, out: S) -> Result<S::Ok, S::Error> {
        path.as_ref().map(|p| to_text(p.as_os_str())).serialize(out)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<PathBuf>, D::Error> {
        let text = Option::<String>::deserialize(from)?;
        Ok(text.map(|text| from_text(&text).into()))
    }
}

/// A name for people and logs, on one line.
pub fn shown(name: &OsStr) -> String {
    let odd = |c: char| c.is_control() || byte(c).is_some();
    to_text(name)
        .chars()
        .map(|c| if odd(c) { '\u{FFFD}' } else { c })
        .collect()
}

pub fn name_of(path: &Path) -> &OsStr {
    path.file_name().unwrap_or(OsStr::new("/"))
}

/// A path for people: `~` instead of their home folder.
pub fn say(home: &Path, path: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(below) if below.as_os_str().is_empty() => "~".into(),
        Ok(below) => format!("~/{}", shown(below.as_os_str())),
        Err(_) => shown(path.as_os_str()),
    }
}

/// A whole path from text. `~` is the home folder.
pub fn read(home: &Path, text: &str) -> Result<PathBuf, Refusal> {
    let path = match text.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with('/') => home.join(from_text(rest.trim_start_matches('/'))),
        _ => PathBuf::from(from_text(text)),
    };
    let up = path.components().any(|part| part == Component::ParentDir);
    if !path.is_absolute() || up || path.as_os_str().as_bytes().contains(&0) {
        return Err(Refusal::new("That is not a whole path.")
            .field("path")
            .hint("Begin with / or ~, and leave out .."));
    }
    // Without double slashes and a slash at the end
    Ok(path.components().collect())
}

/// A name for something new.
pub fn new_name(text: &str) -> Result<OsString, Refusal> {
    let wrong = |words: &str| Err(Refusal::new(words).field("name"));
    let name = from_text(text);
    let bytes = name.as_bytes();
    if text.trim().is_empty() {
        wrong("Give it a name.")
    } else if bytes.contains(&b'/') || bytes.contains(&0) || text == "." || text == ".." {
        wrong("A name cannot have a slash in it, or be only dots.")
    } else if bytes.len() > 255 {
        wrong("That name is too long.")
    } else {
        Ok(name)
    }
}

/// A path in which some bytes are written as a mark with their number behind it, such as `%20`. A mark
/// without a number is only itself.
pub fn decoded(text: &str, mark: u8, digits: usize, base: u32) -> PathBuf {
    let mut parts = text.as_bytes().split(|byte| *byte == mark);
    let mut out = parts.next().unwrap_or_default().to_vec();
    for part in parts {
        let number = part.get(..digits).and_then(|n| std::str::from_utf8(n).ok());
        match number.and_then(|n| u8::from_str_radix(n, base).ok()) {
            Some(byte) => {
                out.push(byte);
                out.extend(&part[digits..]);
            }
            None => {
                out.push(mark);
                out.extend(part);
            }
        }
    }
    OsString::from_vec(out).into()
}

/// The same name with a number, such as `a (2).txt`. A name of 255 bytes loses its end for that.
pub fn numbered(name: &OsStr, n: u32) -> OsString {
    let bytes = name.as_bytes();
    let dot = bytes.iter().rposition(|b| *b == b'.');
    let (stem, end) = bytes.split_at(dot.filter(|at| *at > 0).unwrap_or(bytes.len()));
    let number = format!(" ({n})");
    // An "ending" can be as long as the name itself, and then there is no room for anything else
    let end = if end.len() > 100 { &[] } else { end };
    let mut room = (255 - number.len() - end.len()).min(stem.len());
    // Not in the middle of a letter
    while room > 0 && stem.get(room).is_some_and(|b| b & 0xC0 == 0x80) {
        room -= 1;
    }
    OsString::from_vec([&stem[..room], number.as_bytes(), end].concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_comes_back_as_it_was() {
        let own = format!("a{}b", letter(7));
        for name in [
            b"plain.txt".as_slice(),
            "Grüße 🌧".as_bytes(),
            b"two\nlines",
            b"caf\xe9",
            b"\xff\xfe\xc3",
            own.as_bytes(),
        ] {
            let name = OsStr::from_bytes(name);
            assert_eq!(from_text(&to_text(name)), name);
        }
        assert_eq!(to_text(OsStr::new("Grüße")), "Grüße");
        assert_ne!(
            to_text(OsStr::from_bytes(b"\xe9")),
            to_text(OsStr::from_bytes(b"\xe8"))
        );
        assert_eq!(shown(OsStr::from_bytes(b"a\nb\xe9")), "a\u{FFFD}b\u{FFFD}");
    }

    #[test]
    fn paths_are_whole_and_never_lead_up() {
        let home = Path::new("/home/alex");
        let good = |text: &str| read(home, text).unwrap();
        assert_eq!(good("~"), home);
        assert_eq!(good("~/a b"), Path::new("/home/alex/a b"));
        assert_eq!(good("~//a"), Path::new("/home/alex/a"));
        assert_eq!(good("/etc//x/"), Path::new("/etc/x"));
        assert_eq!(good("/etc//x/").as_os_str(), "/etc/x");
        for bad in ["", "a", "~sam/x", "../a", "~/../sam", "/a/../b", "/a\0b"] {
            assert!(read(home, bad).is_err(), "{bad:?}");
        }
        assert_eq!(say(home, Path::new("/home/alex/a")), "~/a");
        assert_eq!(say(home, home), "~");
        assert_eq!(say(home, Path::new("/home/alexa")), "/home/alexa");
        assert_eq!(name_of(Path::new("/")), "/");
    }

    #[test]
    fn names_for_something_new() {
        for good in ["a", ".hidden", "a b", "...", &"a".repeat(255)] {
            assert!(new_name(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "  ",
            ".",
            "..",
            "a/b",
            "a\0",
            &"a".repeat(256),
            &"ä".repeat(128),
        ] {
            assert!(new_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let two = |name: &str| numbered(OsStr::new(name), 2).into_string().unwrap();
        assert_eq!(two("a.txt"), "a (2).txt");
        assert_eq!(two("a"), "a (2)");
        assert_eq!(two(".bashrc"), ".bashrc (2)");
        assert_eq!(two("a.tar.gz"), "a.tar (2).gz");
        let long = two(&format!("{}.txt", "ä".repeat(125)));
        assert!(long.len() <= 255 && long.ends_with("ä (2).txt"), "{long}");
        // As much of the name as there is room for
        assert_eq!(two(&format!("{}.txt", "x".repeat(251))).len(), 255);
        let odd = two(&format!("a.{}", "b".repeat(253)));
        assert_eq!(odd, "a (2)");
    }

    #[test]
    fn numbers_in_a_path_become_bytes() {
        let decoded = |text: &str| decoded(text, b'%', 2, 16);
        for (text, path) in [
            ("", ""),
            ("/a/b", "/a/b"),
            ("%2Fa%20b%25", "/a b%"),
            ("a%2", "a%2"),
            ("a%zz%", "a%zz%"),
            ("%%41", "%A"),
            ("100%ä", "100%ä"),
        ] {
            assert_eq!(decoded(text), Path::new(path), "{text}");
        }
        assert_eq!(decoded("%FF").as_os_str().as_bytes(), [0xFF]);
    }
}
