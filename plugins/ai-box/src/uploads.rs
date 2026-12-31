//! Files that a person puts in a message: a picture, a PDF, a text. The page sends them in parts,
//! because a request has at most a million bytes. They wait here, in memory only, until the message
//! is sent, and then go to Claude inside the message. Nothing is written into the project.

use plugin_kit::Refusal;
use serde_json::{Value, json};

use crate::settings::{
    LARGEST_FILE, LARGEST_PICTURE, LARGEST_TEXT, MOST_AT_ONCE, MOST_FILES, MOST_WAITING,
};

pub struct Upload {
    id: String,
    name: String,
    bytes: Vec<u8>,
}

/// What Claude can look at.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Picture(&'static str),
    Pdf,
    Text,
}

/// What a file is, by what is in it and not by its name.
fn kind(bytes: &[u8]) -> Option<Kind> {
    let is = |start: &[u8]| bytes.starts_with(start);
    match () {
        () if is(b"\x89PNG\r\n\x1a\n") => Some(Kind::Picture("image/png")),
        () if is(b"\xff\xd8\xff") => Some(Kind::Picture("image/jpeg")),
        () if is(b"GIF8") => Some(Kind::Picture("image/gif")),
        () if is(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => Some(Kind::Picture("image/webp")),
        () if is(b"%PDF-") => Some(Kind::Pdf),
        () if bytes.contains(&0) => None,
        () => Some(Kind::Text),
    }
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let pairs = text.as_bytes().chunks(2);
    pairs
        .map(|pair| Some(digit(pair[0])? << 4 | digit(*pair.get(1)?)?))
        .collect()
}

pub fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let byte = |n: usize| u32::from(three.get(n).copied().unwrap_or_default());
        let all = byte(0) << 16 | byte(1) << 8 | byte(2);
        for n in 0..4 {
            let letter = LETTERS[(all >> (18 - 6 * n) & 63) as usize];
            text.push(if n > three.len() { '=' } else { letter.into() });
        }
    }
    text
}

fn gone() -> Refusal {
    Refusal::new("That file is not here any more.")
        .field("files")
        .hint("Attach it again.")
}

impl Upload {
    fn too_large(&self) -> Option<String> {
        let (most, what) = match kind(&self.bytes) {
            Some(Kind::Picture(_)) => (LARGEST_PICTURE, "A picture"),
            Some(Kind::Text) => (LARGEST_TEXT, "A text"),
            _ => (LARGEST_FILE, "A file"),
        };
        let words = format!("{what} can have {} MB at most.", most / 1024 / 1024);
        (self.bytes.len() > most).then_some(words)
    }

    /// The part of a message that holds this file.
    fn block(&self) -> Value {
        let source = |kind: &str| json!({ "type": "base64", "media_type": kind, "data": base64(&self.bytes) });
        match kind(&self.bytes) {
            Some(Kind::Picture(kind)) => json!({ "type": "image", "source": source(kind) }),
            Some(Kind::Pdf) => {
                json!({ "type": "document", "title": self.name, "source": source("application/pdf") })
            }
            _ => json!({ "type": "document", "title": self.name, "source": { "type": "text",
                "media_type": "text/plain", "data": String::from_utf8_lossy(&self.bytes) } }),
        }
    }
}

/// The files that wait for their message.
#[derive(Default)]
pub struct Uploads {
    all: Vec<Upload>,
    /// Every file gets a number of its own.
    last: u64,
}

