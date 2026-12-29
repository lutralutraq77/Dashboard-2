//! Roles and own buttons: two lists that a person keeps in YAML files beside agents.yaml. The
//! page changes them, and so can a person with an editor. What they wrote there stays.

use std::{fs, io::ErrorKind, path::Path};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    files::write,
    local,
    record::Rights,
    settings::{
        EFFORTS, HIGHEST_LIMIT, LIMIT, LONGEST_BUTTON, LONGEST_ROLE, MINUTES, MODELS, MOST_ITEMS,
        MOST_MINUTES,
    },
};

/// Instructions and limits that a new agent can start with.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    pub name: String,
    #[serde(default)]
    pub text: String,
    #[serde(default = "usual_model")]
    pub model: String,
    #[serde(default = "usual_effort")]
    pub effort: String,
    #[serde(default = "usual_limit")]
    pub limit: f64,
    #[serde(default = "usual_minutes")]
    pub minutes: u32,
    /// Without one it follows from the folder, see `Rights`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rights: Option<Rights>,
}

/// A button above the text box, with the message it sends.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Button {
    pub name: String,
    #[serde(default)]
    pub text: String,
    /// Also sent by itself, when an agent finishes and has changed files.
    #[serde(default)]
    pub auto: bool,
}

fn usual_model() -> String {
    MODELS[0].0.into()
}

fn usual_effort() -> String {
    crate::settings::usual_effort(MODELS[0].0).into()
}

fn usual_limit() -> f64 {
    LIMIT
}

fn usual_minutes() -> u32 {
    MINUTES
}

pub trait Item: Clone + DeserializeOwned + PartialEq + Serialize {
    /// What one is called, and the first lines of a new file.
    const ONE: &'static str;
    const HEAD: &'static str;
    const FIELDS: &'static [&'static str];
    fn name(&self) -> &str;
    fn check(&self) -> Result<(), String>;
    /// What a person has who never changed the list.
    fn first() -> Vec<Self>;
}

fn plain(text: &str, longest: usize) -> bool {
    let odd = |c: char| c.is_control() && c != '\n' && c != '\t';
    text.chars().count() <= longest && !text.chars().any(odd)
}

fn check_name(name: &str, longest: usize) -> Result<(), String> {
    let fits = name.trim() == name && !name.is_empty() && !name.contains(['\n', '\t']);
    match fits && plain(name, longest) {
        true => Ok(()),
        false => Err(format!("name: use 1 to {longest} letters")),
    }
}

impl Item for Role {
    const ONE: &'static str = "role";
    const HEAD: &'static str = "\
# Roles for the Agents page: what a new agent can start as. The page changes them here, and you
# can too. version must stay 1.
version: 1
roles:
";
    const FIELDS: &'static [&'static str] = &[
        "name", "text", "model", "effort", "limit", "minutes", "rights",
    ];

    fn name(&self) -> &str {
        &self.name
    }

    fn check(&self) -> Result<(), String> {
        check_name(&self.name, 40)?;
        if !plain(&self.text, LONGEST_ROLE) {
            return Err(format!("text: use at most {LONGEST_ROLE} letters"));
        }
        // Models come and go. One that is gone is told when an agent starts with it
        let ours = ["claude-", local::PREFIX];
        if !ours.iter().any(|start| self.model.starts_with(start)) {
            return Err(format!("model: {} is not known here", self.model));
        }
        if !EFFORTS.contains(&self.effort.as_str()) {
            return Err(format!("effort: use one of {}", EFFORTS.join(", ")));
        }
        if !(0.01..=HIGHEST_LIMIT).contains(&self.limit) {
            return Err(format!("limit: use 0.01 to {HIGHEST_LIMIT}"));
        }
        match (1..=MOST_MINUTES).contains(&self.minutes) {
            true => Ok(()),
            false => Err(format!("minutes: use 1 to {MOST_MINUTES}")),
        }
    }

    fn first() -> Vec<Self> {
        let role = |name: &str, model: usize, effort: &str, limit, minutes, text: &str| Role {
            name: name.into(),
            text: text.into(),
            model: MODELS[model].0.into(),
            effort: effort.into(),
            limit,
            minutes,
            rights: (name == "Reviewer").then_some(Rights::Read),
        };
        vec![
            role(
                "Bug fixer",
                0,
                "high",
                5.0,
                60,
                "Find the cause before you change anything. Write a test that fails, then make the smallest change that fixes it. Leave everything else alone.",
            ),
            role(
                "Reviewer",
                1,
                "high",
                2.0,
                30,
                "Read the changes and look for mistakes, missing tests and anything that could lose data. Do not change files. List what you find, the worst first.",
            ),
            role(
                "Guide writer",
                2,
                "medium",
                1.0,
                20,
                "Write for someone who has never seen this project. Use short steps, and try every command before you write it down.",
            ),
        ]
    }
}

