//! What stays out of AI Box: passwords, keys and links. The rules are those of the program ai-box, in
//! `src/secrets.rs` of the repository claude-box. It covers such files when a box starts, but one that
//! comes while a box runs is seen at once. So they never get there. Change both together.

use std::{ffi::OsStr, io::Read, os::unix::ffi::OsStrExt};

use nix::errno::Errno;
use plugin_kit::Refusal;

use crate::folder::{Folder, Kind, words};

/// Endings of examples and public keys, which hold no secret.
const HARMLESS: [&[u8]; 4] = [b".example", b".sample", b".template", b".pub"];
const STARTS: [&[u8]; 5] = [b".env", b"id_rsa", b"id_dsa", b"id_ecdsa", b"id_ed25519"];
const ENDS: [&[u8]; 5] = [b".env", b".p12", b".pfx", b".kdbx", b".ppk"];
const WHOLE: [&[u8]; 3] = [b".netrc", b".pypirc", b".git-credentials"];
/// A longer one is taken for a secret, because nobody looked at all of it.
const MOST: u64 = 4 * 1024 * 1024;

pub fn by_name(name: &OsStr) -> bool {
    let name = name.as_bytes();
    !HARMLESS.iter().any(|end| name.ends_with(end))
        && (STARTS.iter().any(|start| name.starts_with(start))
            || ENDS.iter().any(|end| name.ends_with(end))
            || WHOLE.contains(&name))
}

/// These are also used for public certificates and plain settings, so what is in them decides.
pub fn may_be(name: &OsStr) -> bool {
    let name = name.as_bytes();
    name.ends_with(b".pem") || name.ends_with(b".key") || name == b".npmrc"
}

pub fn holds(text: &[u8]) -> bool {
    let has = |word: &[u8]| text.windows(word.len()).any(|part| part == word);
    has(b"PRIVATE KEY") || has(b"_authToken") || has(b"_password") || has_auth_setting(text)
}

/// `_auth`, then perhaps spaces, then `=`
fn has_auth_setting(text: &[u8]) -> bool {
    let word = b"_auth";
    text.windows(word.len()).enumerate().any(|(at, part)| {
        part == word && text[at + word.len()..].iter().find(|b| **b != b' ') == Some(&b'=')
    })
}

/// Whether a file with this name and content is a secret.
pub fn is(name: &OsStr, content: &[u8]) -> bool {
    by_name(name) || may_be(name) && holds(content)
}

/// The same for something on the disk. What cannot be read counts as one.
pub fn is_file(folder: &Folder, name: &OsStr) -> bool {
    is_file_as(folder, name, name)
}

/// The same for a file that will be called `name` later.
pub fn is_file_as(folder: &Folder, now: &OsStr, name: &OsStr) -> bool {
    if by_name(name) || !may_be(name) {
        return by_name(name);
    }
    let Ok((file, data)) = folder.read(now) else {
        return true;
    };
    let mut content = Vec::new();
    let read = file.take(MOST).read_to_end(&mut content);
    data.size > MOST || read.is_err() || holds(&content)
}

/// Why something may not go into AI Box, if so.
pub fn stays_out(folder: &Folder, name: &OsStr) -> bool {
    match folder.look(name).map(|data| data.kind) {
        Ok(Kind::Folder) => false,
        Ok(Kind::File) => is_file(folder, name),
        _ => true,
    }
}

/// The words for something that stays out.
pub fn refusal(name: &OsStr) -> Refusal {
    Refusal::new(format!(
        "{} looks like it holds a password or key, so it stays out of AI Box.",
        crate::paths::shown(name)
    ))
    .hint("Claude could read it if a chat is running.")
    .code("secret")
}

/// Refuses something that will be called `name` in AI Box if it, or anything in it, has to stay out.
pub fn check(folder: &Folder, now: &OsStr, name: &OsStr) -> Result<(), Refusal> {
    let data = folder.look(now).map_err(|e| words(e, now))?;
    let mut out = Vec::new();
    match data.kind {
        Kind::File if !is_file_as(folder, now, name) => {}
        Kind::Folder => find(folder, now, 1, &mut out).map_err(|e| words(e, now))?,
        _ => out.push(crate::paths::shown(name)),
    }
    match out.first() {
        Some(first) => Err(refusal(OsStr::new(first))),
        None => Ok(()),
    }
}

