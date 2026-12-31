//! Choosing a folder for Claude: what is in the home folder, and which folders would show too much.
//! ai-box has rules of its own and the last word. This only says so before someone has chosen.

use std::{
    fs,
    path::{Path, PathBuf},
};

use plugin_kit::Refusal;
use serde_json::{Value, json};

/// Most folders that are listed.
const MOST: usize = 500;
/// The usual folders of a home, which hold more than one thing.
const PERSONAL: [&str; 8] = [
    "Desktop",
    "Documents",
    "Downloads",
    "Music",
    "Pictures",
    "Public",
    "Templates",
    "Videos",
];

/// Why ai-box refuses a folder, in a few words for its row. `kind` is one of its own.
pub fn in_words(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "home" => "Your whole home folder is too much. Pick one inside it.",
        "hidden" => "Hidden folders can hold keys and settings. Claude never gets them.",
        "personal" => "This holds personal files. Pick one folder inside it.",
        "system" => "This belongs to the system. Pick a project's folder.",
        "shared" => "This holds much more than one project. Pick one inside it.",
        "letters" => {
            "Its name has a comma, a quote or a backslash, which ai-box can't handle safely."
        }
        "closed" => "Something in it can't be read, so it can't be checked for secrets.",
        _ => return None,
    })
}

/// Why this folder is not one project, if so.
pub fn too_much(home: &Path, folder: &Path) -> Option<&'static str> {
    if home.starts_with(folder) {
        return in_words("home");
    }
    let below = folder.strip_prefix(home).unwrap_or(folder);
    let first = below
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().into_owned());
    let first = first.unwrap_or_default();
    if [".ssh", ".gnupg"].contains(&first.as_str()) {
        return Some("This holds keys. Claude never gets it.");
    }
    if folder.starts_with(home) && first.starts_with('.') {
        return in_words("hidden");
    }
    if PERSONAL.iter().any(|name| below == Path::new(name)) {
        return in_words("personal");
    }
    if !folder.join(".git").exists()
        && below_it(folder)
            .filter(|f| f.join(".git").exists())
            .nth(1)
            .is_some()
    {
        return Some("This holds several projects. Pick one.");
    }
    None
}

/// The folders in a folder. Links are left out: they lead somewhere else.
fn below_it(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    all.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
}

/// A folder that the page named, with every link in it followed.
pub fn real(home: &Path, given: &str) -> Result<PathBuf, Refusal> {
    let given = given.trim();
    let path = match given.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => home.join(given),
    };
    let real = path.canonicalize().ok().filter(|path| path.is_dir());
    real.ok_or_else(|| Refusal::new("There is no such folder.").field("path"))
}

/// Where a new project will be. Its folder is not there yet.
pub fn new(home: &Path, parent: &str, name: &str) -> Result<PathBuf, Refusal> {
    let name = name.trim();
    let bad = name.is_empty()
        || name.len() > 100
        || name.starts_with(['.', '-', '~'])
        || name.contains(['/', '\\', ',', '"', ':'])
        || name.chars().any(char::is_control);
    if bad {
        return Err(Refusal::new("A folder can't have this name.")
            .field("name")
            .hint("Use letters and numbers, such as my-site."));
    }
    let parent = real(home, parent)?;
    if parent != home && !parent.starts_with(home) {
        return Err(Refusal::new("Pick a folder in your home folder.").field("path"));
    }
    // What is in a hidden folder can't become a project either
    let path = parent.join(name);
    if let Some(why) = too_much(home, &path) {
        return Err(Refusal::new(why).field("path"));
    }
    match path.symlink_metadata() {
        Ok(_) => Err(Refusal::new("There is something with this name already.").field("name")),
        Err(_) => Ok(path),
    }
}