impl Item for Button {
    const ONE: &'static str = "button";
    const HEAD: &'static str = "\
# Your buttons on the Agents page. The page changes them here, and you can too.
# auto: true also sends the message by itself when an agent finishes and has changed files.
# version must stay 1.
version: 1
buttons:
";
    const FIELDS: &'static [&'static str] = &["name", "text", "auto"];

    fn name(&self) -> &str {
        &self.name
    }

    fn check(&self) -> Result<(), String> {
        check_name(&self.name, 30)?;
        match plain(&self.text, LONGEST_BUTTON) {
            true => Ok(()),
            false => Err(format!("text: use at most {LONGEST_BUTTON} letters")),
        }
    }

    /// None is sent by itself at first: that costs money, so a person turns it on.
    fn first() -> Vec<Self> {
        let button = |name: &str, text: &str| Button {
            name: name.into(),
            text: text.into(),
            auto: false,
        };
        vec![
            button("Run the tests", "Run the tests and tell me what failed."),
            button(
                "Explain the changes",
                "Explain the changes in plain words, file by file.",
            ),
        ]
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(bound = "T: DeserializeOwned")]
struct Content<T> {
    version: u32,
    #[serde(default, alias = "roles", alias = "buttons")]
    items: Option<Vec<T>>,
}

fn parse<T: Item>(text: &str) -> Result<Vec<T>, String> {
    let content: Content<T> = serde_saphyr::from_str(text).map_err(local::first_line)?;
    if content.version != 1 {
        return Err("version: use 1".into());
    }
    let items = content.items.unwrap_or_default();
    if items.len() > MOST_ITEMS {
        return Err(format!("use at most {MOST_ITEMS} {}s", T::ONE));
    }
    for (i, item) in items.iter().enumerate() {
        item.check()?;
        if items[..i].iter().any(|other| other.name() == item.name()) {
            return Err(format!("{} is there twice", item.name()));
        }
    }
    Ok(items)
}