impl Uploads {
    /// Takes one part of a file. Without an id it is the first one, and the answer has the id.
    pub fn add(&mut self, id: &str, name: &str, at: u64, data: &str) -> Result<Value, Refusal> {
        let part = from_hex(data)
            .ok_or_else(|| Refusal::new("That part of the file is broken.").field("data"))?;
        let mut file = match id {
            "" => {
                self.last += 1;
                Upload {
                    id: format!("f{}", self.last),
                    name: crate::chat::line(name, 100),
                    bytes: Vec::new(),
                }
            }
            id => {
                let place = self.all.iter().position(|file| file.id == id);
                self.all.remove(place.ok_or_else(gone)?)
            }
        };
        if at != file.bytes.len() as u64 {
            return Err(Refusal::new("That part does not follow the one before.").field("at"));
        }
        file.bytes.extend(part);
        // A file that is refused does not go back on the list
        if kind(&file.bytes).is_none() {
            return Err(Refusal::new(format!(
                "Claude can only be shown pictures, PDFs and texts, and {} is none of them.",
                file.name
            ))
            .field("data")
            .hint("Put it in the project's folder, and tell Claude its name."));
        }
        if let Some(words) = file.too_large() {
            return Err(Refusal::new(words)
                .field("data")
                .hint("Put it in the project's folder, and tell Claude its name."));
        }
        let answer = json!({ "file": file.id, "size": file.bytes.len() });
        self.all.push(file);
        // What nobody sent goes, the oldest first
        while self.size() > MOST_WAITING {
            self.all.remove(0);
        }
        Ok(answer)
    }

    fn size(&self) -> usize {
        self.all.iter().map(|file| file.bytes.len()).sum()
    }

    pub fn forget(&mut self, id: &str) {
        self.all.retain(|file| file.id != id);
    }

    /// Takes the files of a message out, all of them or none.
    pub fn take(&mut self, ids: &[String]) -> Result<Vec<Upload>, Refusal> {
        if ids.len() > MOST_FILES {
            let words = format!("A message can have {MOST_FILES} files at most.");
            return Err(Refusal::new(words).field("files"));
        }
        let is_it = |file: &Upload| ids.contains(&file.id);
        let found: Vec<usize> = (0..self.all.len())
            .filter(|n| is_it(&self.all[*n]))
            .collect();
        if found.len() != ids.len() {
            return Err(gone());
        }
        let size: usize = found.iter().map(|n| self.all[*n].bytes.len()).sum();
        if size > MOST_AT_ONCE {
            let words = format!(
                "The files of a message can have {} MB together.",
                MOST_AT_ONCE / 1024 / 1024
            );
            return Err(Refusal::new(words).field("files"));
        }
        let (its, others) = std::mem::take(&mut self.all).into_iter().partition(is_it);
        self.all = others;
        Ok(its)
    }
}

pub fn blocks(files: &[Upload]) -> Vec<Value> {
    files.iter().map(Upload::block).collect()
}

