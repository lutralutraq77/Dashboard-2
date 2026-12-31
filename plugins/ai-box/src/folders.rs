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
        "outside" => "This project is not in the space of AI Box yet. Copy it there first.",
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

/// What the page shows of one folder in the home folder.
/// `space` is the folder with the projects of AI Box, which is not in the home folder.
pub fn list(home: &Path, space: Option<&Path>, given: &str) -> Result<Value, Refusal> {
    let folder = real(home, given)?;
    let space = space.filter(|space| folder.starts_with(space));
    let top = space.unwrap_or(home);
    if !folder.starts_with(top) {
        return Err(Refusal::new("Only folders in your home folder are listed.").field("path"));
    }
    let why_not = |path: &Path| match space == Some(path) {
        true => Some("This holds all projects. Pick one, or make a new one."),
        false => too_much(home, path),
    };
    let row = |path: PathBuf| {
        let name = path.file_name()?.to_str()?.to_string();
        let open = !name.starts_with('.');
        // Of the hidden ones, only those that people look for
        (open || name == ".ssh")
            .then(|| json!({ "name": name, "path": path, "no": why_not(&path), "open": open }))
    };
    let mut rows: Vec<Value> = below_it(&folder).filter_map(row).take(MOST).collect();
    rows.sort_by_key(|row| row["name"].as_str().unwrap_or_default().to_lowercase());
    // From the space, the way back leads home
    let above = match folder == top {
        true => space.map(|_| home),
        false => folder.parent(),
    };
    let first = if space.is_some() { "AI Box" } else { "~" };
    let shown = match folder.strip_prefix(top) {
        Ok(below) if below != Path::new("") => format!("{first}/{}", below.display()),
        _ => first.into(),
    };
    Ok(
        json!({ "path": folder, "shown": shown, "above": above, "folders": rows,
        "no": why_not(&folder), "inside": space.is_some() }),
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
        // Its own words, because the page then offers to copy it
        assert!(in_words("outside").unwrap().contains("Copy it"));
    }

    #[test]
    fn the_list_shows_folders_only_and_stays_at_home() {
        let home = home();
        let top = list(&home, None, "").unwrap();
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
        let code = list(&home, None, "~/Code").unwrap();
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
            let error = list(&home, None, path).unwrap_err().error;
            assert!(error.contains(why), "{path}: {error}");
        }
    }

    #[test]
    fn the_space_of_ai_box_is_listed_too_but_nothing_around_it() {
        let (home, around) = (home(), temp_dir());
        let space = around.join("projects");
        fs::create_dir_all(space.join("app/src")).unwrap();
        let list = |path: &Path| list(&home, Some(&space), path.to_str().unwrap());
        let top = list(&space).unwrap();
        assert_eq!(top["folders"][0]["name"], "app");
        assert_eq!(top["folders"][0]["no"], Value::Null);
        assert_eq!(
            (&top["shown"], &top["above"]),
            (&json!("AI Box"), &json!(home))
        );
        assert!(top["no"].as_str().unwrap().contains("all projects"));
        assert_eq!(top["inside"], true);
        let app = list(&space.join("app")).unwrap();
        assert_eq!(
            (&app["shown"], &app["above"]),
            (&json!("AI Box/app"), &json!(space))
        );
        assert_eq!(app["no"], Value::Null);
        assert_eq!(list(&home).unwrap()["inside"], false);
        assert!(list(&around).unwrap_err().error.contains("home folder"));
    }
}