pub fn read<T: Item>(file: &Path) -> Result<Vec<T>, String> {
    match fs::read_to_string(file) {
        Ok(text) => {
            parse(&text).map_err(|e| format!("{}: {e}", file.file_name().unwrap().display()))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(T::first()),
        Err(error) => Err(format!("{}: {error}", file.display())),
    }
}

/// An item as the lines of the file. Text in JSON's quotes is YAML too.
fn lines<T: Item>(item: &T) -> String {
    let Value::Object(fields) = serde_json::json!(item) else {
        return String::new();
    };
    let mut text = format!("  - name: {}\n", fields["name"]);
    for (field, value) in fields.iter().filter(|(field, _)| *field != "name") {
        text.push_str(&format!("    {field}: {value}\n"));
    }
    text
}

/// Makes the file with these items, if there is none yet. True if it did.
pub fn begin<T: Item>(file: &Path, items: &[T]) -> Result<bool, String> {
    if file.exists() {
        return Ok(false);
    }
    let items: String = items.iter().map(lines).collect();
    write(file, &format!("{}{items}", T::HEAD)).map_err(|e| e.to_string())?;
    Ok(true)
}

/// The file as it is, or as a new one would be. Call `read` first: it tells of a file that is
/// there but cannot be read.
fn text_of<T: Item>(file: &Path) -> String {
    let mut text = fs::read_to_string(file).unwrap_or_else(|_| {
        let first: String = T::first().iter().map(lines).collect();
        format!("{}{first}", T::HEAD)
    });
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

/// Adds an item, or puts it in the place of the one that was called `was`.
pub fn save<T: Item>(file: &Path, was: Option<&str>, item: &T) -> Result<(), String> {
    item.check()?;
    let mut want: Vec<T> = read(file)?;
    let text = text_of::<T>(file);
    let place = was.map(|was| place_of(&want, was)).transpose()?;
    let mut others = want.iter().enumerate().filter(|(at, _)| Some(*at) != place);
    if others.any(|(_, other)| other.name() == item.name()) {
        return Err(format!("there is a {} {} already", T::ONE, item.name()));
    }
    let text = match place {
        Some(at) => {
            want[at] = item.clone();
            change(&text, at, &lines(item))
        }
        None => {
            want.push(item.clone());
            text + &lines(item)
        }
    };
    keep(file, &text, &want)
}

pub fn remove<T: Item>(file: &Path, name: &str) -> Result<(), String> {
    let mut want: Vec<T> = read(file)?;
    let at = place_of(&want, name)?;
    want.remove(at);
    keep(file, &change(&text_of::<T>(file), at, ""), &want)
}

fn place_of<T: Item>(items: &[T], name: &str) -> Result<usize, String> {
    let at = items.iter().position(|item| item.name() == name);
    at.ok_or_else(|| format!("there is no {} {name}", T::ONE))
}

/// Saves the text only if it says exactly what was wanted.
fn keep<T: Item>(file: &Path, text: &str, want: &[T]) -> Result<(), String> {
    match parse::<T>(text) {
        Ok(got) if got == want => write(file, text).map_err(|e| format!("{}: {e}", file.display())),
        Err(problem) if want.len() > MOST_ITEMS => Err(problem),
        _ => Err(by_hand(file)),
    }
}

pub fn by_hand(file: &Path) -> String {
    format!(
        "{} is written in a way that this cannot change. Change it by hand",
        file.display()
    )
}

/// Puts other lines in the place of one item of a list, or nothing. Comments stay.
pub fn change(text: &str, at: usize, new: &str) -> String {
    let mut item = None;
    let mut kept = String::new();
    for line in text.lines() {
        let inside = line.starts_with([' ', '-']) && !line.trim_start().starts_with('#');
        if inside && line.trim_start().starts_with("- ") {
            item = Some(item.map_or(0, |n| n + 1));
            if item == Some(at) {
                kept.push_str(new);
            }
        }
        if !(inside && item == Some(at)) {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::tests::files;

    fn button(name: &str) -> Button {
        Button {
            name: name.into(),
            text: "Say \"hi\"\nand: go".into(),
            auto: true,
        }
    }

    fn names<T: Item>(file: &Path) -> Vec<String> {
        let items: Vec<T> = read(file).unwrap();
        items.iter().map(|i| i.name().to_string()).collect()
    }

    #[test]
    fn a_file_that_cannot_be_read_is_left_alone() {
        let file = files().buttons();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, b"version: 1\nbuttons: [] # caf\xe9\n").unwrap();
        let problem = read::<Button>(&file).unwrap_err();
        assert!(problem.contains("agent-buttons.yaml"), "{problem}");
        assert!(save(&file, None, &button("New")).is_err());
        assert!(fs::read(&file).unwrap().contains(&0xe9));
    }

    #[test]
    fn a_list_on_one_line_is_left_to_the_person() {
        let file = files().buttons();
        let text = "version: 1\nbuttons: [{ name: A, text: x }]\n";
        write(&file, text).unwrap();
        let problem = save(&file, None, &button("New")).unwrap_err();
        assert!(problem.contains("by hand"), "{problem}");
        assert_eq!(fs::read_to_string(&file).unwrap(), text);
    }

    #[test]
    fn a_role_with_only_a_name_gets_what_an_agent_gets() {
        let roles = parse::<Role>("version: 1\nroles:\n- name: Plain\n").unwrap();
        assert_eq!((roles[0].limit, roles[0].minutes), (LIMIT, MINUTES));
        assert_eq!(roles[0].model, MODELS[0].0);
    }

    #[test]
    fn a_person_starts_with_some_and_changes_them() {
        let file = files().buttons();
        assert_eq!(
            names::<Button>(&file),
            ["Run the tests", "Explain the changes"]
        );
        assert!(!file.exists());
        save(&file, None, &button("Go")).unwrap();
        save(&file, Some("Run the tests"), &button("Test")).unwrap();
        assert_eq!(
            names::<Button>(&file),
            ["Test", "Explain the changes", "Go"]
        );
        let all: Vec<Button> = read(&file).unwrap();
        assert_eq!(all[0], button("Test"));
        remove::<Button>(&file, "Explain the changes").unwrap();
        remove::<Button>(&file, "Test").unwrap();
        remove::<Button>(&file, "Go").unwrap();
        // An empty list stays empty
        assert!(names::<Button>(&file).is_empty());
        assert!(
            remove::<Button>(&file, "Go")
                .unwrap_err()
                .contains("no button Go")
        );
    }

    #[test]
    fn nothing_is_sent_by_itself_until_a_person_wants_that() {
        assert!(Button::first().iter().all(|b| !b.auto));
        for role in Role::first() {
            assert_eq!(role.check(), Ok(()));
        }
    }

    #[test]
    fn a_name_is_there_once() {
        let file = files().roles();
        let mut role = Role::first().remove(0);
        assert!(save(&file, None, &role).unwrap_err().contains("already"));
        assert!(
            save(&file, Some("Reviewer"), &role)
                .unwrap_err()
                .contains("already")
        );
        assert!(
            save(&file, Some("Nobody"), &role)
                .unwrap_err()
                .contains("no role Nobody")
        );
        role.text = "New".into();
        save(&file, Some("Bug fixer"), &role).unwrap();
        let all: Vec<Role> = read(&file).unwrap();
        assert_eq!((all.len(), all[0].text.as_str()), (3, "New"));
    }

    #[test]
    fn what_a_person_wrote_stays() {
        let file = files().roles();
        let text = "version: 1\nroles:\n  # Mine\n  - name: a\n    text: |\n      One\n      two\n  - name: b\n    # why\n    limit: 3\n";
        write(&file, text).unwrap();
        let mut a: Role = read(&file).unwrap().remove(0);
        assert_eq!(
            (a.text.as_str(), a.minutes, a.model.as_str()),
            ("One\ntwo\n", 60, "claude-opus-5-6")
        );
        a.minutes = 5;
        save(&file, Some("a"), &a).unwrap();
        let now = fs::read_to_string(&file).unwrap();
        assert!(
            now.starts_with("version: 1\nroles:\n  # Mine\n  - name: \"a\"\n"),
            "{now}"
        );
        assert!(
            now.ends_with("  - name: b\n    # why\n    limit: 3\n"),
            "{now}"
        );
        let odd = "version: 1\nroles: [{name: a}]";
        write(&file, odd).unwrap();
        assert!(save(&file, Some("a"), &a).unwrap_err().contains("by hand"));
        assert_eq!(fs::read_to_string(&file).unwrap(), odd);
    }

    #[test]
    fn a_mistake_in_the_file_is_told() {
        let file = files().roles();
        for (text, words) in [
            ("version: 2", "use 1"),
            ("version: 1\nroles:\n  - name: a\n  - name: a", "twice"),
            ("version: 1\nroles:\n  - name: a\n    colour: red", "colour"),
            ("version: 1\nroles:\n  - name: a\n    limit: 0", "limit"),
        ] {
            write(&file, text).unwrap();
            let problem = read::<Role>(&file).unwrap_err();
            assert!(
                problem.starts_with("agent-roles.yaml: ") && problem.contains(words),
                "{problem}"
            );
        }
    }

    #[test]
    fn each_field_has_its_limits() {
        let role = |change: &dyn Fn(&mut Role)| {
            let mut role = Role::first().remove(0);
            change(&mut role);
            role.check().is_ok()
        };
        assert!(role(&|r| r.name = "n".repeat(40)) && !role(&|r| r.name = "n".repeat(41)));
        assert!(!role(&|r| r.name = " a".into()) && !role(&|r| r.name = String::new()));
        assert!(role(&|r| r.text = "é".repeat(LONGEST_ROLE)));
        assert!(!role(&|r| r.text = "é".repeat(LONGEST_ROLE + 1)));
        assert!(role(&|r| r.text = "a\n\tb".into()) && !role(&|r| r.text = "a\u{1b}".into()));
        assert!(role(&|r| r.model = "local:any".into()) && !role(&|r| r.model = "gpt".into()));
        assert!(role(&|r| r.effort = "max".into()) && !role(&|r| r.effort = "much".into()));
        assert!(role(&|r| r.limit = HIGHEST_LIMIT) && !role(&|r| r.limit = HIGHEST_LIMIT + 1.0));
        assert!(role(&|r| r.minutes = MOST_MINUTES) && !role(&|r| r.minutes = MOST_MINUTES + 1));
        assert!(!role(&|r| r.minutes = 0));
        assert!(button("n").check().is_ok() && button(&"n".repeat(31)).check().is_err());
        assert!(button("a\nb").check().is_err());
        let long = Button {
            text: "x".repeat(LONGEST_BUTTON + 1),
            ..button("a")
        };
        assert!(long.check().is_err());
    }

    #[test]
    fn a_list_is_not_endless() {
        let file = files().buttons();
        for n in Button::first().len()..MOST_ITEMS {
            save(&file, None, &button(&format!("b{n}"))).unwrap();
        }
        assert!(
            save(&file, None, &button("x"))
                .unwrap_err()
                .contains("at most 40 buttons")
        );
    }
}