pub fn names(files: &[Upload]) -> Vec<String> {
    files.iter().map(|file| file.name.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0";

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn add(uploads: &mut Uploads, name: &str, bytes: &[u8]) -> String {
        let answer = uploads.add("", name, 0, &hex(bytes)).unwrap();
        answer["file"].as_str().unwrap().into()
    }

    #[test]
    fn bytes_become_letters() {
        for (bytes, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (&[0xfb, 0xff, 0xfe], "+//+"),
        ] {
            assert_eq!(base64(bytes), text);
        }
        assert_eq!(from_hex("00fF7a"), Some(vec![0, 255, 0x7a]));
        assert_eq!((from_hex("0"), from_hex("zz")), (None, None));
    }

    #[test]
    fn a_file_is_what_is_in_it() {
        for (bytes, is) in [
            (PNG, Some(Kind::Picture("image/png"))),
            (b"\xff\xd8\xff\xe0\0", Some(Kind::Picture("image/jpeg"))),
            (b"GIF89a\0", Some(Kind::Picture("image/gif"))),
            (b"RIFF\0\0\0\0WEBPVP8", Some(Kind::Picture("image/webp"))),
            (b"RIFF\0\0\0\0WAVE", None),
            (b"%PDF-1.7\0", Some(Kind::Pdf)),
            (b"PK\x03\x04\0", None),
            (b"caf\xe9", Some(Kind::Text)),
            (b"", Some(Kind::Text)),
        ] {
            assert_eq!(kind(bytes), is, "{bytes:?}");
        }
    }

    #[test]
    fn parts_follow_each_other_and_become_a_message() {
        let mut uploads = Uploads::default();
        let id = add(&mut uploads, "a\n.log", b"one ");
        let refused = uploads.add("f9", "", 0, "00").unwrap_err();
        assert_eq!(refused.error, "That file is not here any more.");
        let answer = uploads.add(&id, "", 4, &hex(b"two")).unwrap();
        assert_eq!(answer, json!({ "file": id, "size": 7 }));
        let picture = add(&mut uploads, "b.png", PNG);
        let pdf = add(&mut uploads, "c.pdf", b"%PDF-");
        let other = add(&mut uploads, "d", b"x");
        assert!(uploads.take(&[id.clone(), "f9".into()]).is_err());
        let files = uploads.take(&[id.clone(), picture, pdf]).unwrap();
        assert_eq!(names(&files), ["a .log", "b.png", "c.pdf"]);
        assert_eq!(
            blocks(&files),
            [
                json!({ "type": "document", "title": "a .log",
                    "source": { "type": "text", "media_type": "text/plain", "data": "one two" } }),
                json!({ "type": "image",
                    "source": { "type": "base64", "media_type": "image/png", "data": base64(PNG) } }),
                json!({ "type": "document", "title": "c.pdf",
                    "source": { "type": "base64", "media_type": "application/pdf", "data": "JVBERi0=" } }),
            ]
        );
        assert!(uploads.take(&[id]).is_err());
        uploads.forget(&other);
        assert_eq!(uploads.size(), 0);
    }

    #[test]
    fn a_part_in_the_wrong_place_ends_the_file() {
        let mut uploads = Uploads::default();
        let id = add(&mut uploads, "a", b"one");
        assert!(uploads.add(&id, "", 2, "00").is_err());
        assert!(uploads.add("", "a", 0, "0").is_err());
        assert_eq!(uploads.size(), 0);
    }

    #[test]
    fn what_claude_cannot_look_at_is_refused_with_a_way_out() {
        let mut uploads = Uploads::default();
        let refused = uploads.add("", "a.docx", 0, &hex(b"PK\0")).unwrap_err();
        assert!(refused.error.contains("a.docx is none of them"));
        assert!(refused.hint.unwrap().contains("project's folder"));
        assert_eq!(uploads.size(), 0);
    }

    #[test]
    fn files_have_a_largest_size() {
        let sized = |start: &[u8], size: usize| {
            let mut bytes = start.to_vec();
            bytes.resize(size, b'a');
            Upload {
                id: "f1".into(),
                name: "a".into(),
                bytes,
            }
        };
        for (start, most, words) in [
            (PNG, LARGEST_PICTURE, "A picture can have 5 MB at most."),
            (b"", LARGEST_TEXT, "A text can have 1 MB at most."),
            (b"%PDF-", LARGEST_FILE, "A file can have 10 MB at most."),
        ] {
            assert_eq!(sized(start, most).too_large(), None);
            assert_eq!(sized(start, most + 1).too_large().as_deref(), Some(words));
        }
        let mut uploads = Uploads::default();
        uploads.all.push(sized(b"", LARGEST_TEXT));
        assert!(uploads.add("f1", "", LARGEST_TEXT as u64, "61").is_err());
        assert_eq!(uploads.size(), 0);
    }

    #[test]
    fn many_files_do_not_fill_the_memory() {
        let pdf = |n: usize, size: usize| {
            let mut bytes = b"%PDF-".to_vec();
            bytes.resize(size, b'a');
            Upload {
                id: format!("p{n}"),
                name: "a".into(),
                bytes,
            }
        };
        let mut uploads = Uploads {
            all: (0..6).map(|n| pdf(n, LARGEST_FILE)).collect(),
            last: 0,
        };
        let ids = |n: usize| (0..n).map(|n| format!("p{n}")).collect::<Vec<_>>();
        assert_eq!(uploads.size(), MOST_WAITING);
        let refused = uploads.take(&ids(3)).err().unwrap();
        assert!(refused.error.contains("20 MB together"));
        let refused = uploads.take(&ids(11)).err().unwrap();
        assert!(refused.error.contains("10 files at most"));
        // The oldest makes room
        add(&mut uploads, "b", b"x");
        assert!(uploads.take(&ids(1)).is_err());
        assert_eq!(uploads.all.len(), 6);
        assert_eq!(uploads.take(&ids(3)[1..]).unwrap().len(), 2);
    }
}