/// The names of everything in here that stays out, also deep inside. Not more than `most`.
pub fn find(
    folder: &Folder,
    name: &OsStr,
    most: usize,
    out: &mut Vec<String>,
) -> Result<(), Errno> {
    if out.len() >= most {
        return Ok(());
    }
    if stays_out(folder, name) {
        out.push(crate::paths::shown(name));
        return Ok(());
    }
    if !folder.look(name)?.is_folder() {
        return Ok(());
    }
    let inside = folder.inside(name)?;
    let mut names = inside.names()?;
    names.sort();
    names
        .iter()
        .try_for_each(|name| find(&inside, name, most, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use std::{fs, os::unix::fs::symlink};

    const KEY: &str = concat!("-----BEGIN ", "PRIVATE KEY-----");

    // The same lists as in the tests of ai-box
    #[test]
    fn names_of_secrets() {
        let secret = |name: &str| by_name(OsStr::new(name));
        for name in [
            ".env",
            ".env.local",
            ".envrc",
            "prod.env",
            "id_rsa",
            "id_ed25519",
            "id_ecdsa_sk",
            "id_dsa",
            "a.p12",
            "a.pfx",
            "a.kdbx",
            "a.ppk",
            ".netrc",
            ".pypirc",
            ".git-credentials",
        ] {
            assert!(secret(name), "{name}");
        }
        for name in [
            ".env.example",
            ".env.sample",
            ".env.template",
            "id_rsa.pub",
            "environment",
            "env",
            "main.rs",
            "a.pem",
            "netrc",
        ] {
            assert!(!secret(name), "{name}");
        }
    }

    #[test]
    fn what_is_inside_decides_about_the_rest() {
        let is = |name: &str, text: &str| is(OsStr::new(name), text.as_bytes());
        for text in [
            KEY,
            "//r/:_authToken=x",
            "_auth = x",
            "a\n_auth=x",
            "//r/:_password=x",
        ] {
            for name in ["a.pem", "a.key", ".npmrc"] {
                assert!(is(name, text), "{name} {text}");
            }
            assert!(!is("notes.md", text), "{text}");
        }
        for text in [
            "",
            "-----BEGIN CERTIFICATE-----",
            "registry=https://r",
            "always_auth",
            "_auth",
        ] {
            assert!(!is("a.pem", text), "{text}");
        }
        assert!(is(".env", ""));
    }

    #[test]
    fn secrets_and_links_are_found_deep_inside() {
        let top = temp_dir();
        fs::create_dir_all(top.join("app/deep/down")).unwrap();
        for (name, text) in [
            ("app/main.rs", "x"),
            ("app/.env", "A=1"),
            ("app/deep/ca.pem", "CERTIFICATE"),
            ("app/deep/down/server.key", KEY),
        ] {
            fs::write(top.join(name), text).unwrap();
        }
        symlink("/etc", top.join("app/deep/etc")).unwrap();
        nix::unistd::mkfifo(&top.join("app/pipe"), nix::sys::stat::Mode::S_IRWXU).unwrap();
        let here = Folder::open(&top).unwrap();
        let mut out = Vec::new();
        find(&here, OsStr::new("app"), 100, &mut out).unwrap();
        assert_eq!(out, [".env", "server.key", "etc", "pipe"]);
        let mut few = Vec::new();
        find(&here, OsStr::new("app"), 2, &mut few).unwrap();
        assert_eq!(few.len(), 2);
        let deep = here.inside(OsStr::new("app")).unwrap();
        assert!(!stays_out(&deep, OsStr::new("main.rs")));
        let long = "x".repeat(MOST as usize + 1);
        fs::write(top.join("app/big.pem"), long).unwrap();
        assert!(
            is_file(&deep, OsStr::new("big.pem")),
            "nobody looked at all of it"
        );
    }
}