/// What the page shows of one folder in the home folder.
pub fn list(home: &Path, given: &str) -> Result<Value, Refusal> {
    let folder = real(home, given)?;
    if !folder.starts_with(home) {
        return Err(Refusal::new("Only folders in your home folder are listed.").field("path"));
    }
    let row = |path: PathBuf| {
        let name = path.file_name()?.to_str()?.to_string();
        let open = !name.starts_with('.');
        // Of the hidden ones, only those that people look for
        (open || name == ".ssh").then(
            || json!({ "name": name, "path": path, "no": too_much(home, &path), "open": open }),
        )
    };
    let mut rows: Vec<Value> = below_it(&folder).filter_map(row).take(MOST).collect();
    rows.sort_by_key(|row| row["name"].as_str().unwrap_or_default().to_lowercase());
    let above = (folder != home).then(|| folder.parent()).flatten();
    let shown = match folder.strip_prefix(home) {
        Ok(below) if below != Path::new("") => format!("~/{}", below.display()),
        _ => "~".into(),
    };
    Ok(
        json!({ "path": folder, "shown": shown, "above": above, "folders": rows,
        "no": too_much(home, &folder) }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::temp_dir;
    use std::os::unix::fs::symlink;

    fn home() -> PathBuf {
        let home = temp_dir();
        for folder in [
            ".ssh",
            ".config/x",
            "Code/a/.git",
            "Code/b/.git",
            "Code/c",
            "Site/.git",
            "Documents/letters",
        ] {
            fs::create_dir_all(home.join(folder)).unwrap();
        }
        symlink("/etc", home.join("link")).unwrap();
        fs::write(home.join("file"), "").unwrap();
        home
    }

    #[test]
    fn a_new_project_gets_a_folder_of_its_own() {
        let home = home();
        assert_eq!(
            new(&home, "~/Code", " my site ").unwrap(),
            home.join("Code/my site")
        );
        for name in [
            "",
            "a",
            ".x",
            "-x",
            "a/b",
            "..",
            "a,b",
            "a\nb",
            &"x".repeat(101),
        ] {
            assert!(new(&home, "Code", name).is_err(), "{name}");
        }
        for parent in ["/", "/tmp", "nowhere", ".ssh", ".config"] {
            assert!(new(&home, parent, "fine").is_err(), "{parent}");
        }
    }

    #[test]
    fn folders_that_hold_too_much_say_why() {
        let home = home();
        let why = |folder: &str| too_much(&home, &home.join(folder)).unwrap_or_default();
        assert!(
            too_much(&home, &home)
                .unwrap()
                .starts_with("Your whole home")
        );
        assert!(
            too_much(&home, Path::new("/"))
                .unwrap()
                .starts_with("Your whole home")
        );
        assert_eq!(why(".ssh"), "This holds keys. Claude never gets it.");
        assert!(why(".config/x").starts_with("Hidden"));
        assert!(why("Documents").starts_with("This holds personal"));
        assert_eq!(why("Code"), "This holds several projects. Pick one.");
        for good in ["Code/a", "Code/c", "Site", "Documents/letters"] {
            assert_eq!(why(good), "", "{good}");
        }
        fs::create_dir(home.join("Code/.git")).unwrap();
        assert_eq!(why("Code"), "", "one project with others inside");
        assert!(in_words("personal").is_some() && in_words("new").is_none());
    }

    #[test]
    fn the_list_shows_folders_only_and_stays_at_home() {
        let home = home();
        let top = list(&home, "").unwrap();
        let names: Vec<_> = top["folders"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, [".ssh", "Code", "Documents", "Site"]);
        assert_eq!((&top["shown"], &top["above"]), (&json!("~"), &Value::Null));
        assert_eq!(top["folders"][0]["open"], false);
        assert_eq!(top["folders"][1]["open"], true);
        let code = list(&home, "~/Code").unwrap();
        assert_eq!(
            (&code["shown"], &code["above"]),
            (&json!("~/Code"), &json!(home))
        );
        for (path, why) in [
            ("link", "home folder"),
            ("..", "home folder"),
            ("file", "no such"),
            ("nope", "no such"),
        ] {
            let error = list(&home, path).unwrap_err().error;
            assert!(error.contains(why), "{path}: {error}");
        }
    }
}
